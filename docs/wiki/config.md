# 設定と運用

[wiki トップ](README.md) ／ 仕様：[settings](../spec/settings.md)・[設定の全一覧](../spec/reference/settings.md)・[environments](../spec/environments.md)・[remote-execution](../spec/remote-execution.md)・[android](../spec/android.md)・[resource-limits](../spec/resource-limits.md)・[screen-rules](../spec/screen-rules.md)・[linux](../spec/linux.md)

## Settings ウィンドウ

歯車、または `Mod+,` で開きます。Settings は、選んでいるツリーの行（または表示中のタブ）の **環境** を設定します。どの環境の設定かはタイトルに出ます。

| 項目 | 設定できること |
| --- | --- |
| Agents | プロファイル（エージェント・ログイン・起動方法・モデルなど）。既定のプロファイルもここで決める |
| Programs | シェル、ファイル編集用 Neovim の実行ファイル・引数・環境変数 |
| Window | 表示倍率（Zoom）、自動スケール |
| コンソール・外観 | コンソールの表示方法、フォント、テーマ |
| Leader | リーダーモードのワーカー数、ティア、裁量 |
| キー設定 | 全アクションのキー割り当て |
| 環境の接続 | 環境の名前と接続先、接続テスト |
| Accept connections | 他のマシンやスマホからの接続を受け付ける（作業マシン側） |

ページの名前はバージョンによって変わることがあります。見つからないときは Settings の左の一覧を上から見てください。

削除した環境も Settings から戻せます。

## 設定ファイル

| ファイル | 中身 |
| --- | --- |
| `~/.config/tsumugi/settings.toml` | 設定のほぼすべて |
| `~/.config/tsumugi/keys.toml` | キー割り当て |
| `~/.config/tsumugi/screen-rules/<agent>.toml` | 画面ルール（任意） |
| `~/.config/tsumugi/themes/` | 自分のテーマ（任意） |

`$XDG_CONFIG_HOME` があれば、`~/.config` の代わりにその下を使います。

`settings.toml` は Settings で何か変えるたびに Tsumugi が書き直すので、ファイル内のコメントは消えます。書き間違いがあるとメインウィンドウと Settings で知らせ、直すまで上書きしません。全項目は [設定の全一覧](../spec/reference/settings.md) にあります。

### よく触る項目

