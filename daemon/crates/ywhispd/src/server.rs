use crate::cli::{PointerButton, ServeConfig};
use crate::command::{CommandExecution, CommandRunner};
use crate::input::PointerController;
use crate::speech::Transcriber;
use crate::text::{grapheme_count, TextInjector};
use anyhow::{anyhow, bail, Context};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use axum_server::tls_rustls::RustlsConfig;
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::TcpListener;
use tokio::sync::Mutex as AsyncMutex;
use tower_http::services::ServeDir;
use tracing::{debug, error, info, warn};
use ywhisp_protocol::{
    BinaryFrameKind, DictationMode, SegmentState, BINARY_FRAME_VERSION, BINARY_MAGIC,
    PROTOCOL_VERSION,
};

#[derive(Clone)]
struct AppState {
    pointer: Arc<Mutex<PointerController>>,
    transcriber: Arc<Transcriber>,
    text_injector: Arc<TextInjector>,
    command_runner: Arc<CommandRunner>,
    session: Arc<AsyncMutex<SessionState>>,
    auth: Arc<AuthState>,
}

struct SessionState {
    ptt_active: bool,
    audio_pcm: Vec<i16>,
    mode: DictationMode,
    draft_segments: Vec<Segment>,
    inserted_stack: Vec<InsertedSegment>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            ptt_active: false,
            audio_pcm: Vec::new(),
            mode: DictationMode::Draft,
            draft_segments: Vec::new(),
            inserted_stack: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
struct Segment {
    id: String,
    text: String,
    grapheme_count: usize,
}

#[derive(Debug, Clone)]
struct InsertedSegment {
    id: String,
    text: String,
    grapheme_count: usize,
}

struct AuthState {
    pairing_code: String,
    resume_token: String,
    seq: AtomicU64,
    failed_pair_attempts: AtomicU64,
}

const MAX_PAIRING_ATTEMPTS: u64 = 10;

impl AuthState {
    fn new(pairing_code: Option<String>) -> Self {
        Self {
            pairing_code: pairing_code.unwrap_or_else(generate_pairing_code),
            resume_token: generate_token(),
            seq: AtomicU64::new(1),
            failed_pair_attempts: AtomicU64::new(0),
        }
    }

    fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    fn pairing_allowed(&self) -> bool {
        self.failed_pair_attempts.load(Ordering::Relaxed) < MAX_PAIRING_ATTEMPTS
    }

    fn record_pairing_result(&self, success: bool) {
        if success {
            self.failed_pair_attempts.store(0, Ordering::Relaxed);
        } else {
            self.failed_pair_attempts.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[derive(Debug, Deserialize)]
struct Envelope {
    #[serde(rename = "type")]
    message_type: String,
    id: String,
    #[allow(dead_code)]
    seq: u64,
    #[serde(default)]
    payload: Value,
}

#[derive(Debug, Serialize)]
struct OutEnvelope<'a> {
    #[serde(rename = "type")]
    message_type: &'a str,
    id: String,
    seq: u64,
    payload: Value,
}

pub async fn serve(
    config: ServeConfig,
    pointer: Arc<Mutex<PointerController>>,
    transcriber: Arc<Transcriber>,
    text_injector: Arc<TextInjector>,
    command_runner: Arc<CommandRunner>,
) -> anyhow::Result<()> {
    validate_static_dir(&config.static_dir).await?;

    let auth = Arc::new(AuthState::new(config.pairing_code.clone()));
    warn!(pairing_code = %auth.pairing_code, "pairing code ready");

    let state = AppState {
        pointer,
        transcriber,
        text_injector,
        command_runner,
        session: Arc::new(AsyncMutex::new(SessionState::default())),
        auth,
    };
    let static_dir = config.static_dir.clone();
    let app = Router::new()
        .route("/healthz", get(healthz))
        .route("/ws", get(ws_handler))
        .fallback_service(ServeDir::new(static_dir))
        .with_state(state);

    if config.dev_http {
        warn!("serving over HTTP because --dev-http is set");
        let listener = TcpListener::bind(config.listen_addr).await?;
        info!(listen = %config.listen_addr, "listening");
        axum::serve(listener, app).await?;
        return Ok(());
    }

    let cert_path = config
        .cert_path
        .as_ref()
        .ok_or_else(|| anyhow!("missing cert path"))?;
    let key_path = config
        .key_path
        .as_ref()
        .ok_or_else(|| anyhow!("missing key path"))?;
    let tls_config = RustlsConfig::from_pem_file(cert_path, key_path)
        .await
        .with_context(|| {
            format!(
                "failed to read TLS certificate {} and key {}",
                cert_path.display(),
                key_path.display()
            )
        })?;

    info!(listen = %config.listen_addr, "listening with HTTPS");
    axum_server::bind_rustls(config.listen_addr, tls_config)
        .serve(app.into_make_service_with_connect_info::<SocketAddr>())
        .await?;
    Ok(())
}

async fn validate_static_dir(path: &PathBuf) -> anyhow::Result<()> {
    let meta = tokio::fs::metadata(path)
        .await
        .with_context(|| format!("failed to read static dir {}", path.display()))?;
    if !meta.is_dir() {
        bail!("static dir is not a directory: {}", path.display());
    }
    Ok(())
}

async fn healthz() -> Json<Value> {
    Json(json!({ "ok": true, "name": "ywhispd" }))
}

async fn ws_handler(ws: WebSocketUpgrade, State(state): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_socket(socket, state))
}

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    let mut authorized = false;

