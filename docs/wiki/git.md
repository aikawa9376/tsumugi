# Git と worktree

[wiki トップ](README.md) ／ 仕様：[details](../spec/details.md)・[tree](../spec/tree.md)・[worktree-setup](../spec/worktree-setup.md)・[ai-actions](../spec/ai-actions.md)

Tsumugi では、エージェントごとに Git の worktree を分けて並行に作業するのが基本の流れです。worktree の作成からコミット、main へのマージ、片付けまでを、ツリーと詳細パネルから操作できます。

```text
worktree を作る (W) → セッションで作業 → 差分を見る (d) → コミット (c) → main へマージ (I) → 片付け (C)
```

## ツリーの見え方

Git リポジトリのワークスペースの下に、何かが動いている worktree ごとに行ができます。worktree の下は Files、Sessions、Terminals、Neovim、Browser の見出しに分かれます。

| やりたいこと | ツリーでのキー |
| --- | --- |
| セッションのない worktree も表示する | `!` |
| ワークスペース・worktree を上にピン留めする | `p` |
| worktree の並べ方を変える（ホストの順 → 最近の活動順 → 名前順） | `S` |
| 眠っている worktree を隠す | `g h s` |
| 何も動いていない worktree を隠す | `g h i` |
| 他の worktree があるときメインのチェックアウトを隠す | `g h m` |
| フォルダーをツリーに追加する | `A` |
| ツリーを絞り込む | `/`（どこからでも `Mod+f`） |
| Git の状態を読み直す | `r`（どこからでも `Mod+r`） |

ワークスペースは、自分で外すまでツリーに残ります。

## worktree を作る

1. ツリーでワークスペースか worktree を選んで `W`（または行の `+`）。
2. ダイアログで名前を入れる。
3. 起点を選ぶ：メインのチェックアウト、ローカルブランチ、リモートのブランチ（先に fetch される）、または任意のコミット。
4. 必要ならブランチ名を入れる（省略するとディレクトリ名になる）。
5. 決定すると worktree ができ、そこで新しいセッションを始められます。

ピッカー（`Mod+p`）の worktree のスコープで存在しない名前を打ち、「Create worktree」を選んでも作れます。詳細パネルの Log でコミットを選んで `W` を押すと、そのコミットを起点にできます。

### 新しい worktree の準備を自動にする

新しい worktree には、Git に無視されたファイル（`.env` など）や依存関係がありません。リポジトリのメインのチェックアウトに次のファイルを置いてコミットしておくと、Tsumugi が準備します。

`tsumugi.toml`：

```toml
setup_agent_startup_policy = "wait_for_setup"  # 準備が終わってからエージェントを起動。既定は start_immediately

[scripts]
setup = """
pnpm install
"""

[[default_tabs]]        # 最初はエージェント自身のタブ
title = "Agent"
[[default_tabs]]        # 2 つ目以降はターミナルとして開く
title = "Git status"
command = "git status --short"

[worktree]
shared_directories = [".cache"]   # 全 worktree でリンクして共有する、無視されたディレクトリ
```

`.worktreeinclude`：メインのチェックアウトから worktree へコピーする「無視されたファイル」を 1 行に 1 つ書きます。

スクリプトを実行するかどうかは、あなたの設定 `[worktree_setup] run_policy` で決まります。`ask`（既定：毎回見せて確認）、`run`、`skip` から選べ、`[[worktree_setup.repositories]]` でリポジトリごとにも決められます。リポジトリ側のファイルからこの方針を変えることはできません。

## 変更を見る

詳細パネル（`Mod+d`）の Code タブに、選んでいる worktree の変更が出ます。

| やりたいこと | 操作 |
| --- | --- |
| worktree の変更をまとめて差分タブで開く | ツリーで `d` |
| 選んだファイル・コミットの差分を開く | 詳細パネルで `T`、または `Enter` |
| 差分を自分の Neovim で開く | 詳細パネルで `E`（diffview.nvim があれば使う） |
| 詳細パネルのタブを切り替える | `Tab` / `Shift+Tab`、`1`〜`9` |

差分タブでのレビューの仕方は [差分レビューと GitHub](review.md) を見てください。

Changes の各行は Git と同じ 2 文字（index・worktree）で状態を示します。その下の **Committed on Branch** には、ベースから分かれて以降にこのブランチがコミットしたファイルが並びます。ブランチ名、比較しているベース、ahead / behind の数、追加・削除行数も Changes に出ます。

### ターンの前後の差分を見る・ファイルを戻す

Git の worktree でセッションを開くと、ファイルが変わったターンごとのスナップショットを使えます。最初の状態や、自分で編集したファイルも含まれます。

**やり方**

