# ywhisp プロトコル

この文書は、ywhisp クライアントと ywhispd デーモンがやり取りするプロトコルの単一の真実である。
初期実装では HTTPS と WebSocket を使うが、イベントの意味論はトランスポートに依存させない。
将来 BLE など別のローカルトランスポートを使う場合も、このイベント定義を再利用する。

## 目的

- 同一 LAN 上の信頼済みスマホから GNOME Wayland デスクトップを操作する。
- HID 注入、テキスト挿入、Backspace 削除、コマンド実行、音声認識はすべてデーモンが担当する。
- 再接続と状態再同期を通常のプロトコル動作として扱う。
- デスクトップに影響するイベントは、ペアリング済み接続からのみ受け付ける。

## トランスポート対応

WebSocket エンドポイントはデーモンが次の URL で公開する。

```text
wss://<host>:<port>/ws
```

WebSocket のテキストメッセージは UTF-8 の JSON envelope を運ぶ。
WebSocket のバイナリメッセージは、高頻度のポインタ移動と PCM 音声のためのコンパクトなフレームを運ぶ。

バイナリフレーム内の複数バイト整数は little endian とする。

## セッションライフサイクル

初回ペアリング:

1. クライアントが WebSocket 接続を開く。
2. デーモンが `daemon.hello` を送る。
3. クライアントが `client.hello` を送る。
4. クライアントが `auth.pair_request` を送る。
5. デーモンは 6 桁コードをログまたは端末に表示し、クライアントへ `auth.challenge` を送る。
6. クライアントが `auth.pair_confirm` でコードを送る。
7. デーモンが `auth.paired` で opaque な resume token を返し、接続を認可済みにする。
8. クライアントが `state.subscribe` を送る。
9. デーモンが `state.snapshot` を送る。

保存済み token による再接続:

1. クライアントが WebSocket 接続を開く。
2. デーモンが `daemon.hello` を送る。
3. クライアントが `client.hello` を送る。
4. クライアントが `auth.resume` で保存済み token を送る。
5. token が有効なら、デーモンは `auth.paired` を返して接続を認可済みにする。
   デーモンはこの時点で token を rotate してよい。
   クライアントは `auth.paired.pairingToken` を常に保存済み token として上書きする。
6. token が無効なら、デーモンは `error.protocol` の `unauthorized` を返す。
7. 認可済みになったクライアントが `state.subscribe` を送る。
8. デーモンが `state.snapshot` を送る。

デーモンは、未認可接続から届いたデスクトップ操作イベントを必ず無視する。
可能な場合は、未認可イベントに対して構造化エラーを返す。

## JSON Envelope

すべての JSON メッセージは次の形を取る。

```json
{
  "type": "namespace.event",
  "id": "01JZ0000000000000000000000",
  "seq": 42,
  "payload": {}
}
```

- `type`: イベント名。
- `id`: クライアントまたはデーモンが生成する一意なメッセージ ID。
- `seq`: 接続内で送信者ごとに単調増加するシーケンス番号。
  クライアントとデーモンは、それぞれ独立した counter を持つ。
- `payload`: イベント固有のオブジェクト。

JSON 制御メッセージでは `id` と `seq` を必須とする。
バイナリフレームは独自のシーケンス番号を持つ。

## バイナリフレームヘッダ

すべてのバイナリフレームは次のヘッダで始まる。

```text
byte 0      magic: 0x76 ('v')
byte 1      version: 0x01
byte 2      frame kind
byte 3      flags
bytes 4-7   sequence number (u32)
bytes 8..   payload
```

frame kind:

| 値 | 名前 | 方向 |
|---:|---|---|
| 0x01 | `pointer.delta` | client -> daemon |
| 0x02 | `audio.pcm16` | client -> daemon |

未知の frame kind は `error.protocol` で拒否する。

## クライアントからデーモンへのイベント

### client.hello

クライアントの能力を宣言する。

```json
{
  "type": "client.hello",
  "id": "msg-1",
  "seq": 1,
  "payload": {
    "clientName": "Pixel PWA",
    "protocolVersion": 1,
    "capabilities": {
      "audioPcm16": true,
      "pointerBinaryFrames": true,
      "wakeLock": true
    }
  }
}
```

### auth.pair_request

新しいペアリング challenge を要求する。

```json
{
  "type": "auth.pair_request",
  "id": "msg-2",
  "seq": 2,
  "payload": {
    "clientName": "Pixel PWA"
  }
}
```