    if let Err(error) = send_event(
        &mut socket,
        &state,
        "daemon.hello",
        None,
        json!({
            "protocolVersion": PROTOCOL_VERSION,
            "daemonName": "ywhispd",
            "requiresPairing": true
        }),
    )
    .await
    {
        warn!(%error, "failed to send daemon hello");
        return;
    }

    while let Some(message) = socket.recv().await {
        let message = match message {
            Ok(message) => message,
            Err(error) => {
                debug!(%error, "websocket receive failed");
                break;
            }
        };

        let result = match message {
            Message::Text(text) => {
                let mut session = state.session.lock().await;
                handle_text(&mut socket, &state, &mut session, &mut authorized, &text).await
            }
            Message::Binary(bytes) => {
                let mut session = state.session.lock().await;
                handle_binary(&state, &mut session, authorized, &bytes)
            }
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) => Ok(()),
        };

        if let Err(error) = result {
            error!(%error, "websocket message handling failed");
            let _ = send_error(
                &mut socket,
                &state,
                "internal_error",
                &error.to_string(),
                None,
            )
            .await;
        }
    }
}

async fn handle_text(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    authorized: &mut bool,
    text: &str,
) -> anyhow::Result<()> {
    let envelope: Envelope = serde_json::from_str(text).context("invalid JSON envelope")?;

    match envelope.message_type.as_str() {
        "client.hello" => Ok(()),
        "client.ping" => {
            send_event(
                socket,
                state,
                "daemon.pong",
                Some(&envelope.id),
                json!({ "ok": true }),
            )
            .await
        }
        "auth.pair_request" => {
            send_event(
                socket,
                state,
                "auth.challenge",
                Some(&envelope.id),
                json!({
                    "expiresInSeconds": 300
                }),
            )
            .await
        }
        "auth.pair_confirm" => {
            let code = envelope
                .payload
                .get("pairingCode")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !state.auth.pairing_allowed() {
                send_error(
                    socket,
                    state,
                    "unauthorized",
                    "pairing code attempts exceeded; restart ywhispd to issue a new code",
                    Some(&envelope.id),
                )
                .await
            } else if code == state.auth.pairing_code {
                state.auth.record_pairing_result(true);
                *authorized = true;
                send_paired_and_snapshot(socket, state, session, &envelope.id).await
            } else {
                state.auth.record_pairing_result(false);
                send_error(
                    socket,
                    state,
                    "unauthorized",
                    "invalid pairing code",
                    Some(&envelope.id),
                )
                .await
            }
        }
        "auth.resume" => {
            let token = envelope
                .payload
                .get("pairingToken")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if token == state.auth.resume_token {
                *authorized = true;
                send_paired_and_snapshot(socket, state, session, &envelope.id).await
            } else {
                send_error(
                    socket,
                    state,
                    "unauthorized",
                    "invalid pairing token",
                    Some(&envelope.id),
                )
                .await
            }
        }
        _ => {
            ensure_authorized(*authorized)?;
            handle_authorized_text(socket, state, session, &envelope).await
        }
    }
}

