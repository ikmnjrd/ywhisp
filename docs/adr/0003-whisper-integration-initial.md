# ADR 0003: whisper 統合の初期方針

## 状態

M0 の計画上の決定として採用する。

## 背景

仕様では `whisper-rs` と whisper.cpp subprocess のどちらも許容されている。
最初の音声 milestone では、日本語と英語を認識しつつ、NixOS 上で model 配置を運用しやすくする必要がある。

## 決定

M2 の初期実装では、packaging や model loading の制約が見つからない限り、in-process の `whisper-rs` を優先する。

## 結果

- 音声 buffer を一時 WAV file にせず memory 上で扱える。
- daemon devShell と package closure に whisper.cpp の native library が必要になる。
- M2 でこの判断を変える場合は、実装前に ADR を更新する。