### auth.pair_confirm

デーモンが表示した 6 桁コードでペアリングを完了する。

```json
{
  "type": "auth.pair_confirm",
  "id": "msg-3",
  "seq": 3,
  "payload": {
    "pairingCode": "123456"
  }
}
```

### auth.resume

保存済み token で再接続を認可する。
この経路では `auth.challenge` を送らない。

```json
{
  "type": "auth.resume",
  "id": "msg-4",
  "seq": 4,
  "payload": {
    "pairingToken": "opaque-token-from-daemon"
  }
}
```

### state.subscribe

現在状態の snapshot と以後の状態更新を要求する。

```json
{
  "type": "state.subscribe",
  "id": "msg-5",
  "seq": 5,
  "payload": {}
}
```

### client.ping

接続の半開きを検出するための軽量 heartbeat である。
デスクトップ操作ではないため、未認可状態でも送ってよい。

```json
{
  "type": "client.ping",
  "id": "msg-6",
  "seq": 6,
  "payload": {
    "now": 1760000000000
  }
}
```

### pointer.delta バイナリフレーム

相対量でポインタを動かす。
高頻度かつ低遅延が必要なため JSON ではなくバイナリフレームを使う。

payload:

```text
bytes 8-9    dx (i16)
bytes 10-11  dy (i16)
bytes 12-13  client timestamp delta in milliseconds (u16, 診断用)
```

デーモンは設定済みの感度と加速度を適用する。
クライアントは 1 animation frame 以内の移動を合成してよいが、それ以上のバッファリングは避ける。

### pointer.scroll

相対 wheel 単位でスクロールする。

```json
{
  "type": "pointer.scroll",
  "id": "msg-6",
  "seq": 6,
  "payload": {
    "dx": 0,
    "dy": -3
  }
}
```

### button.event

ボタン押下、解放、クリックを表す。

```json
{
  "type": "button.event",
  "id": "msg-7",
  "seq": 7,
  "payload": {
    "button": "left_click",
    "action": "press"
  }
}
```

button:

- `left_click`
- `right_click`
- `ptt`
- `confirm`
- `mode_toggle`

action:

- `press`
- `release`
- `click`

### gesture.event

クライアントが検出した高水準ジェスチャを表す。

```json
{
  "type": "gesture.event",
  "id": "msg-8",
  "seq": 8,
  "payload": {
    "gesture": "tap",
    "x": 120,
    "y": 240
  }
}
```

gesture:

- `tap`
- `swipe_left`
- `swipe_right`
- `swipe_up`
- `swipe_down`

### audio.pcm16 バイナリフレーム

PTT が押されている間だけ、生のマイク音声を送る。

payload:

```text
bytes 8-15   capture timestamp in microseconds (u64)
bytes 16-19  sample rate, must be 16000 (u32)
byte 20      channel count, must be 1
byte 21      sample format, must be 1 for signed 16-bit PCM
bytes 22-23  reserved
bytes 24..   interleaved PCM samples
```

圧縮コンテナは送らない。
PTT press で capture を開始し、PTT release で utterance を閉じて認識を開始する。

### segment.delete

セグメント削除を要求する。

```json
{
  "type": "segment.delete",
  "id": "msg-9",
  "seq": 9,
  "payload": {
    "segmentId": "seg-1"
  }
}
```

ドラフトモードでは任意の draft segment を削除できる。
即時モードでは直近に挿入した segment だけを削除できる。
それ以外は `error.segment_not_deletable` を返す。

### segment.confirm

現在の draft segment 全体を確定し、フォーカス中のデスクトップテキスト領域へ挿入する。

```json
{
  "type": "segment.confirm",
  "id": "msg-10",
  "seq": 10,
  "payload": {}
}
```

### segment.clear

テキストを挿入せず、draft 状態をすべて消す。

```json
{
  "type": "segment.clear",
  "id": "msg-11",
  "seq": 11,
  "payload": {
    "reason": "user"
  }
}
```

### mode.set

ディクテーションモードを設定する。

```json
{
  "type": "mode.set",
  "id": "msg-12",
  "seq": 12,
  "payload": {
    "mode": "draft"
  }
}
```

mode:

- `draft`
- `immediate`
- `command`

## デーモンからクライアントへのイベント

### daemon.hello

デーモンの能力を宣言する。

```json
{
  "type": "daemon.hello",
  "id": "daemon-1",
  "seq": 1,
  "payload": {
    "protocolVersion": 1,
    "daemonName": "ywhispd",
    "requiresPairing": true
  }
}
```