async fn handle_authorized_text(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    envelope: &Envelope,
) -> anyhow::Result<()> {
    match envelope.message_type.as_str() {
        "state.subscribe" => send_snapshot(socket, state, session, Some(&envelope.id)).await,
        "pointer.scroll" => {
            let dx = get_i32(&envelope.payload, "dx")?;
            let dy = get_i32(&envelope.payload, "dy")?;
            clear_inserted_stack(socket, state, session, Some(&envelope.id)).await?;
            state
                .pointer
                .lock()
                .map_err(|_| anyhow!("pointer controller lock poisoned"))?
                .scroll(dx, dy)?;
            Ok(())
        }
        "button.event" => handle_button(socket, state, session, envelope).await,
        "segment.confirm" => confirm_segments(socket, state, session, Some(&envelope.id)).await,
        "segment.delete" => delete_segment(socket, state, session, envelope).await,
        "segment.clear" => {
            session.draft_segments.clear();
            send_segments_patch(socket, state, session, Some(&envelope.id)).await
        }
        "mode.set" => set_mode(socket, state, session, envelope).await,
        _ => {
            send_error(
                socket,
                state,
                "unsupported_message",
                "unsupported message type",
                Some(&envelope.id),
            )
            .await
        }
    }
}

fn handle_binary(
    state: &AppState,
    session: &mut SessionState,
    authorized: bool,
    bytes: &[u8],
) -> anyhow::Result<()> {
    ensure_authorized(authorized)?;
    if bytes.len() < 12 {
        bail!("binary frame too short");
    }
    if bytes[0] != BINARY_MAGIC || bytes[1] != BINARY_FRAME_VERSION {
        bail!("invalid binary frame header");
    }

    let kind = BinaryFrameKind::from_u8(bytes[2]).ok_or_else(|| anyhow!("unknown frame kind"))?;
    match kind {
        BinaryFrameKind::PointerDelta => {
            if bytes.len() < 12 {
                bail!("pointer frame too short");
            }
            let dx = i16::from_le_bytes([bytes[8], bytes[9]]);
            let dy = i16::from_le_bytes([bytes[10], bytes[11]]);
            state
                .pointer
                .lock()
                .map_err(|_| anyhow!("pointer controller lock poisoned"))?
                .move_relative(i32::from(dx), i32::from(dy))?;
        }
        BinaryFrameKind::AudioPcm16 => {
            append_audio_frame(session, bytes)?;
        }
    }

    Ok(())
}

async fn handle_button(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    envelope: &Envelope,
) -> anyhow::Result<()> {
    let payload = &envelope.payload;
    if payload.get("button").and_then(Value::as_str) == Some("ptt") {
        return handle_ptt(socket, state, session, payload, &envelope.id).await;
    }

    let button = match payload.get("button").and_then(Value::as_str) {
        Some("left_click") => PointerButton::Left,
        Some("right_click") => PointerButton::Right,
        Some("confirm") => {
            ensure_click_action(payload)?;
            return confirm_segments(socket, state, session, Some(&envelope.id)).await;
        }
        Some("mode_toggle") => {
            ensure_click_action(payload)?;
            return apply_mode(
                socket,
                state,
                session,
                toggled_mode(session.mode),
                Some(&envelope.id),
            )
            .await;
        }
        Some(value) => bail!("unsupported button: {value}"),
        None => bail!("button.event missing button"),
    };
    let action = payload
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("click");

    {
        let mut pointer = state
            .pointer
            .lock()
            .map_err(|_| anyhow!("pointer controller lock poisoned"))?;
        match action {
            "press" => pointer.button(button, true)?,
            "release" => pointer.button(button, false)?,
            "click" => pointer.click(button)?,
            value => bail!("unsupported button action: {value}"),
        }
    }
    clear_inserted_stack(socket, state, session, Some(&envelope.id)).await?;
    Ok(())
}

