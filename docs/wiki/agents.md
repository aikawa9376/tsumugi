# エージェントの連携

[wiki トップ](README.md) ／ 仕様：[opening-sessions](../spec/opening-sessions.md)・[local-issues](../spec/local-issues.md)・[gate](../spec/gate.md)・[schedules](../spec/schedules.md)・[resources](../spec/resources.md)・[skills](../spec/skills.md)・[bots](../spec/bots.md)

Tsumugi が起動したセッションは、MCP サーバー `tsumugi` を通して Tsumugi の機能を道具として使えます。別のセッションを開く、ほかのセッションと話す、進み具合を記録する、issue を扱う、チェックを頼む、などです。このページの多くは **エージェントに日本語で頼めば使ってくれる** 機能です。あなたが直接操作する方法もあわせて書いています。

Claude Code、Codex、Pi、OpenCode に加えて、Cursor CLI や Antigravity も同じ道具を使えます（Cursor は `~/.cursor/mcp.json` に、Antigravity は `~/.gemini/config/plugins/tsumugi/` に、Tsumugi が作業マシンで `tsumugi` のサーバーと hook のプラグインを書きます。ほかのサーバーやあなたの設定はそのまま残し、以前の Tsumugi が `~/.gemini/config/mcp_config.json` に書いた `tsumugi` の項目だけを消します。JSON でないファイルは触りません）。Antigravity にはメッセージが hook を通して届くので、待つときはターンを終えるだけで足ります。`wait` を繰り返さなくて構いません。

## エージェントが使える道具の一覧

