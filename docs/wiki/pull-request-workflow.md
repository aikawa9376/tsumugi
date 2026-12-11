# ドラフト PR で作業を引き渡す

[wiki トップ](README.md) ／ 仕様：[作業の終わり方](../spec/projects.md#how-work-finishes)・[ドラフト PR の作成](../spec/opening-sessions.md#opening-a-draft-pull-request)・[新着の PR コメント](../spec/review.md#new-pull-request-feedback)

GitHub でレビューしてからマージするリポジトリでは、エージェントからドラフト PR を受け取れます。まず自分で内容を確認し、準備ができたらチームにレビューを依頼します。

## リポジトリを設定する

1. エージェントが使う `AGENTS.md` や `CLAUDE.md` をリポジトリにコミットします。作業中に行うテスト、守る手順、PR の本文に書くことをまとめておくと、新しい worktree でも同じ指示を読めます。
2. 引き渡し前に必ず実行するチェックがあれば、作業マシンの `settings.toml` にセントラルゲートを設定します。`path` には主チェックアウトを指定します。

   ```toml
   [[gate.repositories]]
   path = "/home/you/src/api"
   command = "just ci"
   ```

   エージェントはコミットしてから `request_gate` を呼びます。ワークホストはゲート専用の worktree でチェックし、公開するコミットが通過していればドラフトの作成に進めます。[ゲートの設定と使い方](agents.md#セントラルゲート)
3. 同じ設定ファイルで、ドラフト PR での引き渡しを許可します。作業マシンに `gh` を入れ、ドラフトを作るアカウントでサインインしておきます。

   ```toml
   [[finish.repositories]]
   path = "/home/you/src/api"
   finish = "pull_request"
   ```

   プロジェクトのタスクに共通の既定値を設定する場合は、`tsumugi project list --json` で調べたプロジェクト ID を使います。リポジトリの設定が優先されるので、個別に `finish = "merge"` も選べます。タスク外のセッションでドラフト PR を作らせるには、リポジトリの設定が必要です。

   ```toml
   [[finish.projects]]
   project = "replace-with-your-project-id"
   finish = "pull_request"
   ```

## ドラフトを確認してレビューを依頼する

1. **作業を頼みます。** プロジェクトのタスクを始めるか、設定済みのリポジトリの worktree でセッションを始め、ドラフト PR まで頼みます。エージェントはテスト・コミットを行い、ゲートがあれば通過後に `open_pull_request` で push してドラフトを作ります。報告のリンクや、タスク・issue に付いた PR から開けます。
2. **自分でドラフトを確認します。** 差分を読み、気になる箇所に GitHub でコメントします。作業マシンの `gh` と同じアカウントで書いた新着コメントは、自動でそのブランチのセッションへ渡ります。修正を確認してから push を承認します。[コメントの渡し方](#レビューコメントをエージェントへ渡す)
3. **チームにレビューを依頼します。** PR タブで **Mark ready**（`m d`）を選んで確認します。続けて **Request reviewers**（`m v`）で、GitHub のログイン名や `organization/team` を入力し、依頼先を確認します。
4. **チームの指摘に対応します。** PR タブの **Review comments** で指摘を読み、直してほしいコメントを選んで **Send** を押します。修正内容を確認し、エージェントが提案する push や GitHub への返信を承認します。

必要なドラフトをすべて引き渡し、リーダーのセッションが終了すると、タスクは **Done** になります。PR のレビュー中やマージ後も、タスクや issue から PR をたどれます。ワークホストはウィンドウとスマホを閉じている間も、追跡中の開いている PR を確認します。[タスクの終了条件](../spec/projects.md#finishing-a-task)

## レビューコメントをエージェントへ渡す

- **自分の新着コメント** は、作業マシンの `gh` がそのリポジトリで使うアカウントからの投稿なら自動で渡ります。**ほかの人の新着コメント** は、**Review comments** を開き、内容を読んで、渡すものを選び **Send** を押します。
- セッションが作業中やあなたの返事待ちなら、メッセージは順番を待ちます。対応する worktree にセッションがなければ、新しいセッションの下書きができます。PR タブの **Review comments** → **Open draft** で開き、依頼を確認して送ります。
- Tsumugi が初めてその PR のコメントを読み取ったときに、すでにあった未解決スレッドは、PR タブで `F` を押して依頼の下書きにできます。GitHub に返信したりスレッドを解決したりするときは、PR タブで操作します。[PR タブの操作](review.md#pr-と-issue-のタブ)
- Android では **Overview** や **Issues** の **Review comments** から、選んだコメントを渡せます。**Ask a bot** でプロジェクトとボットを選んだ場合は、Home Chat の下書きを見直して送ります。[Android の操作](android.md#pr-のレビューコメントを渡す)
