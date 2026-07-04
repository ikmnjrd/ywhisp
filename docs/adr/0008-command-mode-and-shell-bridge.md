# ADR 0008: command mode と GNOME Shell bridge

## 状態

採用。

## 文脈

M5 では、音声認識結果を文章入力ではなくデスクトップ操作として扱う必要がある。
PWA はスマホ上の表示と操作に専念し、デスクトップ権限を持たせない方針である。
GNOME Wayland では `org.gnome.Shell.Eval` に依存しない必要がある。

## 決定

daemon に command mode を追加する。
command mode では、PTT release で得た認識文字列を `config.toml` の command dictionary に照合する。
一致した場合、daemon が action を実行し、PWA へ `command.result` を返す。

action は次の 4 種類にする。

- `launch`: `gio launch <desktop_id>` でアプリを起動する。
- `shortcut`: uinput keyboard で key combination を送る。
- `dbus`: session bus 上の `dev.ywhisp.Shell` を呼ぶ。
- `spawn`: 明示的に設定されたコマンドを実行する。

GNOME Shell 拡張は `dev.ywhisp.Shell` の D-Bus bridge に限定する。
M5 では `ListWindows`、`FocusWindow`、`CloseFocusedWindow` を提供する。
daemon は D-Bus action を通じてこの bridge を呼ぶ。

## 結果

- PWA にデスクトップ操作権限を持たせずに、音声コマンドを追加できる。
- command dictionary はユーザーが TOML で調整できる。
- `--dry-run-commands` により、アプリ起動やショートカットを実行せずに E2E を確認できる。
- GNOME Shell extension の有効化と NixOS module からの常用統合は M6 の範囲に残る。
