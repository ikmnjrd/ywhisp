type DictationMode = "draft" | "immediate" | "command";

type Envelope = {
  type: string;
  id: string;
  seq: number;
  payload: Record<string, unknown>;
};

type Segment = {
  id: string;
  text: string;
  mode?: DictationMode;
  state?: "draft" | "inserted" | "deleted" | "committed";
  deletable?: boolean;
};

type WakeLockSentinelLike = {
  released: boolean;
  release: () => Promise<void>;
  addEventListener: (type: "release", listener: () => void) => void;
};

type NavigatorWithWakeLock = Navigator & {
  wakeLock?: {
    request: (type: "screen") => Promise<WakeLockSentinelLike>;
  };
};

type ConnectionState = "disconnected" | "connecting" | "connected" | "error";

const connectionStatus = document.querySelector<HTMLSpanElement>("#connectionStatus");
const connectionPill = document.querySelector<HTMLSpanElement>("#connectionPill");
const activityStatus = document.querySelector<HTMLSpanElement>("#activityStatus");
const activityText = document.querySelector<HTMLSpanElement>("#activityText");
const connectionPanel = document.querySelector<HTMLElement>("#connectionPanel");
const settingsToggleButton = document.querySelector<HTMLButtonElement>("#settingsToggle");
const toast = document.querySelector<HTMLDivElement>("#toast");
const touchpad = document.querySelector<HTMLElement>("#touchpad");
const segments = document.querySelector<HTMLElement>("#segments");
const wsUrlInput = document.querySelector<HTMLInputElement>("#wsUrl");
const pairingCodeInput = document.querySelector<HTMLInputElement>("#pairingCode");
const connectButton = document.querySelector<HTMLButtonElement>("#connect");
const disconnectButton = document.querySelector<HTMLButtonElement>("#disconnect");
const leftClickButton = document.querySelector<HTMLButtonElement>("#leftClick");
const rightClickButton = document.querySelector<HTMLButtonElement>("#rightClick");
const pttButton = document.querySelector<HTMLButtonElement>("#ptt");
const pttLabel = document.querySelector<HTMLSpanElement>("#pttLabel");
const pttSubLabel = document.querySelector<HTMLSpanElement>("#pttSubLabel");
const pttMeterFill = document.querySelector<HTMLSpanElement>("#pttMeterFill");
const pttDock = document.querySelector<HTMLElement>(".ptt-dock");
const modeButtons = Array.from(document.querySelectorAll<HTMLButtonElement>(".mode-switch [data-mode]"));
const confirmSegmentsButton = document.querySelector<HTMLButtonElement>("#confirmSegments");
const clearSegmentsButton = document.querySelector<HTMLButtonElement>("#clearSegments");

// ビルド時に scripts/build.mjs が実際のIDへ置換する。
const CLIENT_BUILD = "__BUILD_ID__";
const PAIRING_TOKEN_KEY = "ywhisp.pairingToken";
const WS_URL_KEY = "ywhisp.wsUrl";
const MAX_PTT_MS = 30_000;
const PTT_LOCK_MS = 650;
const TAP_SLOP_PX = 10;
const SCROLL_STEP_PX = 18;

let mode: DictationMode = "draft";
let socket: WebSocket | null = null;
let seq = 1;
let binarySeq = 1;
let reconnectTimer: number | null = null;
let heartbeatTimer: number | null = null;
let reconnectAttempts = 0;
let attemptedResume = false;
let authorized = false;
let lastMessageAt = 0;
let shouldReconnect = localStorage.getItem(PAIRING_TOKEN_KEY) !== null;
let audioContext: AudioContext | null = null;
let audioNode: AudioWorkletNode | null = null;
let microphoneStream: MediaStream | null = null;
let microphoneSource: MediaStreamAudioSourceNode | null = null;
let silentGain: GainNode | null = null;
let pttActive = false;
let pttTimeout: number | null = null;
let pttPointerId: number | null = null;
let pttHoldWanted = false;
let pttLocked = false;
let pttLockTimer: number | null = null;
let wakeLock: WakeLockSentinelLike | null = null;
let settingsOpen = !shouldReconnect;
let toastTimer: number | null = null;
let clearSegmentsConfirmTimer: number | null = null;
let selectedSegmentId: string | null = null;
let recognizing = false;

