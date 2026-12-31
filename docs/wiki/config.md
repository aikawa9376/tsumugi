# 設定と運用

[wiki トップ](README.md) ／ 仕様：[settings](../spec/settings.md)・[設定の全一覧](../spec/reference/settings.md)・[remote-execution](../spec/remote-execution.md)・[android](../spec/android.md)・[resource-limits](../spec/resource-limits.md)・[screen-rules](../spec/screen-rules.md)・[linux](../spec/linux.md)

## Settings ウィンドウ

Android はドロワー → **Settings → Work machine** から作業マシンの設定を変えられます。

- **Model** で名前を検索して選び、対応するモデルでは **Effort** で推論の深さを選びます。Antigravity でモデル名に深さが含まれる場合は別の指定欄は出ません。
- **Skills** で保存先ごとに本文を読み、同梱スキルを追加・更新できます。外部のものは **Get a skill** に GitHub の URL を入れ、内容と保存先を確かめてインストールします。
- **MCP servers** では公式レジストリから選ぶか、URL や起動コマンドを登録します。有効にしたサーバーは指定したエージェント（Claude、Codex、OpenCode、Pi、Antigravity）の次のセッションから使えます。ボットのコネクターは別に設定します。
- リモート MCP は保存後に認証用のクライアント情報を確認し、PC または Android のブラウザーでサインインします。自動で戻れないときは転送先の URL を貼り付けます。再認証やサインアウトも同じ画面です。
- PC の **General** では作業マシンにあるフォルダーを既定の **Obsidian Vault** に指定できます。

歯車、または `Mod+,` で開きます。Settings は、選んでいるツリーの行（または表示中のタブ）の **環境** を設定します。どの環境の設定かはタイトルに出ます。