fn ensure_click_action(payload: &Value) -> anyhow::Result<()> {
    match payload
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("click")
    {
        "click" => Ok(()),
        value => bail!("unsupported button action for command button: {value}"),
    }
}

async fn handle_ptt(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    payload: &Value,
    related_id: &str,
) -> anyhow::Result<()> {
    match payload
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("click")
    {
        "press" => {
            session.ptt_active = true;
            session.audio_pcm.clear();
            send_input_patch(socket, state, true, false, Some(related_id)).await
        }
        "release" => release_ptt(socket, state, session, related_id).await,
        "click" => Ok(()),
        value => bail!("unsupported ptt action: {value}"),
    }
}

async fn release_ptt(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    related_id: &str,
) -> anyhow::Result<()> {
    session.ptt_active = false;
    let audio = std::mem::take(&mut session.audio_pcm);
    send_input_patch(socket, state, false, true, Some(related_id)).await?;
    let text = match state.transcriber.recognize(&audio).await {
        Ok(text) => text,
        Err(error) => {
            send_input_patch(socket, state, false, false, Some(related_id)).await?;
            return send_error(
                socket,
                state,
                "recognition_failed",
                &error.to_string(),
                Some(related_id),
            )
            .await;
        }
    };
    if !text.is_empty() {
        let segment = Segment {
            id: format!("seg-{}", state.auth.next_seq()),
            grapheme_count: grapheme_count(&text),
            text,
        };
        apply_recognized_segment(socket, state, session, related_id, segment).await?;
    }
    send_input_patch(socket, state, false, false, Some(related_id)).await
}

async fn apply_recognized_segment(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    related_id: &str,
    segment: Segment,
) -> anyhow::Result<()> {
    match session.mode {
        DictationMode::Draft => {
            session.draft_segments.push(segment.clone());
            send_recognition_segment(socket, state, &segment, session.mode).await?;
            send_segments_patch(socket, state, session, None).await
        }
        DictationMode::Immediate => {
            insert_immediate_segment(socket, state, session, related_id, segment).await
        }
        DictationMode::Command => run_command_segment(socket, state, related_id, &segment).await,
    }
}

async fn insert_immediate_segment(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    related_id: &str,
    segment: Segment,
) -> anyhow::Result<()> {
    if let Err(error) = state
        .text_injector
        .insert_text(&state.pointer, &segment.text)
        .await
    {
        send_input_patch(socket, state, false, false, Some(related_id)).await?;
        return send_error(
            socket,
            state,
            "desktop_injection_failed",
            &error.to_string(),
            Some(related_id),
        )
        .await;
    }
    session.inserted_stack.push(InsertedSegment {
        id: segment.id.clone(),
        text: segment.text.clone(),
        grapheme_count: segment.grapheme_count,
    });
    send_recognition_segment(socket, state, &segment, session.mode).await?;
    send_segments_patch(socket, state, session, None).await
}

