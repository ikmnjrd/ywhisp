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

const connectionStatus = document.querySelector<HTMLSpanElement>("#connectionStatus");
const modeStatus = document.querySelector<HTMLSpanElement>("#modeStatus");
const touchpad = document.querySelector<HTMLElement>("#touchpad");
const segments = document.querySelector<HTMLElement>("#segments");
const wsUrlInput = document.querySelector<HTMLInputElement>("#wsUrl");
const pairingCodeInput = document.querySelector<HTMLInputElement>("#pairingCode");
const connectButton = document.querySelector<HTMLButtonElement>("#connect");
const disconnectButton = document.querySelector<HTMLButtonElement>("#disconnect");
const leftClickButton = document.querySelector<HTMLButtonElement>("#leftClick");
const rightClickButton = document.querySelector<HTMLButtonElement>("#rightClick");
const pttButton = document.querySelector<HTMLButtonElement>("#ptt");
const modeToggleButton = document.querySelector<HTMLButtonElement>("#modeToggle");
const confirmSegmentsButton = document.querySelector<HTMLButtonElement>("#confirmSegments");
const clearSegmentsButton = document.querySelector<HTMLButtonElement>("#clearSegments");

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
let shouldReconnect = false;
let lastPoint: { x: number; y: number; pointerId: number } | null = null;
let audioContext: AudioContext | null = null;
let audioNode: AudioWorkletNode | null = null;
let microphoneStream: MediaStream | null = null;
let microphoneSource: MediaStreamAudioSourceNode | null = null;
let silentGain: GainNode | null = null;
let pttActive = false;
let wakeLock: WakeLockSentinelLike | null = null;

if (connectionStatus) {
  connectionStatus.textContent = "未接続";
}

if (modeStatus) {
  modeStatus.textContent = mode;
}

if (segments) {
  segments.replaceChildren(emptySegmentHint());
}

setAuthorized(false);

if (wsUrlInput) {
  wsUrlInput.value = defaultWsUrl();
}

connectButton?.addEventListener("click", () => {
  shouldReconnect = true;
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
  setConnectionStatus("切断");
});

leftClickButton?.addEventListener("click", () => sendButton("left_click", "click"));
rightClickButton?.addEventListener("click", () => sendButton("right_click", "click"));
modeToggleButton?.addEventListener("click", () => sendButton("mode_toggle", "click"));
confirmSegmentsButton?.addEventListener("click", () => sendJson("segment.confirm", {}));
clearSegmentsButton?.addEventListener("click", () => sendJson("segment.clear", { reason: "user" }));

pttButton?.addEventListener("pointerdown", () => {
  void beginPtt();
});
pttButton?.addEventListener("pointerup", () => {
  endPtt();
});
pttButton?.addEventListener("pointercancel", () => {
  endPtt();
});

if (touchpad) {
  touchpad.addEventListener("pointerdown", (event) => {
    touchpad.setPointerCapture(event.pointerId);
    touchpad.dataset.active = "true";
    lastPoint = { x: event.clientX, y: event.clientY, pointerId: event.pointerId };
  });

  touchpad.addEventListener("pointermove", (event) => {
    if (!lastPoint || lastPoint.pointerId !== event.pointerId) {
      return;
    }

    const dx = Math.round(event.clientX - lastPoint.x);
    const dy = Math.round(event.clientY - lastPoint.y);
    lastPoint = { x: event.clientX, y: event.clientY, pointerId: event.pointerId };

    if (dx !== 0 || dy !== 0) {
      sendPointerDelta(dx, dy);
    }
  });

  touchpad.addEventListener("pointerup", (event) => {
    touchpad.releasePointerCapture(event.pointerId);
    touchpad.dataset.active = "false";
    lastPoint = null;
  });

  touchpad.addEventListener("pointercancel", () => {
    touchpad.dataset.active = "false";
    lastPoint = null;
  });

  touchpad.addEventListener("wheel", (event) => {
    event.preventDefault();
    sendJson("pointer.scroll", {
      dx: Math.sign(event.deltaX),
      dy: -Math.sign(event.deltaY),
    });
  });
}

if ("serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    navigator.serviceWorker.register("/service-worker.js").catch((error: unknown) => {
      console.warn("service worker registration failed", error);
    });
  });
}

document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible" && shouldReconnect) {
    void requestWakeLock();
    if (!socket || socket.readyState === WebSocket.CLOSED) {
      connect();
    }
  }
});

function emptySegmentHint(): HTMLElement {
  const element = document.createElement("p");
  element.className = "empty-segments";
  element.textContent = "認識セグメントはまだありません";
  return element;
}

