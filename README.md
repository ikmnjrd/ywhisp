# ywhisp

ywhisp は、Android スマホを GNOME Wayland デスクトップ用の入力端末として使うためのアプリである。
スマホ側は PWA として動き、PC 側の `ywhispd` がタッチ入力、音声入力、音声コマンドを受け取る。

できることは次の三つである。

- スマホ画面をタッチパッドとして使う。
- スマホのマイクで話した内容を、PC でフォーカス中の入力欄へ挿入する。
- 音声フレーズから、アプリ起動、ショートカット、GNOME Shell 操作を実行する。

## 対象環境

通常利用の対象は NixOS と GNOME Wayland である。
このリポジトリは Nix flake と NixOS module を提供している。

スマホ側は Android Chrome を想定している。
マイクを使うため、スマホから接続する URL は HTTPS にする必要がある。

PC 側では `/dev/uinput` を使う。
NixOS module は udev rule と `input` group の設定を追加する。

## まず動かしてみる

実機スマホを使う前に、PC のブラウザで接続と画面の流れを確認できる。
この手順では音声認識を使わず、固定の認識結果を返す。

1. PWA をビルドする。

   ```sh
   nix develop .#pwa -c npm --prefix pwa run build
   ```

   成功すると `pwa/dist` が作られる。

2. 開発用 HTTP で daemon を起動する。

   ```sh
   nix develop .#daemon -c cargo run --manifest-path daemon/Cargo.toml -- \
     --dev-http \
     --listen-address 127.0.0.1 \
     --listen-port 9443 \
     --static-dir pwa/dist \
     --pairing-code 123456 \
     --mock-transcript テスト認識 \
     --dry-run-text \
     --dry-run-commands
   ```

   `--dry-run-text` と `--dry-run-commands` を付けているため、PC の入力欄やアプリは変更されない。

3. PC のブラウザで `http://127.0.0.1:9443` を開く。

   ペアリングコードに `123456` を入力すると接続できる。

4. PTT を押して離す。

   `テスト認識` がセグメントとして表示される。
   ドラフトモードで「確定」を押すと、daemon のログに挿入予定のテキストが出る。

## スマホから使う準備

スマホから使う場合は HTTPS 証明書を用意する。
ここでは `mkcert` を使う。

1. PC の LAN ホスト名または LAN IP アドレスを確認する。

2. 証明書を作る。

   ```sh
   mkdir -p ~/.config/ywhisp/certs
   nix develop .#daemon -c mkcert -install
   nix develop .#daemon -c mkcert \
     -cert-file ~/.config/ywhisp/certs/lan.pem \
     -key-file ~/.config/ywhisp/certs/lan-key.pem \
     localhost 127.0.0.1 <PCのLANホスト名またはIP>
   ```

3. Android 端末に mkcert の root CA をインストールする。

   Android Chrome が ywhisp の HTTPS を信頼できるように、mkcert の `rootCA.pem` を Android 側の CA 証明書として入れる。
   まず PC 側で Android に渡すための `.crt` ファイルを作る。

   ```sh
   mkdir -p ~/.config/ywhisp/certs
   nix develop .#daemon -c sh -c 'cp "$(mkcert -CAROOT)/rootCA.pem" ~/.config/ywhisp/certs/ywhisp-rootCA.crt'
   ```

   Android へ渡す方法は、次のどちらかを使う。

   - USB、Quick Share、メールなどで `~/.config/ywhisp/certs/ywhisp-rootCA.crt` を Android へ送る。
   - 一時的に PC から配信し、Android Chrome で `http://<PCのLANホスト名またはIP>:18080/ywhisp-rootCA.crt` を開く。

   一時配信する場合は、PC 側で次を実行する。

   ```sh
   python3 -m http.server --directory ~/.config/ywhisp/certs 18080
   ```

   Android 側では、設定アプリで「CA 証明書」を検索し、`ywhisp-rootCA.crt` をインストールする。
   画面名は Android のバージョンや端末メーカーで変わる。
   典型的には「セキュリティとプライバシー」から「暗号化と認証情報」または「その他のセキュリティ設定」に進み、「証明書をインストール」から「CA 証明書」を選ぶ。

   インストール後、Android Chrome で次の URL を開く。

   ```text
   https://<PCのLANホスト名またはIP>:9443
   ```

   証明書警告が出なければ、Android 側の準備は完了している。
   mkcert の root CA は、この PC で作ったローカル証明書を信頼するための証明書である。
   自分の端末にだけ入れ、不要になったら Android の「信頼できる認証情報」または「ユーザー認証情報」から削除する。