if (connectionStatus) {
  connectionStatus.textContent = "未接続";
}

if (segments) {
  segments.replaceChildren(emptySegmentHint());
}

setAuthorized(false);
setMode(mode);
setActivity("idle");
syncConnectionPanelVisibility();

if (wsUrlInput) {
  wsUrlInput.value = localStorage.getItem(WS_URL_KEY) ?? defaultWsUrl();
}

const buildInfo = document.querySelector<HTMLSpanElement>("#buildInfo");
if (buildInfo) {
  buildInfo.textContent = CLIENT_BUILD;
}

settingsToggleButton?.addEventListener("click", () => {
  settingsOpen = !settingsOpen;
  syncConnectionPanelVisibility();
});

connectButton?.addEventListener("click", () => {
  shouldReconnect = true;
  settingsOpen = false;
  syncConnectionPanelVisibility();
  connect();
});

disconnectButton?.addEventListener("click", () => {
  shouldReconnect = false;
  clearReconnectTimer();
  clearHeartbeat();
  void releaseWakeLock();
  setAuthorized(false);
  socket?.close();
  socket = null;
  setConnectionState("切断", "disconnected");
  setActivity("idle");
  showToast("切断しました");
});

leftClickButton?.addEventListener("click", () => sendButton("left_click", "click"));
rightClickButton?.addEventListener("click", () => sendButton("right_click", "click"));
for (const button of modeButtons) {
  button.addEventListener("click", () => {
    const nextMode = button.dataset.mode;
    if (isDictationMode(nextMode) && nextMode !== mode) {
      sendJson("mode.set", { mode: nextMode });
    }
  });
}
confirmSegmentsButton?.addEventListener("click", () => sendJson("segment.confirm", {}));
clearSegmentsButton?.addEventListener("click", () => confirmClearSegments());

pttButton?.addEventListener("pointerdown", (event) => {
  event.preventDefault();
  if (pttActive && pttLocked) {
    pttLocked = false;
    endPtt();
    return;
  }
  if (pttActive || !authorized) {
    return;
  }
  pttPointerId = event.pointerId;
  pttHoldWanted = true;
  pttButton.setPointerCapture(event.pointerId);
  pttLockTimer = window.setTimeout(() => {
    if (!pttHoldWanted || !pttActive) {
      return;
    }
    pttLocked = true;
    updatePttButton();
    vibrate([18, 30, 18]);
    showToast("PTTをロックしました");
    debugLog("ptt.locked");
  }, PTT_LOCK_MS);
  void beginPtt();
});

pttButton?.addEventListener("pointerup", (event) => finishPttPointer(event.pointerId));
pttButton?.addEventListener("pointercancel", (event) => {
  debugLog("ptt.pointercancel", { active: pttActive, locked: pttLocked });
  finishPttPointer(event.pointerId);
});

// Android は長押し約500msで contextmenu を発火し pointercancel でタッチを
// 中断するため、PTTロング押しや2本指スクロールが途中で切れる。抑止する。
for (const element of [touchpad, pttButton]) {
  element?.addEventListener("contextmenu", (event) => {
    event.preventDefault();
    debugLog("contextmenu", { target: element === touchpad ? "touchpad" : "ptt" });
  });
}

if (touchpad) {
  attachTouchpadGestures(touchpad);

  touchpad.addEventListener("wheel", (event) => {
    event.preventDefault();
    sendJson("pointer.scroll", {
      dx: Math.sign(event.deltaX),
      dy: -Math.sign(event.deltaY),
    });
  });
}

if (shouldReconnect) {
  connect();
}

if ("serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    let refreshing = false;
    navigator.serviceWorker.addEventListener("controllerchange", () => {
      if (refreshing) {
        return;
      }
      refreshing = true;
      window.location.reload();
    });

    navigator.serviceWorker
      .register("/service-worker.js", { updateViaCache: "none" })
      .then((registration) => registration.update())
      .catch((error: unknown) => {
        console.warn("service worker registration failed", error);
      });
  });
}

