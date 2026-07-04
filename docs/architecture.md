# アーキテクチャ

ywhisp は、NixOS 上の GNOME Wayland デスクトップをスマホ PWA から操作するローカルファーストの入力システムである。
初期実装のクライアントは Android Chrome 上の PWA のみとする。
デスクトップへ影響する操作は、すべてデーモンが所有する。

## コンポーネント

- `pwa/`: TypeScript PWA。タッチ入力とマイク入力を取得し、接続状態、mode、セグメント状態を表示し、プロトコルイベントを送る。M2 では `AudioWorklet` で 16kHz/16bit/mono PCM を生成する。M4 では draft/immediate mode の segment 操作 UI を提供する。M5 では command result を表示する。M6 では Wake Lock と heartbeat/reconnect を担当する。
- `daemon/crates/protocol/`: Rust 側のプロトコル定数と共有ドメイン型。
- `daemon/crates/ywhispd/`: Rust デーモン本体。M1 では HTTPS、WebSocket、pairing、uinput ポインタ操作、mock 入力を提供する。M2 では PCM 音声受信と whisper.cpp subprocess 認識を提供する。M3 では `wl-copy` / `wl-paste` と uinput keyboard によるテキスト挿入を提供する。M4 では draft/immediate mode の segment 状態と削除 stack を保持する。M5 では config.toml のコマンド辞書、アプリ起動、ショートカット注入、D-Bus 呼び出しを提供する。
- `gnome-extension/`: `dev.ywhisp.Shell` D-Bus interface を提供する GNOME Shell extension。
- `nix/`: NixOS module と package 統合。M6 では ywhispd と GNOME extension package の既定値、systemd user service、udev rule、firewall、command config 生成、journal logging を提供する。

## 信頼境界

スマホは、ペアリングが完了するまで信頼しない。
LAN 内の通信であっても、未認可クライアントから届いたデスクトップ操作イベントは必ず拒否する。
HTTPS はマイク権限とローカル通信の保護のために使い、ペアリングはデスクトップ操作権限を守るために使う。

## 状態の所有権

次の状態はデーモンが authoritative に保持する。

- 接続の認可状態。
- ディクテーションモード。
- セグメント一覧と削除可否。
- 即時モードの挿入 stack。
- 認識エラーと desktop injection エラー。

PWA は view/controller に徹する。
pairing token と UI preference は保存してよいが、再接続時は必ずデーモンへ `state.snapshot` を要求する。

## M5 の範囲

M5 では、command mode で認識文字列を command dictionary に照合する。
辞書は `~/.config/ywhisp/config.toml` または `--config` で指定した TOML を読む。
action は `launch`、`shortcut`、`dbus`、`spawn` を持つ。

`launch` は `gio launch` を使う。
`shortcut` は uinput keyboard で key combination を送る。
`dbus` は GNOME Shell extension が公開する `dev.ywhisp.Shell` を呼ぶ。
`spawn` は明示的に設定されたローカルコマンドを実行する。

PWA は command execution を行わない。
PWA は mode と `command.result` を表示し、実行責務とデスクトップ権限は daemon に集約する。

## M6 の範囲

M6 では、NixOS module から常用構成を宣言できるようにする。
flake が公開する `nixosModules.ywhisp` から使う場合、module は `ywhispd` package と GNOME Shell extension package を既定値として持つ。
module は uinput udev rule、input group 追加、systemd user service、firewall option、command dictionary 生成、log level をまとめて設定する。

PWA は接続中に Screen Wake Lock を要求する。
WebSocket は `client.ping` / `daemon.pong` で半開きを検知し、一定時間応答がなければ close して自動再接続へ進む。
resume token が拒否された場合は保存済み token を破棄し、pairing flow へ戻る。
pairing code の失敗は daemon process ごとに回数制限を持つ。