4. 音声認識用の whisper.cpp model file を用意する。

   ywhisp は whisper.cpp の `ggml` 形式のモデルを使う。
   最初は多言語の `base` モデルを使う。
   日本語を認識させる場合は、`.en` が付いた英語専用モデルを選ばない。

   ```sh
   mkdir -p ~/.local/share/ywhisp/models
   curl -L \
     -o ~/.local/share/ywhisp/models/ggml-base.bin \
     https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin
   ```

   ダウンロードできたことを確認する。

   ```sh
   test -s ~/.local/share/ywhisp/models/ggml-base.bin
   sha1sum ~/.local/share/ywhisp/models/ggml-base.bin
   ```

   `ggml-base.bin` の SHA-1 は `465707469ff3a37a2b9b8d8f89f2f99de7299dac` である。
   値が違う場合は、ファイルを削除してダウンロードし直す。

   以降の NixOS 設定では、`whisperModel` にこのパスを指定する。

   ```nix
   services.ywhisp.whisperModel = "/home/<login-user>/.local/share/ywhisp/models/ggml-base.bin";
   ```

   ほかのモデルを選ぶ場合は、whisper.cpp のモデル一覧を確認し、`whisperModel` をそのファイルのパスに変える。
   変換済みモデルは <https://huggingface.co/ggerganov/whisper.cpp> にある。

## NixOS で常用する

NixOS では flake module をシステム設定に追加する。
`inputs.ywhisp.url` は、このリポジトリの場所に合わせて変更する。

```nix
{
  inputs.ywhisp.url = "path:/path/to/ywhisp";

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
            users = [ "<login-user>" ];

            certFile = "/home/<login-user>/.config/ywhisp/certs/lan.pem";
            keyFile = "/home/<login-user>/.config/ywhisp/certs/lan-key.pem";
            whisperModel = "/home/<login-user>/.local/share/ywhisp/models/ggml-base.bin";
            whisperLanguage = "ja";
          };
        }
      ];
    };
  };
}
```

反映する。

```sh
sudo nixos-rebuild switch --flake /path/to/system#nixos
```

`users` に指定したユーザーは `input` group に追加される。
グループの反映には再ログインが必要である。

ユーザーサービスを起動し、ログを確認する。

```sh
systemctl --user daemon-reload
systemctl --user restart ywhispd.service
journalctl --user -u ywhispd.service -f
```

ログに listen address と `pairing code ready` が出れば、PC 側は起動している。

GNOME Shell 拡張の D-Bus interface を確認する場合は次を実行する。

```sh
busctl --user introspect dev.ywhisp.Shell /dev/ywhisp/Shell
```

## ペアリングコードを確認する

自動生成された pairing code は、daemon 起動時のログにだけ出る。
NixOS module の user service として起動している場合は、`journalctl` で確認する。

```sh
journalctl --user -u ywhispd.service -b --no-pager | grep 'pairing code ready'
```

起動直後に追いかける場合は次を使う。

```sh
journalctl --user -u ywhispd.service -f
```

ログには次のような行が出る。

```text
pairing code ready pairing_code=123456
```

`nix develop ... cargo run` で手動起動している場合は、起動した端末のログに同じ行が出る。
daemon を再起動すると、新しい pairing code が生成される。
固定したい場合は、開発用の起動例と同じように `--pairing-code 123456` を指定する。

pairing 済みクライアントの再接続に使う resume token は `~/.local/state/ywhisp/resume-token` に保存される。
このため daemon を再起動しても、pairing 済みのスマホは pairing code の再入力なしで接続できる。
接続を無効化したい場合は、このファイルを削除して daemon を再起動する。
保存先は `--state-dir` または環境変数 `YWHISPD_STATE_DIR` で変更できる。

## スマホを接続する

Android Chrome で次の URL を開く。

```text
https://<PCのLANホスト名またはIP>:9443
```

daemon のログに出た pairing code を入力する。
接続後、Android Chrome のメニューから「ホーム画面に追加」を選ぶと、PWA として起動できる。

接続中の PWA は Screen Wake Lock を要求する。
WebSocket が切れた場合は自動で再接続する。
保存済み token が無効な場合は、再ペアリング画面に戻る。

## テキスト入力の使い方

PWA には `draft`、`immediate`、`command` の三つのモードがある。

`draft` は、PTT を離すたびに認識結果を下書きとして追加する。
不要なセグメントはタップで削除できる。
「確定」を押すと、残ったセグメントをまとめて PC のフォーカス中の入力欄へ挿入する。