document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") {
    // バックグラウンド復帰でも新しいビルドを取りにいく(取得後は
    // controllerchange 経由で自動リロードされる)。
    if ("serviceWorker" in navigator) {
      void navigator.serviceWorker.getRegistration().then((registration) => registration?.update());
    }
  }
  if (document.visibilityState === "visible" && shouldReconnect) {
    void requestWakeLock();
    if (!socket || socket.readyState === WebSocket.CLOSED) {
      connect();
    }
  }
});

function finishPttPointer(pointerId: number): void {
  if (pttPointerId !== pointerId) {
    return;
  }
  pttButton?.releasePointerCapture(pointerId);
  pttPointerId = null;
  pttHoldWanted = false;
  clearPttLockTimer();
  if (!pttLocked) {
    endPtt();
  } else {
    updatePttButton();
  }
}

function attachTouchpadGestures(element: HTMLElement): void {
  type TouchPoint = {
    x: number;
    y: number;
  };

  const points = new Map<number, TouchPoint>();
  let maxPointers = 0;
  let totalMove = 0;
  let scrollRemainderX = 0;
  let scrollRemainderY = 0;

  element.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    element.setPointerCapture(event.pointerId);
    points.set(event.pointerId, { x: event.clientX, y: event.clientY });
    maxPointers = Math.max(maxPointers, points.size);
    element.dataset.active = "true";
  });

  element.addEventListener("pointermove", (event) => {
    const point = points.get(event.pointerId);
    if (!point) {
      return;
    }

    event.preventDefault();
    const previousCentroid = centroid(points);
    const dx = event.clientX - point.x;
    const dy = event.clientY - point.y;
    point.x = event.clientX;
    point.y = event.clientY;

    if (points.size === 1 && maxPointers === 1) {
      totalMove += Math.hypot(dx, dy);
      // タップ判定の範囲内はカーソルを動かさない。タップ時の指のブレで
      // カーソルが動くと、デスクトップ側のダブルクリック判定(距離)が壊れる。
      if (totalMove <= TAP_SLOP_PX) {
        return;
      }
      const pointerDx = Math.round(dx);
      const pointerDy = Math.round(dy);
      if (pointerDx !== 0 || pointerDy !== 0) {
        sendPointerDelta(pointerDx, pointerDy);
      }
      return;
    }

    if (points.size >= 2) {
      const currentCentroid = centroid(points);
      const scrollDx = currentCentroid.x - previousCentroid.x;
      const scrollDy = currentCentroid.y - previousCentroid.y;
      totalMove += Math.hypot(scrollDx, scrollDy);
      scrollRemainderX += scrollDx;
      scrollRemainderY += scrollDy;
      const scrollStepsX = Math.trunc(scrollRemainderX / SCROLL_STEP_PX);
      const scrollStepsY = Math.trunc(scrollRemainderY / SCROLL_STEP_PX);
      if (scrollStepsX !== 0 || scrollStepsY !== 0) {
        sendJson("pointer.scroll", {
          dx: scrollStepsX,
          dy: -scrollStepsY,
        });
        scrollRemainderX -= scrollStepsX * SCROLL_STEP_PX;
        scrollRemainderY -= scrollStepsY * SCROLL_STEP_PX;
      }
    }
  });

  element.addEventListener("pointerup", (event) => {
    event.preventDefault();
    element.releasePointerCapture(event.pointerId);
    points.delete(event.pointerId);
    if (points.size > 0) {
      return;
    }
    element.dataset.active = "false";
    debugLog("touchpad.gesture-end", { maxPointers, totalMove: Math.round(totalMove) });
    if (totalMove <= TAP_SLOP_PX) {
      sendButton(maxPointers >= 2 ? "right_click" : "left_click", "click");
    }
    maxPointers = 0;
    totalMove = 0;
    scrollRemainderX = 0;
    scrollRemainderY = 0;
  });

  element.addEventListener("pointercancel", (event) => {
    points.delete(event.pointerId);
    debugLog("touchpad.pointercancel", { remaining: points.size, maxPointers });
    if (points.size === 0) {
      element.dataset.active = "false";
      maxPointers = 0;
      totalMove = 0;
      scrollRemainderX = 0;
      scrollRemainderY = 0;
    }
  });
}