| 項目 | 効果 | 詳しく |
| --- | --- | --- |
| `appearance`、`light_theme`、`dark_theme` | ライト・ダーク・システム追従と、それぞれのテーマ | — |
| `hibernate_after` | 放置したセッションを眠らせるまでの分（0 で眠らせない） | [セッション](sessions.md#放置したセッションを眠らせるハイバネーション) |
| `keep_awake` | macOS のスリープ防止 | [セッション](sessions.md#mac-のスリープを防ぐ) |
| `language` | リーダーがあなたに話す言語（例：`ja`） | [連携](agents.md#リーダーモード) |
| `[delegation] enabled` | セッションがセッションを開けるか | [連携](agents.md#セッションがセッションを開く) |
| `[[gate.repositories]]` | ゲートのコマンド | [連携](agents.md#セントラルゲート) |
| `[governor]` | 同時に動くセッション数やビルドの上限 | [下](#負荷の上限) |
| `[worktree_setup]` | 新しい worktree の準備スクリプトを実行するか | [Git](git.md#新しい-worktree-の準備を自動にする) |
| `[ai_actions.*]` | AI アクションのレシピ | [Git](git.md#ai-アクション) |
| `[panel]` | 詳細パネルのタブの並び | — |
| `[picker]` | ピッカーのスコープ | [基本](basics.md#ピッカー) |

## プロファイル

セッションは **プロファイル** から起動します。プロファイルは、どのエージェントを、どのログインで、どう起動するかを決めます。

### 新しいプロファイルを作る

1. Settings → **Agents** を開き、一覧の最後の新規プロファイルを選ぶ。
2. エージェント（Claude Code、Codex、Pi、OpenCode、Cursor、またはその他のコマンド）を選ぶ。
3. **Login** を選ぶ。

   | Login | 意味 |
   | --- | --- |
   | Your terminal's | 普段ターミナルで使っているログインと設定を共有する |
   | This profile's own | このプロファイル専用のフォルダーにログインする。別アカウントを使い分けるとき |

4. 専用ログインなら **Open login terminal** を開き、エージェントの案内どおりにログインする。
5. 必要ならモデル、権限、起動コマンド、環境変数を設定する。
6. 新しいセッションの既定にするなら、そのページで既定に指定する。

ログインそのものは各エージェントのプログラムが行います。Tsumugi はログインを置くフォルダーを指定するだけです。

### ファイルで書く場合

```toml
profile = "work"          # 既定のプロファイル

[[profiles]]
id = "work"
name = "仕事用 Claude"
agent = "claude"
home = "/home/you/.local/share/tsumugi/logins/work"   # 専用ログイン。省略するとターミナルと共有

[profiles.claude]
model = "opus"
permission_mode = "acceptEdits"

[profiles.launch]
via_shell = true          # ログインシェル経由で起動し、.zshrc などの設定を引き継ぐ
```

エージェントごとのオプション（Codex の `sandbox_mode`、Pi の `thinking` など）は [設定の全一覧](../spec/reference/settings.md#profiles) にあります。

### そのほかのエージェント

`agent = "generic"` にして、`[profiles.launch] command` にプログラムと引数を書きます。最初のプロンプトの渡し方は `[profiles.generic] prompt` で選びます（`argv`、`separated`、`flag`、`typed`）。Gemini CLI、GitHub Copilot、Aider、Goose、Amp などよく知られたものは、プロファイル ID を指定するだけで使えます。

### ローカルモデルを使う

| エージェント | やり方 |
| --- | --- |
| Pi | Pi 自身の設定に Ollama などのプロバイダーを書き、プロファイルのモデルを `ollama/qwen3:8b` のように指定する |
| OpenCode | このマシンの Ollama は自動で見つかる。それ以外は OpenCode の設定にプロバイダーとして書き、`provider/model` で指定する |

Tsumugi がモデルサーバーを起動したり、モデルをダウンロードしたりはしません。

## 表示を調整する

| やりたいこと | 操作 |
| --- | --- |
| 拡大 / 縮小 / 元に戻す | `Mod+=` / `Mod+-` / `Mod+0` |
| ライト・ダークを切り替える | Settings の外観の設定、または `settings.toml` の `appearance` |
| コンソールの描き方を変える（Linux：内蔵 / kitty / VTE） | Settings のコンソール設定 |
| 自分の Neovim をテーマ色で描く | セッションに渡される `$TSUMUGI_THEME_FILE` を、同梱のカラースキームで読む |

高解像度の画面では自動スケールが働きます。システムの倍率が優先です。ウィンドウを動かしても、あなたの Zoom の設定は上書きされません。

## インスタンスを分ける

作業のまとまりを完全に分けたいときは、インスタンスを分けます。ホストとセッションは別々になり、設定とキー割り当ては共有です。

```sh
tsumugi --instance playground        # playground インスタンスを開く（なければ作る）
TSUMUGI_INSTANCE=playground tsumugi  # 同じ
tsumugi --new-window                 # 同じインスタンスの別ウィンドウ（Mod+n でも可）
```

インスタンスのウィンドウがすでに開いていれば、`tsumugi` を起動しても新しいウィンドウは開かず、そのウィンドウが前に出ます。ウィンドウを閉じても、ホストとセッションは動き続けます。

## 別のマシンで作業する

デスクトップから、別のマシン（作業マシン）のセッションを動かせます。作業マシンで始めたセッションも、クライアントから始めたセッションも同じもので、どちらからでも見て操作できます。

### 作業マシンを用意する

作業マシン側で、どちらかを行います。

- Settings の **Accept connections** をオンにする（ゲートウェイを動かし、ペアリングを受け付ける）。
- またはコマンドで：

  ```sh
  tsumugi remote enable    # ゲートウェイをユーザーのサービスとして登録する
  tsumugi remote gateway   # 手で動かすならこちら（既定のポートは 47130）
  ```

### ペアリングする

1. クライアント（手元のマシン）で、ツリーの下から **環境を追加** する。
2. 「ローカルネットワークで見つかったマシン」か「アドレスを入力」を選ぶ。
3. クライアントにコードが表示される。
4. 作業マシンの Settings（Accept connections）か `tsumugi remote pair` で、そのコードを入力する。
5. ペアリングが終わると、作業マシンの環境がツリーに見出しとして加わります。

コマンドなら、クライアントで `tsumugi connect pair <address>` を実行します。コードはネットワークに流れません。マシンはアドレスではなく鍵で識別されるので、アドレスが変わっても同じマシンとしてつながります。

### ssh しか開いていないとき

```sh
tsumugi connect ssh <host>   # ~/.ssh/config の名前、ホスト名、user@host
```

手元の `ssh` でトンネルを作り、その上でペアリングします。パスフレーズやホスト鍵の確認は、いつもの ssh と同じく端末で聞かれます。

### 管理する

| やりたいこと | コマンド（作業マシンで） |
| --- | --- |
| ペアリング済みのクライアントを見る | `tsumugi remote devices` |
| クライアントの接続を取り消す | `tsumugi remote revoke <指紋の先頭>` |
| ネットワーク上の作業マシンを探す（クライアントで） | `tsumugi connect discover` |
| ゲートウェイを止めて登録を外す | `tsumugi remote disable` |

つながらない環境は、最後に受け取った内容のまま残り、見出しに接続状態と情報の古さが出ます。環境の登録を外しても、セッションやファイルは消えません。

## Android app

The Android app shows sessions waiting on you and sends short replies. It can
connect over the local network, an existing VPN, or the internet through
Tailcat. The app includes Tailcat; it needs no separate VPN, account, or app.

For a first connection over the internet:

1. Install Tailcat v0.8.0 on the work machine and put it on `PATH`.
2. Run `tsumugi remote tailcat --pair` on the work machine and leave it running.
3. In the app, select **Enter address or Tailcat** and paste the displayed
   Tailcat address. The address contains a secret; keep it private.
4. Enter the code shown by the app in the work machine's terminal.

For later connections, run `tsumugi remote tailcat` on the work machine. A
machine already paired over the LAN can instead have its Tailcat address added
in the app's machine settings without pairing again. The app prefers a direct
LAN connection when available and falls back to Tailcat on reconnect. On
Android versions that require local network permission, allow it before
connecting, including when using Tailcat.

For a LAN connection, the app can discover the work machine or take its name
or IP address; the default gateway port is 47130. Pairing uses the same code
approval. The app lists the sessions waiting on you with their recent words.
A reply is accepted only while the session is still in the same wait. The app
connects while in front and does not run in the background.

## 負荷の上限

セッションがセッションを開き、それぞれがビルドすると、マシンが重くなります。`settings.toml` の `[governor]` で上限を決められます。何も書かなければ制限はありません。

```toml
[governor]
max_sessions = 6          # 同時に動くエージェントセッションの上限
wait_seconds = 120        # セッションが開くセッションが空きを待つ秒数
build_jobs = 4            # セッションが開くセッションの CARGO_BUILD_JOBS
build_cache = "shared"    # own / shared / sccache
worktree_warn_gib = 50    # worktree の合計サイズがこれを超えたら片付けの一覧で警告
cleanup_branches = false  # 片付けでブランチも消すか（ベースに入っているものだけ）
```

あなたが開くセッションは `max_sessions` で止められません（数には入ります）。`build_cache = "shared"` では、リポジトリの worktree が一つの `target/` を共有し、ビルドは 1 つずつ動きます。

## 画面ルール

エージェントが状態を報告しないとき、Tsumugi はその画面を読んで「作業中か」「あなた待ちか」「ダイアログがキーを持っているか」を判断します。この読み方は、同梱のルールを自分のルールに差し替えられます。

1. `~/.config/tsumugi/screen-rules/<agent>.toml` を作る（`<agent>` は `claude`、`codex`、`pi`、`opencode`、`cursor`、`generic`）。
2. `[lines]` に探す行を正規表現で、`[regions]` に見る範囲を、`[[rules]]` に上から試すルールを書く。
3. 保存するとすぐ読み直されます。再起動は不要です。

ファイルは、セッションが動くマシンに置きます。書き方の詳細は [screen-rules](../spec/screen-rules.md) にあります。

## Linux 固有の動作

- シェルはアカウントのログインシェルで、普段の起動ファイル・履歴・プラグインを使います。インスタンスを分けても、シェルの設定ディレクトリは変わりません。
- コピーはデスクトップのクリップボードを使い、ファイルや URL はデスクトップの既定アプリで開きます。
- Tsumugi は、今キーがエディター（`editor`）と端末（`terminal`）のどちらに届くかを `$XDG_RUNTIME_DIR/input-context/<pid>.sock` で公開しています。IME の自動切り替えなどの連携ツールが、アプリ名を知らずに使えます。
