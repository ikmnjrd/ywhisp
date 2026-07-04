# ADR 0001: PWA クライアント構成

## 状態

M0 の決定として採用する。

## 背景

クライアントは Android Chrome PWA として動き、TypeScript で実装する。
Pointer Events、getUserMedia、AudioWorklet、Service Worker などの browser API を使う必要がある。
仕様では、軽量 framework または素の TypeScript が許可されている。

## 決定

M0 では素の TypeScript、browser API、小さな build script で始める。
TypeScript compiler は Nix devShell から提供し、build script が static asset を `pwa/dist` にコピーする。

## 結果

- 初期 shell に client runtime dependency が不要になる。
- 接続とプロトコル挙動が固まるまで UI を単純に保てる。
- M4 のセグメント UI が複雑になった場合は、この ADR を置き換えて Preact または Svelte を導入できる。