function centroid(points: Map<number, { x: number; y: number }>): { x: number; y: number } {
  let x = 0;
  let y = 0;
  for (const point of points.values()) {
    x += point.x;
    y += point.y;
  }
  const count = Math.max(1, points.size);
  return { x: x / count, y: y / count };
}

function emptySegmentHint(): HTMLElement {
  const element = document.createElement("p");
  element.className = "empty-segments";
  element.textContent = "認識セグメントはまだありません";
  return element;
}

function connect(): void {
  clearReconnectTimer();

  if (!wsUrlInput?.value) {
    settingsOpen = true;
    syncConnectionPanelVisibility();
    setConnectionState("URL未設定", "error");
    showToast("WebSocket URLを入力してください");
    return;
  }

  socket?.close();
  setAuthorized(false);
  socket = new WebSocket(wsUrlInput.value);
  socket.binaryType = "arraybuffer";
  attemptedResume = false;
  lastMessageAt = Date.now();
  setConnectionState("接続中", "connecting");

  socket.addEventListener("open", () => {
    reconnectAttempts = 0;
    startHeartbeat();
    void requestWakeLock();
    setConnectionState("認証中", "connecting");
    sendJson("client.hello", {
      clientName: "ywhisp PWA",
      clientVersion: CLIENT_BUILD,
      protocolVersion: 1,
      capabilities: {
        audioPcm16: true,
        pointerBinaryFrames: true,
        wakeLock: "wakeLock" in navigator,
      },
    });

    const resumeToken = localStorage.getItem(PAIRING_TOKEN_KEY);
    if (resumeToken) {
      attemptedResume = true;
      sendJson("auth.resume", { pairingToken: resumeToken });
      return;
    }

    const pairingCode = pairingCodeInput?.value.trim();
    if (pairingCode) {
      sendJson("auth.pair_confirm", { pairingCode });
    } else {
      sendJson("auth.pair_request", { clientName: "ywhisp PWA" });
    }
  });

  socket.addEventListener("message", (event) => {
    if (typeof event.data !== "string") {
      return;
    }
    lastMessageAt = Date.now();
    handleMessage(JSON.parse(event.data) as Envelope);
  });

  socket.addEventListener("close", () => {
    socket = null;
    setAuthorized(false);
    clearHeartbeat();
    setConnectionState("切断", shouldReconnect ? "connecting" : "disconnected");
    if (shouldReconnect) {
      const delay = reconnectDelay();
      reconnectTimer = window.setTimeout(connect, delay);
    }
  });

  socket.addEventListener("error", () => {
    setConnectionState("接続エラー", "error");
    showToast("接続できませんでした");
  });
}

function handleMessage(envelope: Envelope): void {
  switch (envelope.type) {
    case "auth.challenge":
      settingsOpen = true;
      syncConnectionPanelVisibility();
      setConnectionState("コード待ち", "connecting");
      showToast("ペアリングコードを入力してください");
      break;
    case "auth.paired": {
      const token = envelope.payload.pairingToken;
      if (typeof token === "string") {
        localStorage.setItem(PAIRING_TOKEN_KEY, token);
      }
      saveCurrentWsUrl();
      settingsOpen = false;
      syncConnectionPanelVisibility();
      setAuthorized(true);
      setConnectionState("接続済み", "connected");
      showToast("接続しました");
      sendJson("state.subscribe", {});
      break;
    }
    case "state.snapshot": {
      setConnectionState("接続済み", "connected");
      const snapshotMode = envelope.payload.mode;
      if (isDictationMode(snapshotMode)) {
        setMode(snapshotMode);
      }
      const snapshotSegments = envelope.payload.segments;
      if (Array.isArray(snapshotSegments)) {
        renderSegments(snapshotSegments.filter(isSegment));
      }
      break;
    }
    case "state.patch": {
      const patchMode = envelope.payload.mode;
      if (isDictationMode(patchMode)) {
        setMode(patchMode);
      }
      const input = envelope.payload.input;
      if (isInputState(input)) {
        syncPttActive(input.pttActive);
        setRecognizing(input.recognizing);
      }
      if (socket?.readyState === WebSocket.OPEN) {
        setConnectionState("接続済み", "connected");
      }
      const patchSegments = envelope.payload.segments;
      if (Array.isArray(patchSegments)) {
        renderSegments(patchSegments.filter(isSegment));
      }
      break;
    }
    case "recognition.segment": {
      const segment = envelope.payload.segment;
      if (isSegment(segment)) {
        if (segment.mode) {
          setMode(segment.mode);
        }
        appendSegment(segment);
      }
      break;
    }
    case "command.result": {
      const matched = envelope.payload.matched;
      const action = envelope.payload.action;
      if (matched === true && typeof action === "string") {
        showToast(`コマンド: ${action}`);
      } else {
        showToast("コマンド未一致");
      }
      break;
    }
    case "error.protocol": {
      const code = envelope.payload.code;
      if (code === "unauthorized" && attemptedResume) {
        localStorage.removeItem(PAIRING_TOKEN_KEY);
        attemptedResume = false;
        setAuthorized(false);
        settingsOpen = true;
        syncConnectionPanelVisibility();
        const pairingCode = pairingCodeInput?.value.trim();
        if (pairingCode) {
          sendJson("auth.pair_confirm", { pairingCode });
        } else {
          sendJson("auth.pair_request", { clientName: "ywhisp PWA" });
        }
        setConnectionState("再ペアリング", "connecting");
        showToast("保存済みの接続情報が無効です");
        break;
      }
      const message = envelope.payload.message;
      showToast(typeof message === "string" ? message : "protocol error");
      break;
    }
  }
}

