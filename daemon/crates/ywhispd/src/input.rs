use crate::cli::PointerButton;
use evdev::{
    uinput::VirtualDevice, AttributeSet, EventType, InputEvent, KeyCode, RelativeAxisCode,
};
use std::io;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

/// ブート直後は udev/logind による /dev/uinput の ACL 付与より先に起動する
/// ことがあるため、open に失敗してもこの間隔で再取得を試みる。
const UINPUT_RETRY_INTERVAL: Duration = Duration::from_secs(5);

/// ボタンやキーの押下と解放を同一フレームや同時刻で送ると、libinput や
/// アプリ側で潰れることがある。実デバイス相当の間隔を空けて別フレームで送る。
const KEY_EVENT_INTERVAL: Duration = Duration::from_millis(12);

pub struct PointerController {
    pointer: UinputDevice,
    keyboard: UinputDevice,
}

struct UinputDevice {
    label: &'static str,
    build: fn() -> io::Result<VirtualDevice>,
    state: UinputState,
}

enum UinputState {
    Ready(VirtualDevice),
    Unavailable { next_retry_at: Instant },
}

impl UinputDevice {
    fn new(label: &'static str, build: fn() -> io::Result<VirtualDevice>) -> Self {
        let state = match build() {
            Ok(device) => {
                info!(
                    device = label,
                    "created ywhisp virtual device via /dev/uinput"
                );
                UinputState::Ready(device)
            }
            Err(error) => {
                warn!(
                    %error,
                    device = label,
                    "uinput unavailable; events will be logged only until it can be opened"
                );
                UinputState::Unavailable {
                    next_retry_at: Instant::now() + UINPUT_RETRY_INTERVAL,
                }
            }
        };
        Self {
            label,
            build,
            state,
        }
    }

    fn device(&mut self) -> Option<&mut VirtualDevice> {
        if let UinputState::Unavailable { next_retry_at } = &mut self.state {
            if Instant::now() < *next_retry_at {
                return None;
            }
            match (self.build)() {
                Ok(device) => {
                    info!(
                        device = self.label,
                        "created ywhisp virtual device via /dev/uinput"
                    );
                    self.state = UinputState::Ready(device);
                }
                Err(error) => {
                    debug!(%error, device = self.label, "uinput still unavailable");
                    *next_retry_at = Instant::now() + UINPUT_RETRY_INTERVAL;
                    return None;
                }
            }
        }
        match &mut self.state {
            UinputState::Ready(device) => Some(device),
            UinputState::Unavailable { .. } => None,
        }
    }
}

impl PointerController {
    #[must_use]
    pub fn new() -> Self {
        Self {
            pointer: UinputDevice::new("pointer", build_virtual_mouse),
            keyboard: UinputDevice::new("keyboard", build_virtual_keyboard),
        }
    }

    /// 貼り付けショートカットを送る。ターミナル系アプリは Ctrl+V ではなく
    /// Ctrl+Shift+V が貼り付けなので、フォーカス先に応じて切り替える。
    pub fn paste_shortcut(&mut self, terminal: bool) -> io::Result<()> {
        if terminal {
            let events = [
                key_event(KeyCode::KEY_LEFTCTRL, true),
                key_event(KeyCode::KEY_LEFTSHIFT, true),
                key_event(KeyCode::KEY_V, true),
                key_event(KeyCode::KEY_V, false),
                key_event(KeyCode::KEY_LEFTSHIFT, false),
                key_event(KeyCode::KEY_LEFTCTRL, false),
            ];
            return self.emit_key_sequence("paste-terminal", &events);
        }
        let events = [
            key_event(KeyCode::KEY_LEFTCTRL, true),
            key_event(KeyCode::KEY_V, true),
            key_event(KeyCode::KEY_V, false),
            key_event(KeyCode::KEY_LEFTCTRL, false),
        ];
        self.emit_key_sequence("paste", &events)
    }

    pub fn backspace(&mut self, count: usize) -> io::Result<()> {
        for _ in 0..count {
            let events = [
                key_event(KeyCode::KEY_BACKSPACE, true),
                key_event(KeyCode::KEY_BACKSPACE, false),
            ];
            self.emit_key_sequence("backspace", &events)?;
        }
        Ok(())
    }

    pub fn shortcut(&mut self, keys: &[String]) -> io::Result<()> {
        let key_codes = keys
            .iter()
            .map(|key| shortcut_key_code(key))
            .collect::<io::Result<Vec<_>>>()?;
        let mut events = key_codes
            .iter()
            .map(|code| key_event(*code, true))
            .collect::<Vec<_>>();
        events.extend(key_codes.iter().rev().map(|code| key_event(*code, false)));
        self.emit_key_sequence("shortcut", &events)
    }

    pub fn move_relative(&mut self, dx: i32, dy: i32) -> io::Result<()> {
        let events = [
            InputEvent::new_now(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, dx),
            InputEvent::new_now(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, dy),
        ];
        self.emit("move", &events)
    }