async fn run_command_segment(
    socket: &mut WebSocket,
    state: &AppState,
    related_id: &str,
    segment: &Segment,
) -> anyhow::Result<()> {
    match state
        .command_runner
        .execute(&state.pointer, &segment.text)
        .await
    {
        CommandExecution::Succeeded(outcome) => {
            send_command_result(
                socket,
                state,
                true,
                &segment.text,
                Some(&outcome.phrase),
                Some(&outcome.action),
                outcome.dry_run,
            )
            .await
        }
        CommandExecution::NotMatched => {
            send_command_result(socket, state, false, &segment.text, None, None, false).await?;
            send_error(
                socket,
                state,
                "command_not_found",
                "recognized phrase did not match a configured command",
                Some(related_id),
            )
            .await
        }
        CommandExecution::Failed { outcome, message } => {
            send_command_result(
                socket,
                state,
                true,
                &segment.text,
                Some(&outcome.phrase),
                Some(&outcome.action),
                outcome.dry_run,
            )
            .await?;
            send_input_patch(socket, state, false, false, Some(related_id)).await?;
            send_error(socket, state, "command_failed", &message, Some(related_id)).await
        }
    }
}

async fn confirm_segments(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    if session.draft_segments.is_empty() {
        return send_segments_patch(socket, state, session, related_id).await;
    }

    let text = session
        .draft_segments
        .iter()
        .map(|segment| segment.text.as_str())
        .collect::<Vec<_>>()
        .join("");
    if let Err(error) = state.text_injector.insert_text(&state.pointer, &text).await {
        return send_error(
            socket,
            state,
            "desktop_injection_failed",
            &error.to_string(),
            related_id,
        )
        .await;
    }
    session.inserted_stack.extend(
        session
            .draft_segments
            .iter()
            .map(|segment| InsertedSegment {
                id: segment.id.clone(),
                text: segment.text.clone(),
                grapheme_count: segment.grapheme_count,
            }),
    );
    session.draft_segments.clear();
    send_segments_patch(socket, state, session, related_id).await
}

async fn delete_segment(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    envelope: &Envelope,
) -> anyhow::Result<()> {
    let segment_id = envelope
        .payload
        .get("segmentId")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("segment.delete missing segmentId"))?;

    if let Some(index) = session
        .draft_segments
        .iter()
        .position(|segment| segment.id == segment_id)
    {
        session.draft_segments.remove(index);
        return send_segments_patch(socket, state, session, Some(&envelope.id)).await;
    }

    if session
        .inserted_stack
        .last()
        .is_some_and(|segment| segment.id == segment_id)
    {
        let segment = session
            .inserted_stack
            .pop()
            .expect("checked that inserted stack has a last segment");
        state
            .text_injector
            .delete_graphemes(&state.pointer, segment.grapheme_count)?;
        return send_segments_patch(socket, state, session, Some(&envelope.id)).await;
    }

    let code = if session
        .inserted_stack
        .iter()
        .any(|segment| segment.id == segment_id)
    {
        "segment_not_deletable"
    } else {
        "segment_not_found"
    };
    send_error(
        socket,
        state,
        code,
        if code == "segment_not_deletable" {
            "segment is not deletable"
        } else {
            "segment was not found"
        },
        Some(&envelope.id),
    )
    .await
}

async fn set_mode(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    envelope: &Envelope,
) -> anyhow::Result<()> {
    let mode = match envelope.payload.get("mode").and_then(Value::as_str) {
        Some("draft") => DictationMode::Draft,
        Some("immediate") => DictationMode::Immediate,
        Some("command") => DictationMode::Command,
        Some(value) => bail!("unsupported mode: {value}"),
        None => bail!("mode.set missing mode"),
    };
    apply_mode(socket, state, session, mode, Some(&envelope.id)).await
}

async fn apply_mode(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    mode: DictationMode,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    if session.mode != mode {
        session.mode = mode;
        session.draft_segments.clear();
        session.inserted_stack.clear();
    }
    send_state_patch(socket, state, session, related_id).await
}

async fn clear_inserted_stack(
    socket: &mut WebSocket,
    state: &AppState,
    session: &mut SessionState,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    if session.inserted_stack.is_empty() {
        return Ok(());
    }
    session.inserted_stack.clear();
    send_segments_patch(socket, state, session, related_id).await
}