function sendButton(button: string, action: "press" | "release" | "click"): void {
  if (!authorized) {
    return;
  }
  sendJson("button.event", { button, action });
}

// スマホ実機のジェスチャー挙動をデーモンのログで追えるようにする。
function debugLog(event: string, detail: Record<string, unknown> = {}): void {
  console.debug("ywhisp", event, detail);
  sendJson("client.log", { event, ...detail });
}

function sendJson(type: string, payload: Record<string, unknown>): void {
  if (!socket || socket.readyState !== WebSocket.OPEN) {
    return;
  }

  const envelope: Envelope = {
    type,
    id: `client-${seq}`,
    seq,
    payload,
  };
  seq += 1;
  socket.send(JSON.stringify(envelope));
}

function confirmClearSegments(): void {
  if (!clearSegmentsButton) {
    return;
  }
  if (clearSegmentsConfirmTimer !== null) {
    window.clearTimeout(clearSegmentsConfirmTimer);
    clearSegmentsConfirmTimer = null;
    clearSegmentsButton.textContent = "クリア";
    sendJson("segment.clear", { reason: "user" });
    showToast("セグメントをクリアしました");
    return;
  }

  clearSegmentsButton.textContent = "もう一度";
  showToast("もう一度タップするとクリアします");
  clearSegmentsConfirmTimer = window.setTimeout(() => {
    clearSegmentsConfirmTimer = null;
    clearSegmentsButton.textContent = "クリア";
  }, 2200);
}

function sendPointerDelta(dx: number, dy: number): void {
  if (!authorized || !socket || socket.readyState !== WebSocket.OPEN) {
    return;
  }

  const buffer = new ArrayBuffer(14);
  const view = new DataView(buffer);
  view.setUint8(0, 0x76);
  view.setUint8(1, 0x01);
  view.setUint8(2, 0x01);
  view.setUint8(3, 0);
  view.setUint32(4, binarySeq, true);
  view.setInt16(8, clampI16(dx), true);
  view.setInt16(10, clampI16(dy), true);
  view.setUint16(12, 0, true);
  binarySeq += 1;
  socket.send(buffer);
}

function sendAudioPcm(payload: ArrayBuffer): void {
  if (!authorized || !pttActive || !socket || socket.readyState !== WebSocket.OPEN || payload.byteLength === 0) {
    return;
  }

  updateAudioLevel(payload);
  const buffer = new ArrayBuffer(24 + payload.byteLength);
  const view = new DataView(buffer);
  view.setUint8(0, 0x76);
  view.setUint8(1, 0x01);
  view.setUint8(2, 0x02);
  view.setUint8(3, 0);
  view.setUint32(4, binarySeq, true);
  view.setBigUint64(8, BigInt(Math.round(performance.timeOrigin * 1000 + performance.now() * 1000)), true);
  view.setUint32(16, 16000, true);
  view.setUint8(20, 1);
  view.setUint8(21, 1);
  view.setUint16(22, 0, true);
  new Uint8Array(buffer, 24).set(new Uint8Array(payload));
  binarySeq += 1;
  socket.send(buffer);
}

