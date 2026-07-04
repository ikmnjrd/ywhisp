# ywhisp

ywhisp は、Android スマホの PWA から NixOS / GNOME Wayland デスクトップを操作する入力システムである。
デーモンは PWA を配信し、HTTPS/WebSocket 経由でタッチ入力とマイク入力を受け取り、PC 側で音声認識を行い、Wayland 前提の安全な方法で入力を注入する。

M4 では PWA の PTT 中に録音した音声を daemon が認識し、ドラフトモードでは確定操作で、即時モードでは PTT release 時にフォーカス中のデスクトップ入力欄へテキストを挿入する。
daemon は `wl-copy` でクリップボードへ一時配置し、uinput keyboard から貼り付けショートカットを送る。
M5 では command mode を追加し、認識したフレーズを `config.toml` のコマンド辞書へ照合して、アプリ起動、ショートカット注入、または GNOME Shell D-Bus 呼び出しを実行する。
M6 では NixOS module、Wake Lock、再接続、ログ設定を常用向けに整える。

## リポジトリ構成

- `docs/protocol.md`: クライアント/デーモン間プロトコルの単一の真実。
- `daemon/`: デーモンと共有 protocol crate の Rust workspace。
- `pwa/`: TypeScript PWA shell。
- `gnome-extension/`: 将来の GNOME Shell extension。
- `nix/`: NixOS module と package 統合。

## M0 検証

daemon 側を確認する。

```sh
nix develop .#daemon -c sh -c 'cd daemon && cargo fmt --all --check'
nix develop .#daemon -c cargo clippy --manifest-path daemon/Cargo.toml --all-targets -- -D warnings
nix develop .#daemon -c cargo test --manifest-path daemon/Cargo.toml
```

PWA 側を確認する。

```sh
nix develop .#pwa -c npm --prefix pwa run lint
nix develop .#pwa -c npm --prefix pwa run build
```

PWA asset を同梱した daemon package を build する。

```sh
nix build .#ywhispd
```

flake output と NixOS module をまとめて確認する。

```sh
nix flake check
```

期待結果:

- すべてのコマンドが成功する。
- `result/bin/ywhispd --dev-http --static-dir pwa/dist` でローカル HTTP サーバーが起動する。

## M1 ローカル起動

開発中に TLS なしで PC 上だけ確認する場合は、PWA build 後に次を実行する。

```sh
nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- \
  --dev-http \
  --listen-address 127.0.0.1 \
  --listen-port 9443 \
  --static-dir pwa/dist \
  --pairing-code 123456 \
  --mock-transcript テスト認識
```

期待結果:

- `http://127.0.0.1:9443` で PWA が開く。
- daemon log に 6 桁の pairing code が表示される。
- PWA の WebSocket URL は `ws://127.0.0.1:9443/ws` になる。
- pairing code を入力して接続すると状態が「接続済み」になる。
- PTT を押して離すと、`--mock-transcript` の文字列がセグメントとして表示される。
- 「確定」を押すと、フォーカス中のデスクトップ入力欄へセグメントが挿入される。

実機スマホから使う場合は HTTPS が必要である。

## M2 whisper.cpp 認識

実際の音声認識には whisper.cpp model file が必要である。
多言語 model を指定して daemon を起動する。

```sh
nix run .#ywhispd -- \
  --cert ~/.config/ywhisp/certs/lan.pem \
  --key ~/.config/ywhisp/certs/lan-key.pem \
  --whisper-model /path/to/ggml-base.bin
```

`ywhispd` package は `whisper-cli` を wrapper 経由で見つける。
開発 shell では `whisper-cpp` も含まれるため、次のように直接起動できる。

```sh
nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- \
  --dev-http \
  --static-dir pwa/dist \
  --pairing-code 123456 \
  --whisper-model /path/to/ggml-base.bin
```

## M3 テキスト挿入

`segment.confirm` を受けた daemon は、draft segment を結合してデスクトップへ挿入する。
挿入は Wayland アプリへ直接 key event を送るのではなく、`wl-copy` で一時的にクリップボードへ置き、uinput keyboard で Ctrl+V を送る。
挿入後は直前のクリップボード内容を復元する。

開発中にクリップボードやフォーカス中アプリを変更したくない場合は、`--dry-run-text` を指定する。

```sh
nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- \
  --dev-http \
  --static-dir pwa/dist \
  --pairing-code 123456 \
  --mock-transcript テスト認識 \
  --dry-run-text
```