function connect(): void {
  clearReconnectTimer();

  if (!wsUrlInput?.value) {
    setConnectionStatus("URL未設定");
    return;
  }

  socket?.close();
  setAuthorized(false);
  socket = new WebSocket(wsUrlInput.value);
  socket.binaryType = "arraybuffer";
  attemptedResume = false;
  lastMessageAt = Date.now();
  setConnectionStatus("接続中");

  socket.addEventListener("open", () => {
    reconnectAttempts = 0;
    startHeartbeat();
    void requestWakeLock();
    setConnectionStatus("認証中");
    sendJson("client.hello", {
      clientName: "ywhisp PWA",
      protocolVersion: 1,
      capabilities: {
        audioPcm16: true,
        pointerBinaryFrames: true,
        wakeLock: "wakeLock" in navigator,
      },
    });

    const resumeToken = localStorage.getItem("ywhisp.pairingToken");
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
    setConnectionStatus("切断");
    if (shouldReconnect) {
      const delay = reconnectDelay();
      reconnectTimer = window.setTimeout(connect, delay);
    }
  });

  socket.addEventListener("error", () => {
    setConnectionStatus("接続エラー");
  });
}

function handleMessage(envelope: Envelope): void {
  switch (envelope.type) {
    case "auth.challenge":
      setConnectionStatus("コード待ち");
      break;
    case "auth.paired": {
      const token = envelope.payload.pairingToken;
      if (typeof token === "string") {
        localStorage.setItem("ywhisp.pairingToken", token);
      }
      setAuthorized(true);
      setConnectionStatus("接続済み");
      sendJson("state.subscribe", {});
      break;
    }
    case "state.snapshot": {
      setConnectionStatus("接続済み");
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
        if (input.recognizing) {
          setConnectionStatus("認識中");
        } else if (socket?.readyState === WebSocket.OPEN) {
          setConnectionStatus("接続済み");
        }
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
        setConnectionStatus(`コマンド:${action}`);
      } else {
        setConnectionStatus("コマンド未一致");
      }
      break;
    }
    case "error.protocol": {
      const code = envelope.payload.code;
      if (code === "unauthorized" && attemptedResume) {
        localStorage.removeItem("ywhisp.pairingToken");
        attemptedResume = false;
        setAuthorized(false);
        const pairingCode = pairingCodeInput?.value.trim();
        if (pairingCode) {
          sendJson("auth.pair_confirm", { pairingCode });
        } else {
          sendJson("auth.pair_request", { clientName: "ywhisp PWA" });
        }
        setConnectionStatus("再ペアリング");
        break;
      }
      const message = envelope.payload.message;
      setConnectionStatus(typeof message === "string" ? message : "protocol error");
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

async function beginPtt(): Promise<void> {
  if (pttActive || !authorized) {
    return;
  }

  try {
    await ensureAudioCapture();
    pttActive = true;
    sendButton("ptt", "press");
    audioNode?.port.postMessage({ type: "set-active", active: true });
  } catch (error) {
    pttActive = false;
    setConnectionStatus("マイク開始失敗");
    console.warn("audio capture failed", error);
  }
}

function endPtt(): void {
  if (!pttActive) {
    return;
  }

  pttActive = false;
  audioNode?.port.postMessage({ type: "set-active", active: false });
  sendButton("ptt", "release");
}

function setAuthorized(value: boolean): void {
  authorized = value;
  if (pttButton) {
    pttButton.disabled = !value;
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

function setConnectionStatus(value: string): void {
  if (connectionStatus) {
    connectionStatus.textContent = value;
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

  const item = document.createElement("button");
  item.type = "button";
  item.className = "segment";
  item.dataset.segmentId = segment.id;
  if (segment.state) {
    item.dataset.state = segment.state;
  }
  item.disabled = segment.deletable === false;
  item.textContent = segment.text;
  item.addEventListener("click", () => {
    sendJson("segment.delete", { segmentId: segment.id });
  });
  const empty = segments.querySelector(".empty-segments");
  empty?.remove();
  segments.append(item);
}

function renderSegments(nextSegments: Segment[]): void {
  if (!segments) {
    return;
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
  if (modeStatus) {
    modeStatus.textContent = mode;
  }
  if (confirmSegmentsButton) {
    confirmSegmentsButton.disabled = mode !== "draft";
  }
  if (modeToggleButton) {
    modeToggleButton.textContent = mode === "command" ? "文章" : "モード";
  }
}