| 道具 | できること | 詳しく |
| --- | --- | --- |
| `start_session`、`send`、`wait`、`ask_opener`、`report_done`、`sessions`、`close_session` | セッションを開く・話す・待つ・開いた側に相談する・報告する・一覧する・閉じる | [下](#セッションがセッションを開く) |
| `timeline_tasks`、`timeline` | 計画と進み具合の記録 | [タイムライン](#タイムライン) |
| `create_local_issue`、`local_issues`、`local_issue`、`order_local_issue`、`close_local_issue`、`done_local_issue`、`reopen_local_issue`、`cancel_local_issue`、`hide_local_issue`、`unhide_local_issue` | ローカル issue の保存・閲覧・並べ替え・閉じる（やめた）・done にする（やりきった）・開き直す・取り消す・一覧から外す/戻す | [ローカル issue](#ローカル-issue) |
| `start_local_issue`、`start_task`、`add_task_repository` | あなたが頼んだときのタスクの開始、タスクのリーダーがリポジトリを足す | [プロジェクトとタスク](projects.md) |
| `bots`、`bot_chat`、`bot_tidy`、`reset_home_chat_after_turn` | プロジェクトのボットの一覧・Home Chat・メモリの整理・Home Chat の区切り | [ボット](bots.md#エージェントからボットを使う) |
| `await_reply` | 「言葉で質問したので、このターンはあなたの返事を待つ」と伝える | [下](#返事を待つawait_reply) |
| `request_gate`、`cleanup_worktrees`、`merge_worktree` | ゲート、worktree の片付け、worktree のマージ（マージ後、安全なら worktree とブランチも消す） | [ゲート](#セントラルゲート)、[Git](git.md) |
| `review`、`annotate` | 変更への行コメントを読む、メモを残す | [レビュー](review.md#差分に一緒に出るもの) |
| `rename_session`、`ports`、`models`、`resources`、`add_resource`、`remove_resource` | 名前を付ける、ポートの一覧、プロファイルとモデルの一覧、リソース | — |
| `browser_*` | そのセッションの worktree のブラウザーページを操作する | [ターミナルとブラウザー](terminals.md) |

## セッションがセッションを開く

セッションは、あなたが自分で舵を取りたい作業（途中で判断やレビューが要るもの、独立した変更になるもの、別リポジトリの作業）を、隣の新しいセッションに分けられます。開かれたセッションも普通のセッションなので、あなたがいつでも読み、操作できます。

### 使い方

| やりたいこと | 操作 |
| --- | --- |
| 作業を分けてもらう | エージェントに「この部分は別のセッションでやって」「並行で進めて」と頼む |
| 結果を報告させる | 「監督して」「終わったら報告を受けて」と頼む（監督つきで開かれる） |
| コマンドラインから開く | `tsumugi session start --dir <path> [--worktree] -- "依頼"` |
| 開いた / 開かれた関係を見る | サイドバーの Agents、エージェントボード（`Ctrl+q a`） |
| ボットとして始めてもらう | 「レビュアーのボットとして」と頼む（`start_session` の `bot`。[ボット](bots.md#エージェントからボットを使う)） |
| この機能を止める | `settings.toml` の `[delegation] enabled = false` |
| 困ったときの開いた側への相談を止める | Settings の **General** ページ、または `settings.toml` の `[delegation] ask_opener = false` |

監督つきで開かれたセッション（ワーカー）は、終わるか続けられなくなったときに結果・要約・変更ファイルを `report_done` で報告します。報告せずに止まった場合も、開いた側に伝わります。ワーカーがあなたを待って止まったときの通知には、開いている質問と選択肢、または構造化された質問がないとき（権限確認のダイアログなど）は画面の末尾の行が添えられます（権限ダイアログはこれまでどおりあなたがコンソールで答えます）。コマンドセッションや接続失敗・プロトコル不一致などでワーカーが Tsumugi の MCP を使えないまま止まったときは、通知に `mcp: unavailable` と理由が添えられるので、`report_done` や `ask_opener` が届かない原因が分かります。ターンが終わってもシェルやサブエージェントが何分も動き続けているワーカーは、それも開いた側に伝えられるので、終わらない作業のせいで報告が届かないことはありません。監督する側も、メッセージ以上の権限は持ちません。

`[delegation] ask_opener` がオン（既定）のとき、監督つきのワーカーや依頼元のいるタスクのリーダーは、タスクの範囲内の技術判断、環境・ツール・データベース・worktree・プロファイルのトラブル、手順の選択で困ったときに、いきなりあなたを止めるのではなく `ask_opener` で開いた側（またはタスクの依頼元）に質問と選択肢を送って相談します。直接あなたに聞くのは、プロダクトとしての判断（仕様や設計の大きな変更）、外部への操作や取り消せない操作、`main` へのマージの同意、開いた側から「ユーザーに聞いて」と言われたことだけです。相談（`worker_question`）を受けた側は `send` で答えるか、誰からのどんな質問かを添えてあなたに聞き、あなたの答えを `send` で返します。相談の返事を待っている間はアイドル扱いになり、ターンをそのまま終えても「報告なしでターンが終わった」という通知は出ません。オフにすると `ask_opener` は断られ、以前と同じく直接あなたに聞く動きに戻ります。

タスクを頼んだセッションも、同じようにタスクのリーダーから報告を受けます。ただしリーダーのターンごとではなく、`report_done` と、タスクの終わり（Tsumugi が知らせます）だけです。[依頼元への報告](projects.md#依頼元への報告)

`close_session` は、自分のセッションを閉じるほか、**自分が開いた** セッションだけを閉じられます（動いている・ダイアログを待っている・コミットされていない変更があるものは、`force` がない限り断られ、何が失われるかが示されます）。あなたが開いたセッションや、別のセッションが開いたものは閉じられません。

タスクのフォルダーの中のセッションが worktree を頼むと、その worktree はタスクのフォルダーの中に作られます（[タスクのリーダーと worktree](projects.md#リーダーと-worktree)）。

セッション同士のメッセージは「知っておくべきこと」を伝えるか「知っていること」を尋ねるもので、仕事を押し付けるものではありません。同じリポジトリのチェックアウト・ブランチ・ポートなど共有物に触る前には、ほかのセッションへ一言知らせるよう教えられています。

## プリセット

Settings の **Presets** で、起動のしかたに名前を付けておけます。プロファイル・モデル・エフォートに、使うスキルと役割の指示を添えられます。新しいセッションの下書きの **Agent setup** で選ぶか、`tsumugi session start --preset <名前>` で使います。エージェントが別のセッションを開くときも、`models` に並ぶ名前から選べます。以前のワーカーのティア（`light` / `standard` / `heavy`）は、同じ名前のプリセットとして引き継がれます。

## タイムライン

複数の手順がある作業では、エージェントに計画と進み具合を `timeline_tasks` で記録するよう頼めます。Claude Code、Codex、OpenCode、Antigravity が自分の計画ツールで記録した計画も表示されます。エージェントが `timeline_tasks` で計画を明示したら、その計画が表示されます。セッションを再起動・再開しても記録を引き継ぎます。

ワーカーの `report_done` が受け付けられると、成功なら残りの手順が完了になり、失敗なら進行中の手順がブロックになります。報告の要約は、更新した計画のメモに残ります。

画面での操作は [タイムラインで進み具合を見る](sessions.md#タイムラインで進み具合を見る)、挙動は [タイムラインの仕様](../spec/details.md#the-timeline) を参照してください。

## 返事を待つ（await_reply）

ターンが終わったセッションのうち、**あなたの返事を待っているもの** と、**報告しただけのもの** は、ワークホストが分けて判断します。

- エージェントがそのターンで `await_reply` を呼んだ（「言葉で質問した」と伝えた）、または呼ばなくても **最後の段落が疑問符で終わっている** ターンは、返事待ちです（ただし、そのターンで `ask_opener` を呼んで開いた側の返事を待っているときは、あとに `await_reply` を呼ばない限り、疑問符で終わっていてもあなた待ちにはなりません）。
- 報告で終わったターンはアイドル扱いです。
- 許可・選択のダイアログの質問は、エージェントが何と言っていても、いつでもあなた待ちです。
- 会話を読めないエージェントは、返事待ちとは判断されません。

答えを待つ質問を言葉で書くときは、疑問符で終えるか `await_reply` を呼ぶよう教えられています。→ [セッションの状態](sessions.md#セッションの状態を見る)、[Android](android.md#セッション)

## ローカル issue

GitHub を使わずに、環境の中に「やること」を貯めておけます。貯めた issue は、ボタン一つでエージェントに作業させられます。

### issue を作って作業させる

1. ツリーの `+` メニューから **Local Issues…** を開く（`Mod+p` → `>local_issues` でも可）。
2. 作業ディレクトリを選び、タイトルと説明を書いて保存する。この時点では open のまま。
3. **Start** を押すとキューに入り、環境の既定プロファイルのエージェントがセッションを開いて取り組みます。
4. ターンが終わると done。そのセッションの worktree を main へマージすると、issue は done になります（閉じた issue はそのままです）。

ワークホストが実行するので、ウィンドウを閉じても進みます。ワークスペースの Issues 一覧にも、GitHub の issue と並んで「local」の印付きで出ます。

- Start では、プロファイルとモデル（どちらも Default が初期値）を選べます。Retry も同じです。
- 各 issue には番号（`#12`）が付き、一覧と開いたシートの題名の前に出ます。エージェントやコマンドでも、この番号で指します。
- 説明には画像・ファイル・リンクを添付でき、開いている issue の題名・説明は、あとから（添付も含めて）直せます。
- 優先度（high / normal / low）をつけて、一覧とキューの順を変えられます。別の issue が終わるまで始めない、という順序も指定できます（コマンドかエージェントが指定）。
- ディレクトリではなく、**プロジェクトのタスク**として保存すると、タスク専用のフォルダーで、読み取り専用のリーダーが worktree を作って進めます。→ [プロジェクトとタスク](projects.md#タスク)

### いくつかのやり方で試して比べる

1. issue で試行（attempt）を選ぶ。各試行はプロファイルと、必要ならモデルの組。同じ組を何回選んでもよい。
2. 始めると、試行ごとに同じコミットから新しい worktree が作られ、並行に動きます。
3. issue から、各試行の差分、または 2 つの試行を比べる差分を開いて見比べる。
4. 気に入った試行の worktree を main へマージすると、issue が done になり、ほかの試行を捨てるか聞かれます。

issue の状態は、どれか 1 つでも動いていれば作業中、全部終われば done、全部失敗したときだけ failed です。

### コマンドラインから

```sh
tsumugi issue list [--state <state>] [--dir <path>]
tsumugi issue show <番号>
tsumugi issue create --title "タイトル" --body "説明" [--dir <path>] [--priority high|normal|low] [--after <番号>]...
tsumugi issue edit <番号> [--title …] [--body …] [--priority …] [--after <番号>|none]...
tsumugi issue start <番号> [--attempt <profile>]...
tsumugi issue cancel|retry|close|done|reopen|delete <番号>
```

エージェントは issue の作成・閲覧・並べ替え・クローズ・done にする・再オープン・キャンセルができます。見える範囲は[自分のプロジェクトの issue](projects.md#エージェントにタスクを始めてもらう)です。done は「やりきった」、クローズは「やめた・不要になった」です。開始・リトライ・削除はあなたの操作です。ただし、監督するセッションが issue を指名してワーカーを開くときと、あなたがプロジェクトのタスクの開始を頼んだとき（`start_local_issue`、`start_task`）は、それが開始の操作になります。

## セントラルゲート

リポジトリの完全なチェック（`just ci`、`cargo xtask ci` など）を、各セッションがばらばらに走らせず、ワークホストが 1 か所で 1 回ずつ実行します。多くの worktree でセッションが動いていても、ビルドとテストは 1 回分で済みます。

### 設定する

`settings.toml` にリポジトリごとに書きます。リポジトリの中のファイルがゲートとして実行されることはありません。

```toml
[[gate.repositories]]
path = "/home/you/src/api"          # メインのチェックアウト（.git のあるディレクトリ）
command = "just ci"
known_failures = ["flaky_network"]  # このマシンでいつも落ちるテストの目印
```

### 頼む

1. 変更をコミットする（チェックされるのは最新のコミット。未コミット分は対象外で、件数が答えに出る）。
2. エージェントなら `request_gate` ツールで、あなたならリポジトリで `tsumugi gate` を実行する（`--dir` で別の場所、`--wait` で待つ秒数）。
3. 答えに、合否、終了ステータス、失敗したテスト、既知として除いたテスト、出力の末尾、全出力を持つターミナルが出ます。

## スケジュール

同じ作業を定期的に頼めます。ディレクトリを対象にすると、時刻が来るたびにプロンプトがローカル issue としてキューに入ります。動いているセッションやボットも対象にできます。ワークホストが動いていれば、ウィンドウを閉じていても実行されます。

### 作る

```sh
# 平日 9:00 に依存関係の更新を確認させる
tsumugi schedule create --name deps --trigger weekdays --time 09:00 \
  --dir ~/src/api --prompt "依存関係の更新を確認して、必要なら issue にまとめて"
```

| 項目 | 指定 |
| --- | --- |
| 間隔 | `--trigger` に `hourly`、`daily`、`weekdays`、`weekly`、`every` のどれか。`weekly` は `--days mon,thu`、`every` は `--every-minutes <n>`（5 分〜24 時間） |
| 時刻・タイムゾーン | `--time HH:MM`、`--timezone <zone>`（省略すると作業マシンのタイムゾーン） |
| プロファイル | `--profile <name>`（省略すると既定） |
| 見逃した時刻の猶予 | `--missed-run-grace-minutes <n>`（既定 12 時間） |
| 動いているセッションを起こす | `--session <コード>`（issue の代わりに、そのセッションへメッセージを渡す） |
| ボットに頼む | `--bot <名前または ID> [--project <プロジェクト>]` で Home Chat へ渡す。`--as-task` を足すと、そのボットが率いるプロジェクトのタスクをキューに入れる。[ボットのスケジュール実行](bots.md#ボットのスケジュール実行) |

### 動かす・止める

スケジュールは **一時停止の状態で作られます**。有効にした時点から先の時刻だけが実行されます。例外は、ボットと一緒に作られる [毎晩のメモリ整理](bots.md#メモリの整理tidy) のスケジュールで、これは最初から有効です（issue ではなく、ボットのメモリ整理を始めます）。

```sh
tsumugi schedule list                 # 一覧（有効か、次の時刻、前回の結果）
tsumugi schedule edit <番号> --enabled  # 有効にする（--disabled で止める）
tsumugi schedule run <番号>            # 対象に応じて今すぐ 1 回分を受け付ける
tsumugi schedule runs <番号>           # 実行の履歴
tsumugi schedule remove <番号>
```

スケジュールの一覧と状態は、Local Issues のシートでも見られます。ホストが止まっていた間に過ぎた時刻は、猶予内なら最新の 1 回だけ実行され、それより古いものは skipped として記録されます。

### 結果を読む

スケジュール実行の最後の回答は **レポート** として残ります（プロジェクトごとに最新 20 件）。PC ではプロジェクトの Details の **Reports** か **Catch Up** から、Android では Overview のプロジェクトの詳細か **Catch Up** から開くと、Markdown として読めます。そこから、書いたセッションまたは元の issue に移れます。Catch Up で既読にするまでは未読と表示されます。

仕様は [Schedules](../spec/schedules.md) を参照してください。

## リソース

PC のツリーでプロジェクトやそのボットを選ぶと、セッションがなくても詳細パネルで管理できます。同じプロジェクトのリポジトリ・タスク・ボットで共有します。複数のプロジェクトに属するリポジトリでは、共有先のプロジェクトを選んでください。

プロジェクトに関係するパスやアドレス（設定ファイル、設計書、サイトなど）をとっておけます。保存されるのは参照だけです。

| やりたいこと | 操作 |
| --- | --- |
| パスや URL を追加する | 詳細パネルで `a`（**Add Resource…**）→ パス・ラベル・メモを書く |
| セッションに出てきたリンクや画像を保存する | 詳細パネルの Overview などでその行を選んで `p` |
| 画面の一部を撮って保存する | `>resource.capture`（数秒待つなら `>resource.capture_later`）→ ドラッグで範囲を選ぶ。`Enter` で画面全体 |
| プロジェクトのメモ（Markdown）を作る | 右クリックの **New memo…**（`>memo.add`）→ 題名を入れると Neovim で開く。メモを外すとファイルも消える |
| ラベルやメモを直す / 外す | Resources タブで `e` / `D` |
| 開く | Resources タブで `Enter`、またはピッカーのリソースのスコープ |
| エージェントに追加してもらう | 「これをリソースに追加して」と頼む |

「conf のリンク見て」のようにあいまいに指したとき、エージェントは推測する前にリソースを検索するよう教えられています。

## CLI の使い方を調べる

`tsumugi --help` でコマンドを探し、`tsumugi browser -h` で操作の一覧、`tsumugi browser wait --help` で引数と失敗する条件を読めます。作業ホストは起動しません。

ブラウザを操作する前に `tsumugi skills get browser` で手引きを読みます。Tsumugi の窓を開き、自分の worktree でページを開いたら、`snapshot` で操作対象を確認します。ページが変わったら参照を取り直します。

## スキル

PC・Android での追加と更新は [Settings](config.md#settings-ウィンドウ) から行えます。

Tsumugi は、エージェントが読むスキル（隣にセッションを開く方法、リーダーの手順の `issue-supervisor`、ブラウザの手引きの `browser`、ボットが Home Chat を区切る `bot-reset` など）を同梱しています。

```sh
tsumugi skills                     # 一覧
tsumugi skills install             # 各プロファイルのスキルフォルダーに入れる
tsumugi skills install --dry-run   # 何が入るかだけ見る
tsumugi skills get <skill>         # 本文を表示
```

インストールされるのは短いスタブで、本文は実行中の tsumugi から読まれます。tsumugi を更新すれば、入れ直さなくても新しい本文になります。あなたが書き換えたコピーや同名の別スキルは上書きしません。

## 外部の MCP クライアントから使う

PC の Claude Desktop や Cursor で、ローカルの MCP サーバーとして `tsumugi mcp --client` を登録します。既定では閲覧、ローカル issue の作成、ボットへの相談ができます。閲覧だけなら `--read-only`、タスクの開始も許すなら `--allow-start` を付けます。