function updateAudioLevel(payload: ArrayBuffer): void {
  const samples = new Int16Array(payload);
  if (samples.length === 0) {
    setAudioLevel(0);
    return;
  }
  let sum = 0;
  for (const sample of samples) {
    const normalized = sample / 32768;
    sum += normalized * normalized;
  }
  const rms = Math.sqrt(sum / samples.length);
  setAudioLevel(Math.min(1, rms * 8));
}

function setAudioLevel(level: number): void {
  if (pttMeterFill) {
    pttMeterFill.style.transform = `scaleX(${Math.max(0, Math.min(1, level)).toFixed(3)})`;
  }
}

async function beginPtt(): Promise<void> {
  if (pttActive || !authorized) {
    return;
  }

  try {
    await ensureAudioCapture();
    if (!pttHoldWanted && !pttLocked) {
      return;
    }
    pttActive = true;
    updatePttButton();
    setRecognizing(false);
    vibrate(14);
    sendButton("ptt", "press");
    audioNode?.port.postMessage({ type: "set-active", active: true });
    startPttTimeout();
  } catch (error) {
    pttActive = false;
    clearPttTimeout();
    updatePttButton();
    showToast("マイク開始失敗。HTTPSで開いているか、マイク許可を確認してください。");
    console.warn("audio capture failed", error);
  }
}

function endPtt(): void {
  if (!pttActive) {
    return;
  }

  pttActive = false;
  audioNode?.port.postMessage({ type: "set-active", active: false });
  clearPttTimeout();
  clearPttLockTimer();
  pttHoldWanted = false;
  pttLocked = false;
  setAudioLevel(0);
  updatePttButton();
  setRecognizing(true);
  vibrate(10);
  sendButton("ptt", "release");
}

function setAuthorized(value: boolean): void {
  authorized = value;
  if (!value && pttActive) {
    pttActive = false;
    audioNode?.port.postMessage({ type: "set-active", active: false });
  }
  if (!value) {
    clearPttTimeout();
    clearPttLockTimer();
    pttHoldWanted = false;
    pttLocked = false;
    setRecognizing(false);
    setAudioLevel(0);
  }
  updatePttButton();
}

function syncPttActive(nextActive: boolean): void {
  if (pttActive === nextActive) {
    return;
  }
  pttActive = nextActive;
  if (!nextActive) {
    audioNode?.port.postMessage({ type: "set-active", active: false });
    clearPttTimeout();
    clearPttLockTimer();
    pttHoldWanted = false;
    pttLocked = false;
    setAudioLevel(0);
  }
  updatePttButton();
}

function startPttTimeout(): void {
  clearPttTimeout();
  pttTimeout = window.setTimeout(() => {
    if (pttActive) {
      endPtt();
    }
  }, MAX_PTT_MS);
}

function clearPttTimeout(): void {
  if (pttTimeout !== null) {
    window.clearTimeout(pttTimeout);
    pttTimeout = null;
  }
}

function clearPttLockTimer(): void {
  if (pttLockTimer !== null) {
    window.clearTimeout(pttLockTimer);
    pttLockTimer = null;
  }
}

function updatePttButton(): void {
  if (pttButton) {
    pttButton.disabled = !authorized;
    pttButton.dataset.active = pttActive ? "true" : "false";
    pttButton.dataset.locked = pttLocked ? "true" : "false";
  }
  if (pttDock) {
    pttDock.dataset.active = pttActive ? "true" : "false";
  }
  if (pttLabel) {
    pttLabel.textContent = pttActive ? (pttLocked ? "録音中" : "離すと認識") : "押して話す";
  }
  if (pttSubLabel) {
    if (!authorized) {
      pttSubLabel.textContent = "接続してください";
    } else if (pttLocked) {
      pttSubLabel.textContent = "タップで停止";
    } else if (pttActive) {
      pttSubLabel.textContent = "長押しでロック";
    } else {
      pttSubLabel.textContent = "長押しでロック";
    }
  }
}