fn append_audio_frame(session: &mut SessionState, bytes: &[u8]) -> anyhow::Result<()> {
    if !session.ptt_active {
        return Ok(());
    }
    if bytes.len() < 24 {
        bail!("audio frame too short");
    }

    let sample_rate = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let channel_count = bytes[20];
    let sample_format = bytes[21];
    if sample_rate != 16_000 || channel_count != 1 || sample_format != 1 {
        bail!("unsupported audio format");
    }

    let payload = &bytes[24..];
    if !payload.len().is_multiple_of(2) {
        bail!("audio payload has odd byte length");
    }
    session.audio_pcm.extend(
        payload
            .chunks_exact(2)
            .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]])),
    );
    Ok(())
}

async fn send_paired_and_snapshot(
    socket: &mut WebSocket,
    state: &AppState,
    session: &SessionState,
    related_id: &str,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "auth.paired",
        Some(related_id),
        json!({
            "pairingToken": state.auth.resume_token,
            "expiresAt": Value::Null
        }),
    )
    .await?;
    send_snapshot(socket, state, session, Some(related_id)).await
}

async fn send_snapshot(
    socket: &mut WebSocket,
    state: &AppState,
    session: &SessionState,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "state.snapshot",
        related_id,
        json!({
            "connection": {
                "authorized": true,
                "status": "connected"
            },
            "mode": session.mode.as_str(),
            "segments": visible_segments(session),
            "input": {
                "pttActive": false,
                "recognizing": false
            },
            "errors": []
        }),
    )
    .await
}

async fn send_state_patch(
    socket: &mut WebSocket,
    state: &AppState,
    session: &SessionState,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "state.patch",
        related_id,
        json!({
            "mode": session.mode.as_str(),
            "segments": visible_segments(session)
        }),
    )
    .await
}

async fn send_segments_patch(
    socket: &mut WebSocket,
    state: &AppState,
    session: &SessionState,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "state.patch",
        related_id,
        json!({
            "segments": visible_segments(session)
        }),
    )
    .await
}

async fn send_input_patch(
    socket: &mut WebSocket,
    state: &AppState,
    ptt_active: bool,
    recognizing: bool,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "state.patch",
        related_id,
        json!({
            "input": {
                "pttActive": ptt_active,
                "recognizing": recognizing
            }
        }),
    )
    .await
}

async fn send_recognition_segment(
    socket: &mut WebSocket,
    state: &AppState,
    segment: &Segment,
    mode: DictationMode,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "recognition.segment",
        None,
        json!({
            "segment": segment_json(segment, mode, segment_state_for_mode(mode), true)
        }),
    )
    .await
}

fn visible_segments(session: &SessionState) -> Vec<Value> {
    match session.mode {
        DictationMode::Draft => session
            .draft_segments
            .iter()
            .map(|segment| segment_json(segment, DictationMode::Draft, "draft", true))
            .collect(),
        DictationMode::Immediate => session
            .inserted_stack
            .iter()
            .enumerate()
            .map(|(index, segment)| {
                inserted_segment_json(
                    segment,
                    index + 1 == session.inserted_stack.len(),
                    DictationMode::Immediate,
                )
            })
            .collect(),
        DictationMode::Command => Vec::new(),
    }
}

fn segment_json(segment: &Segment, mode: DictationMode, state: &str, deletable: bool) -> Value {
    json!({
        "id": segment.id,
        "text": segment.text,
        "mode": mode.as_str(),
        "state": state,
        "deletable": deletable,
        "graphemeCount": segment.grapheme_count,
        "createdAt": unix_timestamp_string()
    })
}

fn inserted_segment_json(segment: &InsertedSegment, deletable: bool, mode: DictationMode) -> Value {
    json!({
        "id": segment.id,
        "text": segment.text,
        "mode": mode.as_str(),
        "state": "inserted",
        "deletable": deletable,
        "graphemeCount": segment.grapheme_count,
        "createdAt": unix_timestamp_string()
    })
}

