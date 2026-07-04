# ADR 0002: ポインタ移動のバイナリフレーム

## 状態

protocol version 1 の決定として採用する。

## 背景

ポインタ移動は高頻度で、遅延に敏感である。
多くの制御イベントでは JSON が扱いやすいが、タッチパッド操作中の pointer delta は animation frame ごとに発生し得る。

## 決定

`pointer.delta` は共有ヘッダを持つ WebSocket バイナリフレームで送る。
相対移動量 `dx`/`dy` は signed 16-bit とする。
scroll と button event は頻度が低く、意味の読みやすさを優先して JSON のままとする。

## 結果

- デーモンは JSON allocation なしでポインタ移動を処理できる。
- 同じバイナリヘッダを PCM 音声フレームにも使える。
- M1 で runtime protocol code を追加したら、client 側の frame 生成を test 対象にする。