`immediate` は、PTT を離すたびに認識結果をすぐ入力欄へ挿入する。
直近のセグメントだけをタップで削除できる。
左クリック、右クリック、スクロール、モード切替を行うと、削除できる直近セグメントの記録は消える。

テキスト挿入は `wl-copy` と `wl-paste` でクリップボードを一時的に使い、uinput keyboard で貼り付けショートカットを送る。
挿入後は直前のクリップボード内容を復元する。

## 音声コマンドを使う

`command` モードでは、認識したフレーズをコマンド辞書に照合する。
辞書は `services.ywhisp.configText` か `services.ywhisp.configFile` で設定する。
どちらも指定しない場合は、既定のコマンドが使われる。

設定例:

```nix
services.ywhisp.configText = ''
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
'';
```

使える action は次の四つである。

- `launch`：`gio launch <desktop_id>` でアプリを起動する。
- `shortcut`：uinput keyboard からキー入力を送る。
- `dbus`：既定では GNOME Shell 拡張の `dev.ywhisp.Shell` を呼ぶ。
- `spawn`：指定したコマンドと引数を実行する。

`spawn` は任意のコマンドを実行する。
信頼できる設定ファイルだけで使う。

## うまく動かないとき

ペアリング画面に戻る場合は、daemon のログに出ている最新の pairing code を使う。
pairing code の失敗は daemon process ごとに 10 回までである。

スマホでマイクが使えない場合は、HTTPS で開いているか、Android 側に mkcert root CA が入っているかを確認する。

認識結果が空になったり、無音なのに `you` だけが出たりする場合は、最新の daemon と PWA を再ビルドしているか確認する。
daemon は短すぎる音声と無音に近い音声を認識対象から外し、既定で `whisperLanguage = "ja";` を使う。
英語など別の言語を使う場合は、`whisperLanguage` を対象言語コードか `auto` に変更する。

PWA のソースを変更してもスマホ側の画面が新しくならない場合は、PWA を再ビルドし、daemon が参照している `staticDir` または `--static-dir` に新しい `pwa/dist` が使われているか確認する。

```sh
nix develop .#pwa -c npm --prefix pwa run build
```

NixOS module で起動している場合、PWA は `ywhispd` package に同梱され、service は Nix store 内の PWA を参照する。
そのため、PWA の変更を反映するには `nixos-rebuild switch` で新しい package を入れ直す。

service worker はビルドごとに cache version を変え、更新検知後に自動で再読み込みする。
古い service worker からこの仕組みに切り替える最初の一回だけは、Android Chrome で ywhisp を開き直すか、Chrome のアプリ情報から ywhisp のストレージを削除してから開き直す。

テキスト挿入やショートカットが効かない場合は、ユーザーが `input` group に入っているかを確認する。
NixOS module で `users = [ "<login-user>" ];` を設定したあと、再ログインする必要がある。

GNOME Shell 操作が効かない場合は、拡張が有効になっているかを確認する。

```sh
busctl --user introspect dev.ywhisp.Shell /dev/ywhisp/Shell
```

デスクトップを変更せずに確認したい場合は、`dryRunText = true;` と `dryRunCommands = true;` を一時的に設定する。

## 開発者向け

内部構造、プロトコル、マイルストーンごとの設計判断は次の文書を参照する。

- [docs/architecture.md](docs/architecture.md)
- [docs/protocol.md](docs/protocol.md)
- [docs/adr/](docs/adr/)
- [gnome-extension/README.md](gnome-extension/README.md)

開発時の検証コマンドは次の通りである。

```sh
nix develop .#daemon -c sh -c 'cd daemon && cargo fmt --all --check'
nix develop .#daemon -c cargo clippy --manifest-path daemon/Cargo.toml --all-targets -- -D warnings
nix develop .#daemon -c cargo test --manifest-path daemon/Cargo.toml
nix develop .#pwa -c npm --prefix pwa run lint
nix develop .#pwa -c npm --prefix pwa run build
nix build .#ywhispd
nix flake check
```

user service の `ExecStart` を手元の `result/` シンボリックリンクに向けている場合、コードや PWA の変更は `nix build` するまで配信されない。
変更を反映するには、次を実行する。

```sh
nix build .#ywhispd
systemctl --user restart ywhispd.service
```

配信中の PWA が最新かは、`https://<ホスト>:9443/service-worker.js` の `CACHE_NAME` が `result/share/ywhisp/pwa/service-worker.js` と一致するかで確認できる。