| 項目 | 設定できること |
| --- | --- |
| Agents | プロファイル（エージェント・ログイン・起動方法・モデルなど）。既定のプロファイルもここで決める |
| Programs | シェル、ファイル編集用 Neovim の実行ファイル・引数・環境変数 |
| Window | 表示倍率（Zoom）、自動スケール |
| コンソール・外観 | コンソールの表示方法、フォント、テーマ |
| Presets | 名前付きのプリセット：プロファイル、モデル、エフォート、代わりの起動先、スキル、役割の指示 |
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
| `[delegation] ask_opener` | 監督つきワーカーや依頼元のいるタスクのリーダーが、困ったときにあなたより先に開いた側・依頼元へ相談するか（既定は `true`） | [連携](agents.md#セッションがセッションを開く) |
| `[[gate.repositories]]` | ゲートのコマンド | [連携](agents.md#セントラルゲート) |
| `[governor]` | 同時に動くセッション数やビルドの上限 | [下](#負荷の上限) |
| `[worktree_setup]` | 新しい worktree の準備スクリプトを実行するか | [Git](git.md#新しい-worktree-の準備を自動にする) |
| `[ai_actions.*]` | AI アクションのレシピ | [Git](git.md#ai-アクション) |
| `[panel]` | 詳細パネルのタブの並び。`session`、`project`、`bot`、`environment`（Status）、`github` ごとに決める | [基本](basics.md#詳細パネル) |
| `[picker]` | ピッカーのスコープ（`sources` に `bots` を入れるとボットも検索対象） | [基本](basics.md#ピッカー)、[ボット](bots.md#home-chat) |

## プロファイル

セッションは **プロファイル** から起動します。プロファイルは、どのエージェントを、どのログインで、どう起動するかを決めます。

### 新しいプロファイルを作る

1. Settings → **Agents** を開き、一覧の最後の新規プロファイルを選ぶ。
2. エージェント（Claude Code、Codex、Pi、OpenCode、Cursor、Antigravity、またはその他のコマンド）を選ぶ。
3. **Login** を選ぶ。

   | Login | 意味 |
   | --- | --- |
   | Your terminal's | 普段ターミナルで使っているログインと設定を共有する |
   | This profile's own | このプロファイル専用のフォルダーにログインする。別アカウントを使い分けるとき |

4. 専用ログインなら **Open login terminal** を開き、エージェントの案内どおりにログインする。
5. 必要ならモデル、権限、起動コマンド、環境変数を設定する。
6. 新しいセッションの既定にするなら、そのページで既定に指定する。

ログインそのものは各エージェントのプログラムが行います。Tsumugi はログインを置くフォルダーを指定するだけです。専用ログインのサインインは、ペアリングした [Android アプリ](android.md#エージェントのサインイン)から、作業マシンのプロファイルに対して案内してもらうこともできます（Claude Code と Codex）。

新しく作った（または複製した）プロファイルの ID は、ランダムな文字列になります。名前とは関係なく、名前を変えても変わりません。画面にはいつも名前で出るので、ID を意識する必要はありません。`settings.toml` に手で書いた ID や、以前のバージョンが名前から作った ID は、そのまま読まれ、書き換えられません。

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
| コンソールの描き方を変える（Linux：内蔵 / kitty / VTE） | Settings → **Console panel** → **Terminal display** |
| 自分の Neovim をテーマ色で描く | セッションに渡される `$TSUMUGI_THEME_FILE` を、同梱のカラースキームで読む |

選択やフォーカスはテーマのアクセント色、フォルダー・ブランチ・ページなどのアイコンは種類ごとの色で出ます。どちらもテーマから決まり、状態の色（青・琥珀・緑・赤）とは別です。

高解像度の画面では自動スケールが働きます。システムの倍率が優先です。ウィンドウを動かしても、あなたの Zoom の設定は上書きされません。

kitty を選んだコンソールも、Tsumugi のフォントと配色を使います。外観を変えるには Tsumugi の Settings を調整してください。仕様は [Terminal display](../spec/settings.md#terminal-display) を参照してください。

## インスタンスを分ける

作業のまとまりを完全に分けたいときは、インスタンスを分けます。ホストとセッションは別々になり、設定とキー割り当ては共有です。

```sh
tsumugi --instance playground        # playground インスタンスを開く（なければ作る）
TSUMUGI_INSTANCE=playground tsumugi  # 同じ
tsumugi --new-window                 # 同じインスタンスの別ウィンドウ（Mod+n でも可）
tsumugi --classic                    # 以前のウィンドウで開く（移行中のみ）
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

## Android アプリ

Android アプリは、ペアリングした作業マシンのセッションを見て、会話を読み、メッセージや質問・許可への答えを送るためのものです。同じ LAN、すでに使っている VPN、またはインターネット越しの Tailcat（アプリに組み込み済み）でつながります。使い方（セッション一覧、Issues、Overview、ボット、通知、アプリの更新など）は [Android アプリ](android.md)、外から Tailcat でつなぐ手順は [Android から Tailcat で接続する](tailcat.md) にまとめています。

作業マシン側で用意するのは、[ペアリング](#別のマシンで作業する)（Accept connections、または `tsumugi remote enable`）と、インターネット越しに使う日の `tsumugi remote tailcat` です。アプリの更新は、作業マシンで `tsumugi remote publish-apk <apk> <build-tools-dir>` として公開します。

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

## 監督下の作業の消費量上限

作業マシンの `settings.toml` の `[delegation]` に、監督下のワーカーとプロジェクトのタスクリーダーに使う既定の上限を設定します。たとえば 5 ターン、入出力あわせて 50,000 トークン、推定 2.50 米ドルにするには、次のように書きます。

```toml
[delegation]
worker_max_turns = 5
worker_max_tokens = 50000
worker_max_cost_usd = 2.50
```

既定ではすべて無効です。`0` でもその項目を無効にできます。トークン数と費用の判定にはエージェントが報告するトークン数を使い、費用の判定にはモデルの単価も必要です。ワーカーを開くときの上書きと、停止後に続ける方法は [監督下の作業に上限を付ける](sessions.md#監督下の作業に上限を付ける) を参照してください。

設定項目は [delegation のリファレンス](../spec/reference/settings.md#delegation)、動作は [Usage limits](../spec/opening-sessions.md#usage-limits) を参照してください。

## 画面ルール

エージェントが状態を報告しないとき、Tsumugi はその画面を読んで「作業中か」「あなた待ちか」「ダイアログがキーを持っているか」を判断します。この読み方は、同梱のルールを自分のルールに差し替えられます。

1. `~/.config/tsumugi/screen-rules/<agent>.toml` を作る（`<agent>` は `claude`、`codex`、`pi`、`opencode`、`cursor`、`antigravity`、`generic`）。
2. `[lines]` に探す行を正規表現で、`[regions]` に見る範囲を、`[[rules]]` に上から試すルールを書く。
3. 保存するとすぐ読み直されます。再起動は不要です。

ファイルは、セッションが動くマシンに置きます。書き方の詳細は [screen-rules](../spec/screen-rules.md) にあります。

## Linux 固有の動作

- シェルはアカウントのログインシェルで、普段の起動ファイル・履歴・プラグインを使います。インスタンスを分けても、シェルの設定ディレクトリは変わりません。
- コピーはデスクトップのクリップボードを使い、ファイルや URL はデスクトップの既定アプリで開きます。
- Tsumugi は、今キーがエディター（`editor`）と端末（`terminal`）のどちらに届くかを `$XDG_RUNTIME_DIR/input-context/<pid>.sock` で公開しています。IME の自動切り替えなどの連携ツールが、アプリ名を知らずに使えます。