const fn segment_state_for_mode(mode: DictationMode) -> &'static str {
    match mode {
        DictationMode::Draft => SegmentState::Draft.as_str(),
        DictationMode::Immediate => SegmentState::Inserted.as_str(),
        DictationMode::Command => SegmentState::Committed.as_str(),
    }
}

const fn toggled_mode(mode: DictationMode) -> DictationMode {
    match mode {
        DictationMode::Draft => DictationMode::Immediate,
        DictationMode::Immediate => DictationMode::Command,
        DictationMode::Command => DictationMode::Draft,
    }
}

async fn send_command_result(
    socket: &mut WebSocket,
    state: &AppState,
    matched: bool,
    transcript: &str,
    phrase: Option<&str>,
    action: Option<&str>,
    dry_run: bool,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "command.result",
        None,
        json!({
            "matched": matched,
            "transcript": transcript,
            "phrase": phrase,
            "action": action,
            "dryRun": dry_run
        }),
    )
    .await
}

async fn send_error(
    socket: &mut WebSocket,
    state: &AppState,
    code: &str,
    message: &str,
    related_id: Option<&str>,
) -> anyhow::Result<()> {
    send_event(
        socket,
        state,
        "error.protocol",
        related_id,
        json!({
            "code": code,
            "message": message,
            "recoverable": true,
            "relatedMessageId": related_id
        }),
    )
    .await
}

async fn send_event(
    socket: &mut WebSocket,
    state: &AppState,
    message_type: &'static str,
    related_id: Option<&str>,
    payload: Value,
) -> anyhow::Result<()> {
    let seq = state.auth.next_seq();
    let envelope = OutEnvelope {
        message_type,
        id: format!("daemon-{seq}"),
        seq,
        payload,
    };
    let text = serde_json::to_string(&envelope)?;
    socket.send(Message::Text(text.into())).await?;
    if let Some(related_id) = related_id {
        debug!(related_id, message_type, "sent websocket event");
    }
    Ok(())
}

fn ensure_authorized(authorized: bool) -> anyhow::Result<()> {
    if authorized {
        Ok(())
    } else {
        bail!("pairing is required before desktop control events")
    }
}

fn get_i32(payload: &Value, key: &str) -> anyhow::Result<i32> {
    let value = payload
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("missing numeric payload field: {key}"))?;
    i32::try_from(value).map_err(|_| anyhow!("payload field out of range: {key}"))
}

fn generate_pairing_code() -> String {
    let code = rand::rng().random_range(0..=999_999);
    format!("{code:06}")
}

fn generate_token() -> String {
    let mut rng = rand::rng();
    let bytes = (0..32).fold(String::with_capacity(64), |mut output, _| {
        write!(&mut output, "{:02x}", rng.random::<u8>()).expect("writing to String cannot fail");
        output
    });
    format!("yw_{bytes}")
}

fn unix_timestamp_string() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    format!("unix:{seconds}")
}

#[cfg(test)]
mod tests {
    use super::{generate_pairing_code, handle_binary, AppState, AuthState, SessionState};
    use crate::command::CommandRunner;
    use crate::config::AppConfig;
    use crate::input::PointerController;
    use crate::speech::Transcriber;
    use crate::text::TextInjector;
    use std::sync::{Arc, Mutex};
    use ywhisp_protocol::BinaryFrameKind;
    use ywhisp_protocol::{DictationMode, BINARY_FRAME_VERSION, BINARY_MAGIC};

    #[test]
    fn pairing_code_has_six_digits() {
        let code = generate_pairing_code();
        assert_eq!(code.len(), 6);
        assert!(code.chars().all(|character| character.is_ascii_digit()));
    }

    #[test]
    fn pairing_attempts_are_limited() {
        let auth = AuthState::new(Some("123456".to_string()));
        for _ in 0..super::MAX_PAIRING_ATTEMPTS {
            assert!(auth.pairing_allowed());
            auth.record_pairing_result(false);
        }
        assert!(!auth.pairing_allowed());
        auth.record_pairing_result(true);
        assert!(auth.pairing_allowed());
    }

