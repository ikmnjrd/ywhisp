# ADR 0007: daemon が所有するセグメント状態

## 状態

採用。

## 文脈

M4 では、ドラフトモードと即時モードの両方で segment の表示、削除、確定を扱う。
PWA はユーザーが触る画面を持つが、デスクトップへの挿入、Backspace 削除、削除 stack の安全条件は daemon 側の状態に依存する。
クライアントが削除可否を独自判断すると、再接続や複数操作の競合時にデスクトップ状態と表示がずれる。

## 決定

segment 一覧、mode、削除 stack は daemon が authoritative に保持する。
PWA は `state.snapshot` と `state.patch` を表示に反映し、ユーザー操作は `segment.delete`、`segment.confirm`、`segment.clear`、`mode.set` または `button.event` として要求するだけにする。

ドラフトモードでは、任意の draft segment を削除できる。
確定時は残った draft text をまとめて挿入し、draft 一覧を空にする。

即時モードでは、PTT release ごとに認識結果を即時挿入し、挿入済み segment を stack に積む。
削除できるのは stack top だけである。
左クリック、右クリック、スクロール、mode change では、ユーザーがテキストカーソルを動かした可能性があるため削除 stack をクリアする。

## 結果

- PWA は再接続時に daemon から状態を受け直せばよい。
- 即時モードの中間 segment 削除は行わないため、意図しない Backspace を避けられる。
- pointer move だけでは stack をクリアしない。テキストカーソル移動に直結しない操作まで削除不能にすると、スマホ上の touchpad 操作と即時削除の相性が悪くなるためである。
- 将来、GNOME Shell extension からフォーカスやカーソル移動をより正確に検知できるようになったら、stack クリア条件をこの ADR の更新として見直す。
