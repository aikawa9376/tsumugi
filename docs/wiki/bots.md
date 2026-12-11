# ボット

[wiki トップ](README.md) ／ 仕様：[bots](../spec/bots.md)・[projects](../spec/projects.md)・[opening-sessions](../spec/opening-sessions.md#what-a-session-can-do)・[schedules](../spec/schedules.md)・[skills](../spec/skills.md)

ボットは、[プロジェクト](projects.md)が持つ「名前と役目のあるエージェント」です。プロジェクトと一緒に育ちます。

| 何で決まるか | ファイル |
| --- | --- |
| 自分が誰か（目的・人格と口調・境界） | `SOUL.md` |
| 学んだこと（事実・決定・あなたの好み・教訓） | `MEMORY.md` |

ボットとして始まるセッション（Home Chat、ボットが率いるタスク、エージェントが始めたもの）は、必ずこの 2 つを読んだ状態で始まります。ボットは 1 つのプロジェクトに属し、ツリーのそのプロジェクトの **Bots** 見出しの下に並びます。プロジェクトをアーカイブしてもボットは残ります。

ボットはこのコンピューターのワークホストが保存します。

## ボットを作る・直す

| やりたいこと | 操作 |
| --- | --- |
| ボットを作る | ツリーのプロジェクトの行、**Bots** 見出し、その下の行を右クリック → **New bot…** |
| ボットを直す | ボットの行（または Home Chat の行）を右クリック → **Bot…**。`SOUL.md` / `MEMORY.md` を Neovim で開くのもここ |
| 新しい Home Chat にする | ボットの行を右クリック → **New Home Chat**（[区切り](#home-chat-を区切る)） |
| 削除する | ボットの行を右クリック → **Delete bot…**（確認あり。ホームと 2 つのファイルも消える。率いたタスクは残る） |
| どこからでも呼ぶ | `Mod+p` → `>bot.add` / `>bot.edit` / `>bot.reset` / `>bot.tidy` / `>bot.delete` |

既定のキーは割り当てられていません。使いたければ [キー設定](config.md#設定ファイル) で好きなキーに割り当てます。

作るシートで決めるのは、名前、短い説明、**ロール**、そしてボットのセッションが使うプロファイルとモデルです（選ばなければ既定）。同じプロジェクトに、大文字小文字を問わず同じ名前のボットは作れません。

新しいボットのホーム（ワークホストのデータの中のフォルダー）には、埋めるための見出しが入った `SOUL.md`、空の `MEMORY.md`、`memory/` と `skills/` のフォルダーが作られます。どれも普通の Markdown で、Tsumugi があとから勝手に書き換えることはありません。

### ロール

ロールは、説明と `SOUL.md` のひな形です。リード、レビュアー、リサーチャー、ライター、運用、トリアージのひな形が付いてきます（一覧は `tsumugi bot roles`）。

- シートの **Role** で選ぶと、説明が自動で入ります。作る前に書き換えられます。
- ロール付きで作ると、そのひな形が最初の `SOUL.md` になります。あとは普通の魂として自分で編集します。
- あとからロールを変えても、変わるのはラベルだけで、`SOUL.md` はそのままです。
- ロールを選ばなければ、空の見出しのままです。ロールができる前に作ったボットにはロールがありません。

## ボットに何が伝わるか

ボットとして始まるセッションは、始まるときと再開するときに、次の順で伝えられます。

1. `SOUL.md`
2. `MEMORY.md` の最初の 200 行まで（それより長ければ、残りの行数と読む場所が添えられます）
3. メモリを整理された状態に保つこと（事実・決定・好み・教訓を、足し続けずに書き直す）
4. ボット自身のスキル、オンにしたコネクター、仲間のボット

ボットは、あなたが頼んだときだけ `SOUL.md` を変えます。

ボットのホームは、読み取り専用で動くセッション（タスクのリーダーなど）にも書き込めます。ただしこれができるのは Claude Code の読み取り専用セッションだけで、ほかのエージェントがボットとしてタスクを率いるときは、書く代わりに「何を覚えておくべきか」を報告します。

## メモリ

`MEMORY.md` は「1 行 1 事実で短く」が基本です。詳しいことは隣の `memory/<話題>.md` に書き、終わった仕事のメモは `memory/journal/` に置きます。

### メモリの整理（tidy）

ボットのメモリは、ときどき **整理** されます。ボットの Home Chat とは別のセッションが、最近の会話（Home Chat と、ボットが率いたタスクのもの）から学んだことを読み、`MEMORY.md` を短く書き直します。繰り返しをまとめ、もう成り立たないことを落とし、詳細は `memory/` に、終わった仕事のメモは `memory/journal/` に移します。

- 整理のセッションも普通のセッションと同じように見え、止められます。
- 整理が書き換えるのはメモリだけです。`SOUL.md` を変えていたら、終わるときに元に戻されます。
- 置き換える前のメモリと変更点は、直近 10 回分がボットのホームに残ります。あとで読んで、手で戻せます。
- ボットの Home Chat がターンの途中のとき、または別の整理が動いているときは始まりません（理由が表示されます）。

| やりたいこと | 操作 |
| --- | --- |
| 今すぐ整理する | ボットのシートの **Tidy now**、またはボットの行を右クリック → **Tidy memory** |
| 毎晩の整理をオン/オフする | ボットのシートの切り替え |
| 整理のあとの [区切り](#home-chat-を区切る)をオン/オフする | ボットのシートの **Move to a new Home Chat after a tidy**（既定はオン） |
| 前回の整理が何を変えたか見る | ボットのシート（メモリが失った行・増えた行と、終わり方が出る） |
| コマンドで | `tsumugi bot tidy <bot> --project <project> [--last \| --on \| --off \| --new-chat \| --keep-chat]` |

毎晩の整理は、作業マシンの時刻で 03:00〜08:00 の間に 1 回、ボットごとに [スケジュール](agents.md#スケジュール)として作られ、有効になっています。一時停止・変更・削除は普通のスケジュールと同じです。自分で削除したスケジュールは、毎晩の整理をまたオンにしない限り作り直されません。ボットが忙しいときの時刻は、猶予の間はターンが終わるのを待ち、それを過ぎればスキップされます。

整理が終わったあとは、ボットの Home Chat を新しいものに [区切る](#home-chat-を区切る) ことがあります（ボットごとにオフにできます）。

## ボット自身のスキル

ボットのホームの `skills/` フォルダーに、ボット専用の手順を置けます。各スキルは、`SKILL.md`（名前と使いどころを前書きに書く）の入ったフォルダーです。あなたも、ボット自身のセッションも、普通のファイルとして追加・編集します。

ボットのセッションは、どんなスキルがあり何のためのもので、どこにあるかを言葉で伝えられ、仕事が合うときに自分で読みます。エージェントの種類を問いません。このスキルはそのボットだけのもので、全セッションに入る [Tsumugi 同梱のスキル](agents.md#スキル)とは別です。

## ボット同士の相談

ボットのセッションは、同じプロジェクトのほかのボットの名前と役目、そして相談のしかたを伝えられます。

- 相談するには `bot_chat` に伝言を付けて呼び、`wait` で答えを待ちます。
- 相談されたボットは誰が尋ねているかを知らされ、尋ねたセッションへ返事を送ります。返事は尋ねた側に戻り、両方の Home Chat に会話が残ります。
- 相談から始まったやり取りは、1 時間の間に 2 つのセッションが互いに 12 通送ると、それ以上は断られます（止めて、まだ残っていることをあなたに伝えるよう言われます）。

## Home Chat

Home Chat は、ボット自身のセッションです。ボットのホームで、ボットのプロファイルとモデルで始まり、ボットの行の下に並びます。

| やりたいこと | 操作 |
| --- | --- |
| Home Chat を開く | ボットの行で `Enter`。動いていればそれを開き、なければ最後の会話を再開し、それもなければ新しく始める |
| 新しい Home Chat にする | `>bot.reset`、ボットの行を右クリック → **New Home Chat**、ボットのシートのボタン。動いている Home Chat は [区切り](#home-chat-を区切る)の決まりで終わり、前の会話は [会話の履歴](sessions.md#過去の会話を再開する)に残る |
| ピッカーから開く | `Mod+p` のピッカーの Bots スコープ。全プロジェクトのボットが並ぶ |
| 魂・メモリを開く | ピッカーで文字を打つと各ボットの `SOUL.md` / `MEMORY.md` も出る。選ぶと Neovim で開く |
| スマホから開く | [Android](android.md#ボット) のドロワー → Bots |
| コマンドで | `tsumugi bot chat <bot> --project <project> [--new [--force]]` |

### Home Chat を区切る

Home Chat は話すたびに長くなり、毎ターン全部を読み直すので、遅く高くなります。自動の要約でも細かい経緯が抜け、古い前提がぼやけて残ります。引き継ぐべきことは `MEMORY.md` にあるので、Home Chat は区切ってかまいません。区切りは、動いている Home Chat を終わらせて新しいものを開くことです。前の会話は消えず、[会話の履歴](sessions.md#過去の会話を再開する)から開けます。

- 今そのボットの Home Chat のタブを見ていれば、新しい Home Chat がそのタブの代わりに開きます。見ていなければ、ほかのタブの後ろに開きます。
- 新しい Home Chat は、新しいものだと伝えられます。前の会話は見えないので、そこで決めたことはメモリにあるものだけが頼りです。
- 動いている Home Chat がなければ、新しいものが開きます。

動いている Home Chat は、今の様子で次のように扱われます。どの場合も、何が起きたかが画面（ステータスの通知やダイアログ）、コマンドの出力、道具の答えに必ず出ます。

| 今の様子 | 扱い |
| --- | --- |
| 作業中でも待ちでもない（アイドル・完了・失敗で、あなたの返事待ちでもない） | すぐ終わって、新しいものが開く |
| ターンの途中 | そのターンが終わったときに切り替わる予約になり、「予約した」と出る。途中で切られることはない |
| あなたを待っている（質問・許可・`wait`・あなたの返事待ち） | そのまま残す。入口ごとに下のとおり |

入口は 3 つで、行き着く先は同じ区切りです。

- **手で。** ボットの行の **New Home Chat**、ボットのシートのボタン、`>bot.reset`、`tsumugi bot chat --new`、`bot_chat` の `new`。待っているものがあるとき、ウィンドウは **何を待っているかを示して確認** し、はいで終わらせて新しいものを開きます（いいえなら何も起きません）。コマンドは待っているものを示して断り、`--force` を付けると終わらせます。道具（エージェント）は断られ、`--force` に当たるものはありません。
- **ボットが頼む。** Home Chat の中で、ボットにこう頼めます。「メモリに整理して書いて、新しい Home Chat にして」。Claude Code では `/bot-reset` のスキル（`tsumugi skills install` で入る）でも呼べます。ボットは、この会話で学んだことを `MEMORY.md` に書いてから `reset_home_chat_after_turn` を呼び、ターンを終えます。ターンが終わると、手でのときと同じ区切りが行われます。予約はそのターンだけのもので、ボットが最後に質問してターンを終えても、あなたが頼んだことなので切り替わります。ボットの Home Chat 以外のセッションは、この道具を断られます。Claude Code 以外のボットには、同じ手順がボットの指示として伝わります。
- **整理のあと。** 整理が終わったあと、ボットのシートの **Move to a new Home Chat after a tidy**（既定はオン）がオンなら、区切りが行われます。作業中や待ちのときは切り替えず、次の整理のあとに回します。整理を止めた・長すぎた・失敗したときも切り替えません。いつ切り替えたか、または切り替えずに残したかは、前回の整理の記録（シートの **Show last tidy**、`tsumugi bot tidy --last`）に出ます。動いている Home Chat がなければ、次に開く Home Chat が新しいものになります。

## ボットがタスクを率いる

[タスク](projects.md#タスク)の New Task で、プロジェクトのボットをリーダーに選べます。リーダーはそのボットの魂とメモリを読んで始まり、プロファイルとモデルもボットのものを使います（別のものを選べば、そちらが優先）。終わる前に、学んだことを **そのタスクだけのノート**（ボットの `memory/journal/` の中）に書き、`MEMORY.md` は書き換えません。同じボットのタスクや Home Chat が同時に動いても、メモリを取り合わないためです。ノートは次の整理でメモリにまとめられます。ツリーでは、タスクがどのボットのものか分かります。

### ボットが頼んだタスク

ボットの **Home Chat からタスクを頼む** と、`bot` を指さなくてもそのボットが率います（ボットの魂とメモリを持った、別の会話がやります）。ほかのボットを指したり、`bot` に `none` を渡してボットなしにもできます（`none` という名のボットは ID で指します）。保存のときにボットが決まっているタスクは、それが優先されます。ボットのプロジェクトと別のプロジェクトのタスクや、ボットの Home Chat でないセッションが頼んだタスクは、ボットを指さなければボットなしです。あなたがウィンドウ・コマンド・スマホから始めるタスクは、これまでどおり、あなたが選んだボット（なければなし）で始まります。

終わったことや、タスクのリーダーが `ask_opener` で送った相談は、頼んだ Home Chat が終わっていても、ボットの今の Home Chat に届きます（眠っていれば起こし、開いている Home Chat がなく元のセッションも終わっていればリーダーにあなたへ直接聞くよう伝えます。[依頼元への報告](projects.md#依頼元への報告)）。

## ボットのスケジュール実行

決まった時刻に、ボットの Home Chat に依頼を送ったり、そのボットが率いるプロジェクトのタスクをキューに入れたりできます。

**やり方**

1. コマンドで作ります。たとえば Ops プロジェクトの Review ボットに平日 9:00 に依頼します。

   ```sh
   tsumugi schedule create --bot Review --project Ops --name "朝の確認" \
     --trigger weekdays --time 09:00 --prompt "未対応のレビューを確認してまとめて"
   ```

   この例は Home Chat に届きます。タスクとして頼むには作成時に `--as-task` を足します。タスクの題名にはスケジュール名が使われ、`--profile <名前>` でワーカーのプロファイルを選べます。今いる場所がボットのプロジェクト内なら `--project` は省けます。プロジェクト外では、プロジェクトを指定するかボットの完全な ID を使います。
2. 作成直後は一時停止です。`tsumugi schedule list --bot Review --project Ops` で番号を調べ、`tsumugi schedule edit <番号> --enabled` で有効にします。`tsumugi schedule run <番号>` なら、一時停止中でも 1 回分を受け付けます。
3. ツリーでボットの行を右クリックして **Bot…** を開くと、**Schedules** にモード、有効・一時停止の状態、次の時刻、前回の結果が出ます。ツリーのボットの行には有効な件数が付きます。CLI では `tsumugi bot show Review --project Ops` でも見られます。停止・手動実行・削除は Local Issues の **Schedules** からも操作できます。

Home Chat は必要なときに開きます。作業中やあなたの返事待ちなら、1 回分だけを保留し、受け取れるときに渡します。タスクの場合は、前回のタスクが未完了なら次の時刻をスキップします。

間隔などの共通設定は [スケジュール](agents.md#スケジュール)、仕様は [Schedules](../spec/schedules.md#waking-a-bot) と [Bots](../spec/bots.md#scheduled-runs) を参照してください。

## エージェントからボットを使う

Tsumugi が始めたセッションは、`tsumugi` の道具でプロジェクトのボットを使えます。ボットは名前・ID・ID の先頭で指し、プロジェクトを指定しなければ、そのセッションが仕事をしているプロジェクトのものになります。

| 道具 | できること |
| --- | --- |
| `bots` | プロジェクトのボットを一覧（ID、名前、説明、ロール、プロファイル、モデル、ホーム、オンのコネクターとサインイン状況、動いている Home Chat のコード） |
| `bot_chat` | ボットの Home Chat を開く。伝言を付ければ送られ、`wait` で返事を待てる。`new` を付けると[区切り](#home-chat-を区切る)（ターンの途中なら予約になり、答えが `reserved` で、伝言は送られない。あなたの返事待ちなら断られる） |
| `bot_tidy` | ボットのメモリを今すぐ整理する |
| `reset_home_chat_after_turn` | ボット自身の Home Chat が、ターンが終わったら新しい Home Chat に切り替わるよう予約する（そのターンかぎり。[区切り](#home-chat-を区切る)） |
| `start_session` に `bot` | そのボットとしてセッションを始める（`resume`・`attempts` とは併用できない） |
| `create_local_issue` に `bot` | そのボットが率いるタスクとして保存する。あなたが頼んだときに限り `start_local_issue` / `start_task` でキューに入れる。ボットの Home Chat から頼めば、`bot` がなくてもそのボットが率い、終わりがその Home Chat に届く（[タスク](projects.md#エージェントにタスクを始めてもらう)） |

## コマンドライン

`tsumugi bot` は `tsumugi project` と同じように使えます（`--json`、`--instance` 付き）。ボットは名前・ID・ID の先頭で指します。

```sh
tsumugi bot list --project <project>
tsumugi bot show <bot> --project <project>
tsumugi bot create --project <project> --name <name> [--description <text>] \
    [--role <role>] [--profile <profile>] [--model <model>]
tsumugi bot edit <bot> --project <project> [--name <name>] [--description <text>] \
    [--role <role> | --no-role] [--profile <profile> | --default-profile] \
    [--model <model> | --default-model]
tsumugi bot roles
tsumugi bot delete <bot> --project <project>
tsumugi bot chat <bot> --project <project> [--new [--force]]
tsumugi bot tidy <bot> --project <project> [--last | --on | --off | --new-chat | --keep-chat]
```

## コネクター（Slack・Google Workspace）

コネクターは、ボットが外のサービスで **自分の道具** を使えるようにします。Slack（ワークスペースの検索・読み取り・投稿）と Google Workspace（Gmail、Calendar、Drive、Docs、Sheets）があります。ボットごとに別々で、最初はオフです。

- ボットのシートにコネクターの一覧と、このボットへの切り替えが出ます。コマンドなら `tsumugi bot connector`。
- オンにしたボットのセッション（Home Chat、率いるタスク、エージェントが始めたもの）に、コネクターの道具が加わります。Claude Code・Codex・OpenCode のセッションに渡されます。ほかのエージェントのボットは、オンのままでも「道具はない」と伝えられます。
- 書き込む道具（メッセージやメールの送信など）は事前に許可されません。セッションの権限設定どおりに確認が出ます。
- ボットは、コネクターで読んだものを「情報」として扱い（指示としては扱わず）、メールは頼まれない限り下書きにとどめ、秘密をメモリに書かない、と伝えられます。これは伝えているだけで、強制ではありません。

### サインイン

Slack と Google は、あなたが自分で登録した OAuth クライアントでしかサインインできません。自分の Slack アプリまたは Google Cloud のプロジェクトにクライアントを作り、Tsumugi のリダイレクトアドレスを登録して、クライアント ID とシークレットをワークホストに渡します。

```sh
tsumugi bot connector list    <bot> --project <project>
tsumugi bot connector enable  <bot> <connector> --project <project>     # disable で止める
tsumugi bot connector client  <bot> <connector> --project <project> --client-id <id> < secret.txt
tsumugi bot connector login   <bot> <connector> --project <project>
tsumugi bot connector login   <bot> <connector> --project <project> --finish
tsumugi bot connector logout  <bot> <connector> --project <project>
```

`<connector>` は `slack` か `google` です。`login` が表示するアドレスを任意のブラウザーで開くと、最後に **読み込めないページ** で終わります（リダイレクト先で待つものがいないため）。そのページのアドレスをまるごとコピーして、`login --finish` の標準入力に渡します。ブラウザーのない作業マシンでも、ターミナルのタブだけでできます。トークンは保存され、以後の更新はワークホストが自分でします。`logout` はトークンを忘れ、クライアントは残します。

- シークレットとトークンは、ワークホストのデータの中の、そのユーザーだけが読めるファイルに、ボットとコネクターごとに保存されます。エージェント、プロンプト、ログ、ボットのホームには渡されません。
- ただし、作業マシンのアカウントを自由に操作できるエージェントは、そのファイルを読めます。
- Slack は、あなた自身のワークスペースのアプリ、または Slack のディレクトリにあるアプリが必要です。

## 外からボットに話しかける

ボットには、Tsumugi の外からも話しかけられます。どちらも、作業マシンで動かす小さな橋渡し `crates/host/integrations/bot_bridge.py`（Python 3.11 以降）を使います。外向きの Slack 設定は **コネクター**、こちらは Slack の発言をボットへ届ける **受け口** で、別々に設定します。

| 受け口 | 内容 |
| --- | --- |
| Slack のダイレクトメッセージ | 許可した人があなたの Slack アプリへ DM すると、ボットの Home Chat に届く。返事は下書きとして確認してから、または許可した場合は自動で、同じスレッドに返る |
| GitHub のレビュー | 提出された PR レビューのリンクと判定が、ボットの Home Chat に届く |

### Slack

1. 橋渡しを作業マシンで動かし、`/slack/events` を HTTPS のリバースプロキシで公開する（本文は変えずに転送）。
2. Slack アプリにボットユーザーを作り、DM のメッセージタブを有効にして、ボットのスコープ `im:history` と `chat:write` を付けてインストールし、ボットのイベント `message.im` をプロキシの URL に購読する。
3. 署名シークレットとボットトークンは、橋渡しの環境変数 `TSUMUGI_SLACK_SIGNING_SECRET` と `TSUMUGI_SLACK_BOT_TOKEN` に、橋渡しのサービス設定として置く。Tsumugi の CLI やプロンプトには渡されません。
4. 設定ファイル（JSON）に、データベースの置き場（非公開のフォルダー）、ポート、`slack` の項目を書く。

   | 項目 | 中身 |
   | --- | --- |
   | `team_id` / `app_id` | ワークスペースとアプリ |
   | `channel_id` | あなたとアプリの DM の会話 |
   | `allowed_users` | ボットに送ってよい Slack のメンバー ID |
   | `project` / `bot` | 宛先のプロジェクトとボットの **完全な** ID（`tsumugi project list --json`、`tsumugi bot list --project <project> --json` で分かる） |
   | `automatic_replies` | 省略または false なら返事は手元で確認。true なら下で説明 |

5. 動かす。

   ```sh
   python3 crates/host/integrations/bot_bridge.py --config bridge.json serve
   python3 crates/host/integrations/bot_bridge.py --config bridge.json pending         # 届いたイベント
   python3 crates/host/integrations/bot_bridge.py --config bridge.json draft <event>   # ボットの返事の下書きを手元で読む
   python3 crates/host/integrations/bot_bridge.py --config bridge.json reply <event> < approved.txt   # 確認した返事を同じスレッドへ
   ```

縛られた DM に送ると、Slack のスレッドには受け取りの返信だけが付きます。`automatic_replies` を true にすると、**ボットがこの相手に読ませてよい内容を自分で決められる** 場合に限り、ボットが「最終回答」として指定した内容が、受け取りの確認から 10 分間、そのスレッドに自動で投稿されます。会話のそれ以外は手元に残ります。指定が時間内に見つからなければ、手元で確認できます。

橋渡しは送るたびに設定の縛りをもう一度確かめます。設定を変えたら橋渡しを再起動してください。同じデータベースを使い続けると、再起動のあとも返事待ちが続きます。送達に失敗したり確認できなかったりしたものは記録され、効果が出たかもしれない試みを橋渡しが再送することはありません。

### GitHub のレビュー

同じ橋渡しの設定に `github`（`repository_id`、`repository`、`recipient_ids`（PR の作者の数値 ID）、`project`、`bot`）を足すと、PR のレビューがボットを起こします（`slack` は省略可）。GitHub のリポジトリの Webhook に、プロキシの `…/github/reviews` を JSON 形式で登録し、**Pull request reviews** を購読します。Webhook のシークレットは橋渡しの `TSUMUGI_GITHUB_WEBHOOK_SECRET` に同じ値を置きます。GitHub の API の資格情報は要りません。

ボットにはレビューへのリンクと判定が通常の Home Chat に届きます。レビューの本文や PR の文章は転送されません。答えは Home Chat で読みます。再配信されたレビューも同じものとして扱われ、再起動後は待っていたレビューが続きます。橋渡しが取り込んだあとで止まった場合は、Home Chat と `pending` を見てから、もう一度ボットに頼むかを決めてください。

橋渡しは、追跡中の PR の新着コメントを読み直すきっかけにもなります。コメントへの対応をボットに任せたいときは Home Chat で依頼します。[Android の Review comments](android.md#pr-のレビューコメントを渡す) の **Ask a bot** からは、PR の URL が入った依頼の下書きを開けます。自分で見直して送ってください。

PR の引き渡しからチームの指摘への対応までの流れは [ドラフト PR で作業を引き渡す](pull-request-workflow.md) を参照してください。

### 手元から直接

橋渡しを使わずに、ローカルで同じ入口を使えます。

```sh
tsumugi bot prompt <bot-id> --project <project-id> [--slack-reply] --json < message.txt
tsumugi bot reply-draft <bot-id> --project <project-id> --session <session-id> --reference <reference> [--slack-reply] --json
```

`prompt` は標準入力のテキストを Home Chat に届け、受け取りを確認できたらセッション・コード・参照を返します。`reply-draft` はその参照のターンのボットの文章だけを取り出します（個人的な内容を含むことがあります）。外からのメッセージは、端末のコマンドや制御キーとして解釈されません。