    #[tokio::test]
    async fn rejects_unauthorized_binary_frame() {
        let state = AppState {
            pointer: Arc::new(Mutex::new(PointerController::new())),
            transcriber: Arc::new(Transcriber::new(crate::cli::SpeechConfig {
                whisper_command: "whisper-cli".into(),
                whisper_model: None,
                whisper_language: "ja".to_string(),
                mock_transcript: Some("test".to_string()),
            })),
            text_injector: Arc::new(TextInjector::new(crate::cli::TextConfig {
                wl_copy_command: "wl-copy".into(),
                wl_paste_command: "wl-paste".into(),
                dry_run: true,
            })),
            command_runner: test_command_runner(),
            session: Arc::new(tokio::sync::Mutex::new(SessionState::default())),
            auth: Arc::new(AuthState::new(None)),
        };
        let frame = [
            BINARY_MAGIC,
            BINARY_FRAME_VERSION,
            0x01,
            0,
            0,
            0,
            0,
            0,
            1,
            0,
            1,
            0,
        ];

        let mut session = SessionState::default();

        assert!(handle_binary(&state, &mut session, false, &frame).is_err());
    }

    #[tokio::test]
    async fn appends_audio_frame_while_ptt_is_active() {
        let state = AppState {
            pointer: Arc::new(Mutex::new(PointerController::new())),
            transcriber: Arc::new(Transcriber::new(crate::cli::SpeechConfig {
                whisper_command: "whisper-cli".into(),
                whisper_model: None,
                whisper_language: "ja".to_string(),
                mock_transcript: Some("test".to_string()),
            })),
            text_injector: Arc::new(TextInjector::new(crate::cli::TextConfig {
                wl_copy_command: "wl-copy".into(),
                wl_paste_command: "wl-paste".into(),
                dry_run: true,
            })),
            command_runner: test_command_runner(),
            session: Arc::new(tokio::sync::Mutex::new(SessionState::default())),
            auth: Arc::new(AuthState::new(None)),
        };
        let mut session = SessionState {
            ptt_active: true,
            audio_pcm: Vec::new(),
            mode: DictationMode::Draft,
            draft_segments: Vec::new(),
            inserted_stack: Vec::new(),
        };
        let mut frame = vec![
            BINARY_MAGIC,
            BINARY_FRAME_VERSION,
            BinaryFrameKind::AudioPcm16 as u8,
            0,
        ];
        frame.extend_from_slice(&1_u32.to_le_bytes());
        frame.extend_from_slice(&0_u64.to_le_bytes());
        frame.extend_from_slice(&16_000_u32.to_le_bytes());
        frame.push(1);
        frame.push(1);
        frame.extend_from_slice(&0_u16.to_le_bytes());
        frame.extend_from_slice(&123_i16.to_le_bytes());
        frame.extend_from_slice(&(-456_i16).to_le_bytes());

        handle_binary(&state, &mut session, true, &frame).expect("audio should append");

        assert_eq!(session.audio_pcm, vec![123, -456]);
    }

    #[test]
    fn immediate_segments_mark_only_stack_top_deletable() {
        let session = SessionState {
            ptt_active: false,
            audio_pcm: Vec::new(),
            mode: DictationMode::Immediate,
            draft_segments: Vec::new(),
            inserted_stack: vec![
                super::InsertedSegment {
                    id: "seg-1".to_string(),
                    text: "first".to_string(),
                    grapheme_count: 5,
                },
                super::InsertedSegment {
                    id: "seg-2".to_string(),
                    text: "second".to_string(),
                    grapheme_count: 6,
                },
            ],
        };

        let segments = super::visible_segments(&session);

        assert_eq!(segments[0]["deletable"], false);
        assert_eq!(segments[1]["deletable"], true);
    }

    fn test_command_runner() -> Arc<CommandRunner> {
        Arc::new(CommandRunner::new(
            crate::cli::CommandConfig {
                config_path: None,
                dry_run: true,
            },
            AppConfig::default(),
        ))
    }
}
