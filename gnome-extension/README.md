# ywhisp GNOME Shell 拡張

この拡張は、ywhispd から GNOME Wayland のウィンドウ操作を呼び出すための D-Bus interface を提供する。
`org.gnome.Shell.Eval` は使わない。

公開する session bus name は `dev.ywhisp.Shell`、object path は `/dev/ywhisp/Shell`、interface は `dev.ywhisp.Shell` である。

M5 では次の method を提供する。

- `ListWindows() -> a{sv}`: 現在の window の簡易一覧を返す。
- `FocusWindow(s handle) -> b`: handle に一致する window を focus する。
- `CloseFocusedWindow() -> b`: 現在 focus されている window を閉じる。

この拡張は GNOME Shell extension として読み込まれる必要がある。
常用化と NixOS module からの有効化は M6 で扱う。