async function ensureAudioCapture(): Promise<void> {
  if (audioContext && audioNode && microphoneStream) {
    if (audioContext.state === "suspended") {
      await audioContext.resume();
    }
    return;
  }

  microphoneStream = await navigator.mediaDevices.getUserMedia({
    audio: {
      channelCount: 1,
      echoCancellation: true,
      noiseSuppression: true,
      autoGainControl: true,
    },
  });
  audioContext = new AudioContext();
  await audioContext.audioWorklet.addModule("/audio-worklet.js");
  microphoneSource = audioContext.createMediaStreamSource(microphoneStream);
  audioNode = new AudioWorkletNode(audioContext, "ywhisp-pcm-processor");
  silentGain = audioContext.createGain();
  silentGain.gain.value = 0;
  audioNode.port.onmessage = (event: MessageEvent<ArrayBuffer>) => {
    if (event.data instanceof ArrayBuffer) {
      sendAudioPcm(event.data);
    }
  };
  microphoneSource.connect(audioNode);
  audioNode.connect(silentGain);
  silentGain.connect(audioContext.destination);
}

function setConnectionState(label: string, state: ConnectionState): void {
  if (connectionStatus) {
    connectionStatus.textContent = label;
  }
  if (connectionPill) {
    connectionPill.dataset.state = state;
  }
}

function setActivity(activity: "idle" | "recording" | "recognizing"): void {
  if (activityStatus) {
    activityStatus.dataset.activity = activity;
  }
  if (activityText) {
    activityText.textContent =
      activity === "recording" ? "録音中" : activity === "recognizing" ? "認識中" : "待機中";
  }
}

function setRecognizing(value: boolean): void {
  const wasRecognizing = recognizing;
  recognizing = value;
  if (pttActive) {
    setActivity("recording");
    return;
  }
  setActivity(value ? "recognizing" : "idle");
  if (wasRecognizing && !value) {
    vibrate(8);
  }
}

function showToast(message: string): void {
  if (!toast) {
    return;
  }
  toast.textContent = message;
  toast.hidden = false;
  if (toastTimer !== null) {
    window.clearTimeout(toastTimer);
  }
  toastTimer = window.setTimeout(() => {
    toast.hidden = true;
    toastTimer = null;
  }, 3200);
}

function vibrate(pattern: VibratePattern): void {
  if ("vibrate" in navigator) {
    navigator.vibrate(pattern);
  }
}

function syncConnectionPanelVisibility(): void {
  const hasToken = localStorage.getItem(PAIRING_TOKEN_KEY) !== null;
  if (connectionPanel) {
    connectionPanel.hidden = hasToken && !settingsOpen;
  }
  if (settingsToggleButton) {
    settingsToggleButton.setAttribute("aria-expanded", connectionPanel?.hidden ? "false" : "true");
  }
}

function saveCurrentWsUrl(): void {
  const wsUrl = wsUrlInput?.value.trim();
  if (wsUrl) {
    localStorage.setItem(WS_URL_KEY, wsUrl);
  }
}

function clearReconnectTimer(): void {
  if (reconnectTimer !== null) {
    window.clearTimeout(reconnectTimer);
    reconnectTimer = null;
  }
}

function startHeartbeat(): void {
  clearHeartbeat();
  heartbeatTimer = window.setInterval(() => {
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      return;
    }
    if (Date.now() - lastMessageAt > 45_000) {
      socket.close();
      return;
    }
    sendJson("client.ping", { now: Date.now() });
  }, 15_000);
}

function clearHeartbeat(): void {
  if (heartbeatTimer !== null) {
    window.clearInterval(heartbeatTimer);
    heartbeatTimer = null;
  }
}

function reconnectDelay(): number {
  reconnectAttempts += 1;
  return Math.min(10_000, 1000 * 2 ** Math.min(4, reconnectAttempts - 1));
}

