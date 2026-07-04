# ADR 0009: NixOS module による常用統合

## 状態

採用。

## 文脈

M6 では、ywhisp を NixOS 設定に追加し、`nixos-rebuild switch` 後に常用できる状態へ近づける。
PC 側 daemon は `/dev/uinput`、TLS 証明書、whisper model、GNOME Shell extension、command dictionary、journal logging を必要とする。
PWA 側はスマホの画面消灯と Wi-Fi 瞬断に耐える必要がある。

## 決定

flake が公開する `nixosModules.ywhisp` は、同じ flake の `packages.ywhispd` と `packages.gnomeExtension` を既定 package として使う。
module は次を宣言する。

- `/dev/uinput` の udev rule。
- 指定ユーザーの `input` group 追加。
- `systemd.user.services.ywhispd`。
- firewall port option。
- command dictionary の `configText` 生成。
- `RUST_LOG` の `logLevel` option。
- GNOME Shell extension package の system-wide install。
- 明示された場合の dconf profile による enabled extension 管理。

GNOME Shell extension の有効化は GNOME user session の状態に属するため、既存の enabled extensions を壊さないように明示 option とする。
`enableGnomeExtension = true` の場合、`gnomeEnabledExtensions` の完全なリストを dconf profile に書く。

PWA は Screen Wake Lock を接続中に要求し、visibility が戻ったとき再取得する。
半開き接続は `client.ping` / `daemon.pong` とタイムアウトで検出し、自動再接続に戻す。
resume token が拒否された場合は token を破棄して pairing flow へ戻す。

## 結果

- NixOS 設定で daemon package、service、uinput、firewall、command config をまとめて管理できる。
- journalctl で ywhispd の起動、pairing、認識、command 実行を追える。
- pairing code の総当たりを抑えるため、daemon process ごとに失敗回数を制限する。
- PWA はホーム画面起動後も画面消灯と瞬断に少し強くなる。
- GNOME extension を dconf で管理する場合、他の enabled extensions も `gnomeEnabledExtensions` に列挙する必要がある。