1. セッションを開き、詳細パネル（`Mod+d`）の **Code** → **Turn snapshots** を開きます。
2. 差分を見るには **Compare from** と **Compare to or rewind to** で比較する時点を選び、**Compare** を押します。
3. ファイルを戻すには **Compare to or rewind to** で戻り先を選び、**Rewind** → **Confirm rewind** を押します。

戻るのは worktree のファイルです。会話、ブランチ、ステージ、stash は保たれます。直前のファイルは **Before rewind** として保存され、同じ操作で戻せます。その worktree でエージェントのターンが進行中なら、終了してから操作してください。

仕様は [Turn snapshots](../spec/details.md#turn-snapshots) を参照してください。

## ステージとコミット

詳細パネルの Changes で操作します。

| やりたいこと | キー |
| --- | --- |
| 選んだファイルをステージ / アンステージ（押すたびに切り替え） | `s` |
| 全部ステージする | `S` |
| 選んだファイルの変更を捨てる | `X`（確認あり） |
| コミットする | `c` → 入力欄にメッセージを書く → `Ctrl+Enter` |
| 直前のコミットを直す（amend） | `C` |
| コミットメッセージを AI に書かせる | `M`（入力欄に入るので、読んで直して送る） |
| pull する | `u` |
| push する | `P`（上流がなければ設定する） |
| 強制 push する | `F` |
| PR を作る | `R` → 入力欄のタイトル・本文と `Base:` `Draft:` 行を確認して送る |
| PR のタイトルと本文を AI に書かせる | `A` |
| 比較するベースを変える | `b` → 入力欄にベースを書いて送る（空で自動に戻る） |

### コンフリクトしたとき

| やりたいこと | キー |
| --- | --- |
| 解決したファイルを解決済みにする | `s`（ステージ） |
| すべて解決したのでマージ・rebase などを続ける | `m` |
| マージ・rebase などをやめて元に戻す | `Q` |
| AI にコンフリクトを解決させる | `I`（解決用セッションの下書きが開く） |
| フックに拒否されたコミットを AI に直させる | `H` |

## ログを使う

詳細パネルの Log でコミットを選んで操作します。指示しない限り、リポジトリには何も書きません。

| やりたいこと | キー |
| --- | --- |
| ハッシュをコピー | `Y` |
| GitHub で開く | `O` |
| AI に説明させる | `x`（説明用セッションの下書きが開く） |
| そこからブランチを作る | `B` → ブランチ名を書いて送る |
| そこから worktree を作る | `W` |
| 今のブランチに cherry-pick する | `t`（確認あり） |
| revert する | `v`（確認あり） |

## AI アクション

コミットメッセージ（`M`）、PR の本文（`A`）、フックの失敗の修正（`H`）、コンフリクトの解決（`I`）は、エージェントに頼む操作です。どれも自動では反映されません。書かれたものは入力欄や下書きに入るので、読んで直してから、送る・コミットする・push するのはあなたです。

使うプロファイル、追加の引数、プロンプトのテンプレートは、`settings.toml` の `[ai_actions.commit_message]`、`[ai_actions.pull_request]`、`[ai_actions.fix_commit_failure]`、`[ai_actions.resolve_conflicts]` で変えられます。リポジトリごとの上書きは `[[ai_actions.repositories]]` に書きます。

## ブランチを AI に見てもらう

ツリーで worktree を選んで、次のキーを押すと、そのブランチのベースとの差分について頼む下書きが開きます。送るとセッションが始まります。

| キー | 頼む内容 |
| --- | --- |
| `g r` | ブランチの変更をレビューしてもらう |
| `g e` | ブランチの変更を説明してもらう |
| `g n` | 変更の行にレビュー用のメモを付けてもらう（差分タブに表示される） |

## ブランチへ移動する

1. ツリーで worktree を選んで `b`（**Go to Branch…**）。
2. ブランチが新しい順に、どこでチェックアウトされているか付きで並ぶ。
3. `Enter` でそのブランチの worktree へ移る（なければ作る）。`Ctrl+o` なら表示中の worktree をそのブランチに切り替える。

## worktree の状態を示す

worktree に「to do / in progress / in review / completed」の状態と 1 行のコメントを付けられます。状態は名前の横のチップに出て、ツリーの絞り込みで `status:todo` のように探せます。コメントはツリーには出ません。コメントがないときは、そこで働くエージェントがタイムラインに書いた最新のメモが使われます。

| 方法 | 操作 |
| --- | --- |
| ウィンドウから | ツリーで worktree を右クリックして状態を選ぶ。`Mod+p` → `>worktree.status` でも選べる |
| コマンドラインから | `tsumugi worktree set --status in-progress --comment "認証まわり"`（状態は `todo` / `in-progress` / `in-review` / `completed`） |
| 読む | `tsumugi worktree show` |
| 消す | `--clear-status` / `--clear-comment`、または `>worktree.status_clear` |

状態のチップをクリックすると、ツリーの絞り込みにその状態（`status:in-review` など）が入ります。

エージェントも自分の worktree の状態をこのコマンドで更新します。

## マージ前チェック（Readiness）

ブランチやタスクをマージする前に、確認が必要な項目をまとめて見られます。

**やり方**

1. ツリーで worktree やタスクの行を選び、右の詳細パネルの **Overview** を開きます。既定では先頭に **Readiness** が出ます。
2. 赤はマージ前の解消が必要な項目、黄は警告、緑は通過したチェックです。リンクのある項目をクリックすると、調べる先を開けます。

| チェック | 開く先 |
| --- | --- |
| 未コミット・未追跡の変更、コンフリクト、途中の Git 操作、ベースより遅れたコミット | **Changes** のあるタブ |
| 設定済みのセントラルゲート | 現在の HEAD の判定が出る。失敗時に出力が残っていれば **Gate** ターミナル |
| 開いている PR の GitHub チェック | 失敗したチェックのログ |
| ローカルの未解決コメント、GitHub の未解決スレッド | 対応する差分レビュー |
| タスク内でベースより先のコミットがある worktree | 最初に該当する worktree のリポジトリの **Clean Up Worktrees** |

読み取れるチェックが表示されます。ゲートを実行する手順は [セントラルゲート](agents.md#セントラルゲート) を参照してください。仕様は [Details の Readiness](../spec/details.md#components) と [Gate](../spec/gate.md) にあります。

## main へマージする

終わった worktree のブランチを、メインのチェックアウトが今いるブランチへマージします。

1. ツリーで worktree を選んで `I`。
2. 確認画面に、入るコミット数、メイン側の未コミット変更の扱い、閉じるローカル issue が出る。
3. 決定するとマージコミットが作られる。
4. 続けて、worktree（とブランチ）を削除するか聞かれる。失うものが表示されます。

メインのチェックアウトの内容を失わないようになっています。

- コンフリクトしそうなときは、メイン側ではマージを始めません。代わりに、メインのブランチを worktree 側に取り込んでそこで解決すること、解決用のセッションを始めることを提案します。
- メイン側の未コミット変更は、確認なしに触りません。既定では stash に退避し、その stash は pop せずに残します。コミットする選択もできます。
- Git が途中で失敗したら abort して元に戻します。

コマンドラインやエージェントからは `tsumugi worktree merge --dir <path>`（または `--branch <name>`）で同じマージができます。

GitHub でレビューしてから取り込む運用は [ドラフト PR で作業を引き渡す](pull-request-workflow.md) を参照してください。

## worktree を眠らせる

しばらく使わない worktree の、セッションのプログラムとターミナルを止めます。ファイル、ブランチ、行、タブは残ります。

| やりたいこと | 操作 |
| --- | --- |
| 眠らせる | ツリーで `Z`（作業中のものがあれば確認） |
| 起こす | `Mod+p` → `>worktree.wake`、または眠っているセッションをフォーカスする |

## worktree を片付ける

| やりたいこと | 操作 |
| --- | --- |
| 1 つ削除する | ツリーで `D`（失うものを表示して確認） |
| まとめて片付ける | ツリーで `C`（**Clean Up Worktrees**） |
| 中のセッションとターミナルを全部終わらせる | `>worktree.close` |
| コマンドラインで | `tsumugi cleanup`（一覧のみ）、`tsumugi cleanup --remove`（消しても失うもののないものを削除） |

`C` の一覧には、各 worktree のブランチ、変更ファイル、未 push のコミット、ベースにマージ済みか、PR の状態、ディスク使用量、最終コミットの古さが出ます。PR がマージ済み・クローズ済みのものは最初から選ばれています。変更や未 push のコミットがあるものは選ばれず、ロック中のものは選べません。

### worktree をピン留めする

片付けの対象から外して保管したい worktree は、ツリーで `C` を押して **Clean Up Worktrees** を開き、その一覧で worktree を選んで `p` を押します。行の右クリックやピンのボタンでも操作できます。Git の worktree ロックが付き、`tsumugi cleanup --remove` など、一覧の外で行う片付けからも保護されます。同じ操作で解除できます。Git で付けたほかのロックは一覧で区別され、Git で管理します。

ツリー上部に表示しておきたいときは、ツリーの worktree の行で `p` を押します。ワークスペース内の先頭に出て、ツリーの非表示フィルターをかけても表示されます。

仕様は [worktree の片付け](../spec/tree.md#cleaning-up-worktrees)・[ツリーの並べ方](../spec/tree.md#arranging-the-tree)・[CLI の片付け](../spec/resource-limits.md#clearing-away-worktrees) を参照してください。