async function requestWakeLock(): Promise<void> {
  if (document.visibilityState !== "visible" || wakeLock) {
    return;
  }
  const wakeLockApi = (navigator as NavigatorWithWakeLock).wakeLock;
  if (!wakeLockApi) {
    return;
  }
  try {
    wakeLock = await wakeLockApi.request("screen");
    wakeLock.addEventListener("release", () => {
      wakeLock = null;
    });
  } catch (error) {
    console.warn("wake lock request failed", error);
  }
}

async function releaseWakeLock(): Promise<void> {
  if (!wakeLock || wakeLock.released) {
    wakeLock = null;
    return;
  }
  const current = wakeLock;
  wakeLock = null;
  await current.release().catch((error: unknown) => {
    console.warn("wake lock release failed", error);
  });
}

function defaultWsUrl(): string {
  const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
  return `${protocol}//${window.location.host}/ws`;
}

function clampI16(value: number): number {
  return Math.max(-32768, Math.min(32767, value));
}

function appendSegment(segment: Segment): void {
  if (!segments) {
    return;
  }

  const item = document.createElement("div");
  item.className = "segment";
  item.dataset.segmentId = segment.id;
  if (segment.state) {
    item.dataset.state = segment.state;
  }
  item.dataset.selected = selectedSegmentId === segment.id ? "true" : "false";

  const textButton = document.createElement("button");
  textButton.type = "button";
  textButton.className = "segment-text";
  textButton.textContent = segment.text;
  textButton.addEventListener("click", () => {
    selectedSegmentId = selectedSegmentId === segment.id ? null : segment.id;
    markSelectedSegment();
  });

  const deleteButton = document.createElement("button");
  deleteButton.type = "button";
  deleteButton.className = "segment-delete";
  deleteButton.textContent = "削除";
  deleteButton.disabled = segment.deletable === false;
  deleteButton.addEventListener("click", () => {
    selectedSegmentId = null;
    sendJson("segment.delete", { segmentId: segment.id });
  });

  item.append(textButton, deleteButton);
  const empty = segments.querySelector(".empty-segments");
  empty?.remove();
  segments.append(item);
}

function renderSegments(nextSegments: Segment[]): void {
  if (!segments) {
    return;
  }
  if (selectedSegmentId && !nextSegments.some((segment) => segment.id === selectedSegmentId)) {
    selectedSegmentId = null;
  }
  if (nextSegments.length === 0) {
    segments.replaceChildren(emptySegmentHint());
    return;
  }
  segments.replaceChildren();
  for (const segment of nextSegments) {
    appendSegment(segment);
  }
}

function markSelectedSegment(): void {
  if (!segments) {
    return;
  }
  for (const item of Array.from(segments.querySelectorAll<HTMLElement>(".segment"))) {
    item.dataset.selected = item.dataset.segmentId === selectedSegmentId ? "true" : "false";
  }
}

function isInputState(value: unknown): value is { pttActive: boolean; recognizing: boolean } {
  if (!value || typeof value !== "object") {
    return false;
  }
  const input = value as Record<string, unknown>;
  return typeof input.pttActive === "boolean" && typeof input.recognizing === "boolean";
}

function isSegment(value: unknown): value is Segment {
  if (!value || typeof value !== "object") {
    return false;
  }
  const segment = value as Record<string, unknown>;
  return (
    typeof segment.id === "string" &&
    typeof segment.text === "string" &&
    (segment.mode === undefined || isDictationMode(segment.mode)) &&
    (segment.state === undefined ||
      segment.state === "draft" ||
      segment.state === "inserted" ||
      segment.state === "deleted" ||
      segment.state === "committed") &&
    (segment.deletable === undefined || typeof segment.deletable === "boolean")
  );
}

function isDictationMode(value: unknown): value is DictationMode {
  return value === "draft" || value === "immediate" || value === "command";
}

function setMode(nextMode: DictationMode): void {
  mode = nextMode;
  selectedSegmentId = null;
  markSelectedSegment();
  for (const button of modeButtons) {
    const selected = button.dataset.mode === mode;
    button.setAttribute("aria-pressed", selected ? "true" : "false");
  }
  if (confirmSegmentsButton) {
    confirmSegmentsButton.disabled = mode !== "draft";
    confirmSegmentsButton.title = mode === "draft" ? "" : "下書きモードでのみ確定できます";
  }
}