PWA で認識セグメントが表示されたあと、「確定」を押すと daemon log に挿入予定のテキストが記録される。
`--dry-run-text` を外すと、現在フォーカスしている入力欄へ貼り付けられる。
確定直後の削除は、記録した grapheme 数ぶん Backspace を送って行う。

## M4 セグメント修正 UI

PWA の「モード」ボタンで `draft` と `immediate` を切り替える。
現在の mode は上部の状態欄と `state.patch` で同期される。

ドラフトモードでは、PTT release ごとに draft segment が PWA の一覧へ追加される。
不要な segment はタップで削除し、「確定」で残りをまとめてデスクトップへ挿入する。
「クリア」は draft segment を挿入せずに消す。

即時モードでは、PTT release ごとに認識結果がすぐデスクトップへ挿入される。
PWA には挿入済み segment が表示され、削除できるのは stack top、つまり直近 segment だけである。
直近以外は disabled 表示になる。
左クリック、右クリック、スクロール、モード切替では削除 stack をクリアする。

dry-run で両モードを確認するには次を使う。

```sh
nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- \
  --dev-http \
  --static-dir pwa/dist \
  --pairing-code 123456 \
  --mock-transcript テスト認識 \
  --dry-run-text
```

期待結果:

- `draft` で PTT を押して離すと、PWA に draft segment が出る。
- draft segment をタップすると一覧から消える。
- draft segment を残して「確定」を押すと、daemon log に挿入予定テキストが出て一覧が空になる。
- 「モード」を押すと `immediate` になる。
- `immediate` で PTT を押して離すと、daemon log に挿入予定テキストが出て、挿入済み segment が一覧に出る。
- 挿入済み segment をタップすると、daemon log に Backspace 削除予定数が出る。

## M5 音声コマンドと GNOME 連携

command mode では、PTT release で得た認識文字列をコマンド辞書に照合する。
一致した場合、daemon が action を実行し、PWA には `command.result` が返る。
一致しない場合は `command_not_found` が返る。

`~/.config/ywhisp/config.toml` の例:

```toml
[[commands]]
phrase = "ブラウザを開く"

[commands.action]
type = "launch"
desktop_id = "firefox.desktop"

[[commands]]
phrase = "このタブを閉じる"

[commands.action]
type = "shortcut"
keys = ["ctrl", "w"]

[[commands]]
phrase = "このウィンドウを閉じる"

[commands.action]
type = "dbus"
method = "CloseFocusedWindow"
```

`type = "launch"` は `gio launch <desktop_id>` を実行する。
`type = "shortcut"` は uinput keyboard から指定した key combination を送る。
`type = "dbus"` は既定で `dev.ywhisp.Shell` の `/dev/ywhisp/Shell` を呼ぶ。
`type = "spawn"` を使うと任意のコマンドと引数を実行できる。

実機を変更せずに確認するには、固定 transcript と dry-run を使う。

```sh
nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- \
  --dev-http \
  --static-dir pwa/dist \
  --pairing-code 123456 \
  --mock-transcript ブラウザを開く \
  --dry-run-text \
  --dry-run-commands
```

PWA で接続し、「モード」を押して `command` に切り替える。
PTT を押して離すと、`command.result` が返り、daemon log に dry-run command execution が出る。

GNOME Shell 拡張は `packages.gnomeExtension` として package 化している。
拡張が有効になると、session bus に `dev.ywhisp.Shell` が公開される。
常用環境での拡張有効化と NixOS module への統合は M6 で仕上げる。

## M6 NixOS 統合と常用化

flake module から使う場合、`services.ywhisp.package` と `services.ywhisp.gnomeExtensionPackage` は自動でこの flake の package を参照する。
NixOS 設定例:

```nix
{
  inputs.ywhisp.url = "path:/home/ike/workspace/ywhisp";

  outputs = { self, nixpkgs, ywhisp, ... }: {
    nixosConfigurations.nixos = nixpkgs.lib.nixosSystem {
      system = "x86_64-linux";
      modules = [
        ywhisp.nixosModules.ywhisp
        {
          services.ywhisp = {
            enable = true;
            openFirewall = true;
            enableGnomeExtension = true;
            users = [ "ike" ];
            gnomeEnabledExtensions = [
              "shell@ywhisp.local"
              # 既存の GNOME Shell extension を使う場合はここへ追加する。
            ];
            certFile = "/home/ike/.config/ywhisp/certs/lan.pem";
            keyFile = "/home/ike/.config/ywhisp/certs/lan-key.pem";
            whisperModel = "/home/ike/models/ggml-base.bin";
            configText = ''
              [[commands]]
              phrase = "ブラウザを開く"
              [commands.action]
              type = "launch"
              desktop_id = "firefox.desktop"

              [[commands]]
              phrase = "このタブを閉じる"
              [commands.action]
              type = "shortcut"
              keys = ["ctrl", "w"]
            '';
          };
        }
      ];
    };
  };
}
```