### auth.challenge

アウトオブバンドのペアリングコードが準備できたことを知らせる。
コード自体は未認可チャンネルでは送らない。

```json
{
  "type": "auth.challenge",
  "id": "daemon-2",
  "seq": 2,
  "payload": {
    "expiresInSeconds": 120
  }
}
```

### auth.paired

認可成功を表し、opaque な resume token を返す。

```json
{
  "type": "auth.paired",
  "id": "daemon-3",
  "seq": 3,
  "payload": {
    "pairingToken": "opaque-token",
    "expiresAt": null
  }
}
```

### recognition.segment

新しく認識された utterance segment を通知する。

```json
{
  "type": "recognition.segment",
  "id": "daemon-4",
  "seq": 4,
  "payload": {
    "segment": {
      "id": "seg-1",
      "text": "こんにちは",
      "mode": "draft",
      "state": "draft",
      "deletable": true,
      "graphemeCount": 5,
      "createdAt": "2026-07-04T02:00:00Z"
    }
  }
}
```

### state.snapshot

初回同期または再接続時の完全な状態を送る。

```json
{
  "type": "state.snapshot",
  "id": "daemon-5",
  "seq": 5,
  "payload": {
    "connection": {
      "authorized": true,
      "status": "connected"
    },
    "mode": "draft",
    "segments": [],
    "input": {
      "pttActive": false,
      "recognizing": false
    },
    "errors": []
  }
}
```

### state.patch

差分状態を送る。
クライアントが適用できない場合は破棄し、次の snapshot を要求してよい。

```json
{
  "type": "state.patch",
  "id": "daemon-6",
  "seq": 6,
  "payload": {
    "mode": "immediate",
    "segments": []
  }
}
```

### command.result

command mode で認識した音声コマンドの実行結果を返す。

```json
{
  "type": "command.result",
  "id": "daemon-7",
  "seq": 7,
  "payload": {
    "matched": true,
    "transcript": "このタブを閉じる",
    "phrase": "このタブを閉じる",
    "action": "shortcut",
    "dryRun": false
  }
}
```

`matched` が `false` の場合、`phrase` と `action` は `null` になる。

### daemon.pong

`client.ping` への応答である。

```json
{
  "type": "daemon.pong",
  "id": "daemon-8",
  "seq": 8,
  "payload": {
    "ok": true
  }
}
```

### error.protocol

不正なメッセージ、未対応フレーム、認可失敗、状態遷移違反を通知する。

```json
{
  "type": "error.protocol",
  "id": "daemon-7",
  "seq": 7,
  "payload": {
    "code": "unauthorized",
    "message": "pairing is required before desktop control events",
    "recoverable": true,
    "relatedMessageId": "msg-6"
  }
}
```

error code:

- `unauthorized`
- `invalid_json`
- `invalid_binary_frame`
- `unsupported_protocol_version`
- `unsupported_audio_format`
- `segment_not_found`
- `segment_not_deletable`
- `recognition_failed`
- `desktop_injection_failed`
- `command_not_found`
- `command_failed`

## セグメント意味論

セグメント状態の真実はデーモンが保持する。
クライアントは状態を表示し、操作要求を送るだけである。

segment state:

- `draft`: 認識済みだが未挿入。
- `inserted`: デスクトップへ挿入済み。
- `deleted`: draft から削除済み、またはデスクトップから Backspace 済み。
- `committed`: draft batch の確定として挿入済み。

segment object の `deletable` は、現在の mode と stack 状態で PWA が削除要求を出してよいかを表す。
PWA は `deletable: false` の segment を disabled 表示する。

ドラフトモード:

- PTT release ごとに 1 つの `draft` segment を作る。
- `segment.delete` は任意の draft segment を削除できる。
- `segment.confirm` は draft text を結合して挿入し、draft 状態を消す。

即時モード:

- PTT release ごとに 1 segment を即時挿入する。
- デーモンは挿入した grapheme count を stack に記録する。
- 削除できるのは stack top の segment だけである。
- pointer click、明示的な mode change、またはテキストカーソルを移動し得るデスクトップ操作が発生したら、即時削除 stack を消す。

## バージョニング

初期プロトコルバージョンは `1` とする。
イベントフィールドの追加は互換変更として許可する。
フィールド削除、バイナリフレーム layout 変更、セグメント意味論の変更には、新しい protocol version と ADR が必要である。
