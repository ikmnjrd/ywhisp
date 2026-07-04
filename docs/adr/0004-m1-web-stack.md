# ADR 0004: M1 の WebSocket と mock 入力

## 状態

M1 の決定として採用する。

## 背景

M1 では、スマホ PWA から daemon へ接続し、タッチパッド操作で GNOME Wayland のポインタを動かす最初の E2E を作る必要がある。
同時に、実機スマホがなくても daemon の入力経路を検証できる mock client mode が必要である。

## 決定

daemon は `axum` と `axum-server` を使い、HTTPS static file 配信と WebSocket `/ws` を同一 process で提供する。
PWA は WebSocket JSON message と binary `pointer.delta` frame を送る。
pairing は M1 では in-memory の 6 桁 code と resume token とし、daemon restart で失効する。

mock client mode は 2 つ用意する。

- `ywhispd mock move|scroll|click`: 単発 event を input backend へ送って終了する。
- `--mock-fifo <path>`: daemon 起動中に FIFO から `move dx dy`、`scroll dx dy`、`click left|right` を読む。

## 結果

- 実機スマホなしで pointer path を確認できる。
- M1 の pairing token は永続化されないため、常用向けの token store は M6 までの課題として残る。
- HTTPS certificate は CLI で明示し、NixOS module でも `certFile` / `keyFile` として渡す。