反映:

```sh
sudo nixos-rebuild switch --flake /path/to/system#nixos
systemctl --user daemon-reload
systemctl --user restart ywhispd.service
journalctl --user -u ywhispd.service -f
```

期待結果:

- `/dev/uinput` の udev rule が入り、input group から仮想 mouse/keyboard を作れる。
- `users` に指定したユーザーは `input` group に入る。反映には再ログインが必要である。
- firewall を開く設定なら `9443/tcp` が許可される。
- `ywhispd.service` が user service として起動し、journal に pairing code と listen address が出る。
- GNOME Shell extension package が system package として入る。
- `enableGnomeExtension = true` の場合、dconf profile で `shell@ywhisp.local` が enabled extension に入る。

GNOME Shell extension の D-Bus interface を確認する。

```sh
busctl --user introspect dev.ywhisp.Shell /dev/ywhisp/Shell
```

`enableGnomeExtension = true` は GNOME Shell の `enabled-extensions` を dconf profile で管理する。
他の拡張も使う場合は、`gnomeEnabledExtensions` にそれらの UUID も含める。

PWA は接続中に Screen Wake Lock を要求する。
画面が表示状態に戻ると Wake Lock を再取得する。
WebSocket は `client.ping` / `daemon.pong` で半開きを検知し、応答が途絶えると自動で再接続する。
保存済み token が無効な場合は token を破棄して再ペアリングへ戻る。
pairing code の失敗は daemon process ごとに 10 回までである。

Android Chrome では、HTTPS の ywhisp URL を開き、ブラウザメニューから「ホーム画面に追加」を選ぶ。
ホーム画面から起動すると PWA manifest と Service Worker により単独アプリ風に開く。

## mock 入力

実機スマホなしで daemon のポインタ経路を確認するには、FIFO を作って daemon に渡す。

```sh
mkfifo /tmp/ywhispd.fifo
nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- \
  --dev-http \
  --static-dir pwa/dist \
  --mock-fifo /tmp/ywhispd.fifo
```

別 terminal から次を送る。

```sh
printf 'move 20 0\nclick left\nscroll 0 -1\n' > /tmp/ywhispd.fifo
```

`/dev/uinput` を使える権限があれば実際にポインタが動く。
権限がない場合は daemon が dry-run として log に記録する。

単発の mock event も実行できる。

```sh
nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- mock move 10 0
```

## PWA プレビューのみ

PWA build 後に次を実行する。

```sh
nix develop .#pwa -c npm --prefix pwa run dev
```

この preview server は static file の確認専用であり、WebSocket やポインタ操作は提供しない。
M1 の動作確認には `ywhispd` を起動する。

## 証明書方針

スマホの `getUserMedia` と PWA 実行のため、LAN 上の実機確認では HTTPS が必要である。
第一実装では mkcert を使う。

1. `mkcert` を用意する。
2. PC の LAN 名または IP アドレスを確認する。
3. daemon host 用の証明書を作る。

```sh
mkdir -p ~/.config/ywhisp/certs
mkcert -install
mkcert -cert-file ~/.config/ywhisp/certs/lan.pem \
  -key-file ~/.config/ywhisp/certs/lan-key.pem \
  localhost 127.0.0.1 <PCのLANホスト名またはIP>
```

4. Android 端末に mkcert root CA をインストールする。
   root CA の場所は次で確認できる。

```sh
mkcert -CAROOT
```

5. HTTPS で daemon を起動する。

```sh
nix run .#ywhispd -- \
  --cert ~/.config/ywhisp/certs/lan.pem \
  --key ~/.config/ywhisp/certs/lan-key.pem
```

Tailscale 証明書は将来の代替手段として扱う。
第一実装では mkcert を使う。

## NixOS module

flake は `nixosModules.ywhisp` を公開する。
M1 では package、port、certFile、keyFile、mockFifo、firewall option、uinput udev rule、systemd user service の骨格を含める。
M2 では `whisperModel` と `mockTranscript` option を追加している。
M3 では `wlCopyCommand`、`wlPasteCommand`、`dryRunText` option を追加している。
M5 では `configFile` と `dryRunCommands` option を追加している。
M6 では `listenAddress`、`configText`、`logLevel`、GNOME extension package install、systemd user service logging を追加している。