    pub fn scroll(&mut self, dx: i32, dy: i32) -> io::Result<()> {
        let events = [
            InputEvent::new_now(EventType::RELATIVE.0, RelativeAxisCode::REL_HWHEEL.0, dx),
            InputEvent::new_now(EventType::RELATIVE.0, RelativeAxisCode::REL_WHEEL.0, dy),
        ];
        self.emit("scroll", &events)
    }

    pub fn click(&mut self, button: PointerButton) -> io::Result<()> {
        let code = key_code(button);
        self.emit("click", &[InputEvent::new_now(EventType::KEY.0, code.0, 1)])?;
        std::thread::sleep(KEY_EVENT_INTERVAL);
        self.emit("click", &[InputEvent::new_now(EventType::KEY.0, code.0, 0)])
    }

    pub fn button(&mut self, button: PointerButton, pressed: bool) -> io::Result<()> {
        let code = key_code(button);
        let value = i32::from(pressed);
        let events = [InputEvent::new_now(EventType::KEY.0, code.0, value)];
        self.emit("button", &events)
    }

    fn emit(&mut self, label: &'static str, events: &[InputEvent]) -> io::Result<()> {
        if let Some(device) = self.pointer.device() {
            return device.emit(events);
        }
        info!(event = label, count = events.len(), "dry-run pointer event");
        Ok(())
    }

    /// 各キーイベントを個別のフレーム(`SYN_REPORT` 区切り)として間隔を空けて送る。
    fn emit_key_sequence(&mut self, label: &'static str, events: &[InputEvent]) -> io::Result<()> {
        let Some(device) = self.keyboard.device() else {
            info!(event = label, count = events.len(), "dry-run key event");
            return Ok(());
        };
        for (index, event) in events.iter().enumerate() {
            if index > 0 {
                std::thread::sleep(KEY_EVENT_INTERVAL);
            }
            device.emit(std::slice::from_ref(event))?;
        }
        Ok(())
    }
}

impl Default for PointerController {
    fn default() -> Self {
        Self::new()
    }
}

pub fn validate_shortcut_keys(keys: &[String]) -> io::Result<()> {
    for key in keys {
        shortcut_key_code(key)?;
    }
    Ok(())
}

fn build_virtual_mouse() -> io::Result<VirtualDevice> {
    let keys = AttributeSet::from_iter([KeyCode::BTN_LEFT, KeyCode::BTN_RIGHT]);
    let rel = AttributeSet::from_iter([
        RelativeAxisCode::REL_X,
        RelativeAxisCode::REL_Y,
        RelativeAxisCode::REL_WHEEL,
        RelativeAxisCode::REL_HWHEEL,
    ]);

    VirtualDevice::builder()?
        .name("ywhispd pointer")
        .with_keys(&keys)?
        .with_relative_axes(&rel)?
        .build()
}

fn build_virtual_keyboard() -> io::Result<VirtualDevice> {
    let keys = AttributeSet::from_iter([
        KeyCode::KEY_LEFTCTRL,
        KeyCode::KEY_LEFTALT,
        KeyCode::KEY_LEFTSHIFT,
        KeyCode::KEY_LEFTMETA,
        KeyCode::KEY_V,
        KeyCode::KEY_W,
        KeyCode::KEY_C,
        KeyCode::KEY_N,
        KeyCode::KEY_P,
        KeyCode::KEY_Q,
        KeyCode::KEY_R,
        KeyCode::KEY_S,
        KeyCode::KEY_T,
        KeyCode::KEY_L,
        KeyCode::KEY_ENTER,
        KeyCode::KEY_ESC,
        KeyCode::KEY_TAB,
        KeyCode::KEY_BACKSPACE,
    ]);

    VirtualDevice::builder()?
        .name("ywhispd keyboard")
        .with_keys(&keys)?
        .build()
}

fn key_event(code: KeyCode, pressed: bool) -> InputEvent {
    InputEvent::new_now(EventType::KEY.0, code.0, i32::from(pressed))
}

const fn key_code(button: PointerButton) -> KeyCode {
    match button {
        PointerButton::Left => KeyCode::BTN_LEFT,
        PointerButton::Right => KeyCode::BTN_RIGHT,
    }
}

fn shortcut_key_code(key: &str) -> io::Result<KeyCode> {
    let code = match key.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => KeyCode::KEY_LEFTCTRL,
        "alt" => KeyCode::KEY_LEFTALT,
        "shift" => KeyCode::KEY_LEFTSHIFT,
        "super" | "meta" | "win" => KeyCode::KEY_LEFTMETA,
        "v" => KeyCode::KEY_V,
        "w" => KeyCode::KEY_W,
        "c" => KeyCode::KEY_C,
        "n" => KeyCode::KEY_N,
        "p" => KeyCode::KEY_P,
        "q" => KeyCode::KEY_Q,
        "r" => KeyCode::KEY_R,
        "s" => KeyCode::KEY_S,
        "t" => KeyCode::KEY_T,
        "l" => KeyCode::KEY_L,
        "enter" | "return" => KeyCode::KEY_ENTER,
        "esc" | "escape" => KeyCode::KEY_ESC,
        "tab" => KeyCode::KEY_TAB,
        "backspace" => KeyCode::KEY_BACKSPACE,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("unsupported shortcut key: {key}"),
            ));
        }
    };
    Ok(code)
}
