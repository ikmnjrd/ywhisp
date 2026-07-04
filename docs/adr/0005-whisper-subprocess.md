# ADR 0005: whisper.cpp subprocess 認識

## 状態

M2 の決定として採用する。

## 背景

M2 では、PWA から送られた 16kHz/16bit/mono PCM を PC 側で認識し、認識結果を PWA に返す必要がある。
M0 では `whisper-rs` を優先候補にしていたが、Nix package と CLI 検証を早く安定させるには、既存の `whisper-cpp` package が提供する `whisper-cli` を使う方が小さく実装できる。

## 決定

M2 では daemon が PCM buffer を一時 WAV file に書き出し、`whisper-cli -m <model> -f <wav> -l auto -nt -np` を subprocess として実行する。
`--whisper-model` が指定されていない場合は認識を失敗させる。
CI とローカル結合確認用には `--mock-transcript` を用意し、whisper model なしでも `recognition.segment` 経路を検証できるようにする。

## 結果

- Nix package の `whisper-cpp` をそのまま使える。
- daemon process と whisper runtime を分離でき、M2 の失敗範囲を小さくできる。
- utterance ごとに一時 WAV file と subprocess 起動が発生するため、低遅延化は M2 の範囲外とする。
- 将来 `whisper-rs` に戻す場合は、この ADR を置き換える。
