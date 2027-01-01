# ターミナルとブラウザー

[wiki トップ](README.md) ／ 仕様：[content](../spec/content.md)・[linux](../spec/linux.md)・[saved-commands](../spec/saved-commands.md)

ターミナルは、エージェントの会話とは別にシェル・Neovim・任意のプログラムを動かすものです。動いている worktree の Terminals や Neovim の見出しの下に並びます。セッションと同じく、ウィンドウを閉じても動き続けます。

## シェルを開く

| 場所 | 操作 |
| --- | --- |
| どこでも | `Mod+s`（フォーカス中の作業場所で） |
| ツリー | 行を選んで `$` |
| ピッカー | 場所を選んで `Ctrl+s` |

アカウントのログインシェルが起動します。zsh なら `.zshrc`、エイリアス、プラグインもそのまま使えます。シェルの中ではキーはすべてシェルに届きます（モード表示は `PASS`）。抜けるときは `Ctrl+q h` などで別の領域へ移ります。

起動コマンドや環境変数を変えたいときは **Settings → Programs → Shell** で設定します。

### 出力を探す・使う

| やりたいこと | キー |
| --- | --- |
| 流れた分も含めて検索する | `Ctrl+q /`、`Mod+f`（`Enter` で古いほうへ、`Shift+Enter` で新しいほうへ） |
| 画面内のリンク・ファイル・コミットを開く / コピーする / 端末に貼る | `Ctrl+q f` / `Ctrl+q y` / `Ctrl+q F` のあと、付いた文字を打つ |
| Neovim の操作で読む | `Ctrl+q [` |
| 最後のコマンドの出力をコピーする / 読む | `Ctrl+q g o` / `Ctrl+q g O`（シェルが OSC 133 の印を出すとき） |

### 名前を付ける

端末の名前は、付けた名前、プログラムのタイトル、今いるフォルダー、最初の名前の順で決まります。`Ctrl+q R` か見出しのダブルクリックで変えられ、空にすると自動の名前に戻ります。タブの名前は `Ctrl+q ,` です。ピッカー（`Mod+p`）では、動いている端末を名前で探せます。

### 複数のシェルへ同時に打つ

`Ctrl+q B` で、今のタブに見えているシェル全部へ同じキーが届きます。シェルが 2 つ以上見えているときに使えます。対象は警告色の枠と、ステータスバーの `BROADCAST` で分かります。エージェントと Neovim には送りません。もう一度押すと切れます。タブを替えたとき、分割を拡大したとき、対象が 1 つだけになったときも切れます。

### 配置を保存する

`Ctrl+q g l` で、分割の並び・大きさ・付けた名前をまとめて保存し、あとで別の worktree でも開けます。

1. 保存したいタブで `Ctrl+q g l` を押し、`Ctrl+Shift+N`。名前を打って `Enter`。
2. 開くときは `Ctrl+q g l` で選んで `Enter`。シェルや Neovim、保存したコマンドが新しく始まります。

配置はプロジェクトごとに、作業マシンへ保存されます。セッションやブラウザーなど、ほかのペインは含みません。

## Neovim でファイルを編集する

| やりたいこと | 操作 |
| --- | --- |
| ツリーからファイルを開く | Files を展開して `Enter`（Neovim かビューアーで開く） |
| 作業場所で Neovim を開く | `Mod+e`、ツリーでは `e`、ピッカーでは `Ctrl+Shift+E`（`Ctrl+e`） |
| Markdown などをビューアーから編集する | `e`、または `Ctrl+q e` |
| 新しいファイル / ディレクトリを作る | ツリーで `N` / `K` |
| 隠しファイルを表示する | ファイルツリーで `!` |

ファイル編集用の Neovim は **あなた自身の設定** で起動し、ローカルでは GUI として表示されます。実行ファイル・引数・環境変数は **Settings → Programs → Neovim** で変えられます。依頼を書く入力欄の Neovim とは別物です。

ファイルの行は、そのファイルを開いている Neovim を表します。どのウィンドウにも表示されなくなると `:qa` と同じく終了を求めますが、未保存の変更があれば断って動き続けます。もう一度ファイルの行を開けば戻れます。ウィンドウを閉じただけなら未保存の内容も残りますが、再起動には耐えないので `:w` で保存してください。

## 保存コマンド

`just ci`、開発サーバー、セットアップスクリプトのように、何度も打つコマンドを保存しておけます。

1. ツリーで worktree を選んで `c`（**Saved Commands…**）を押す。
2. 一覧の中で、追加・編集・削除ができる（削除は確認あり）。複数行のコマンドも保存できます。
3. 実行したいコマンドに移って決定すると、確認のあと選択中の worktree で実行されます。

文字を打つと、ラベルやコマンドの一部で絞り込めます。

## 浮動ターミナル

どの worktree にも属さない、ウィンドウの上に浮かぶシェルのパネルです。ちょっとしたコマンドを、表示中の作業を変えずに打ちたいときに使います。

| キー | 操作 |
| --- | --- |
| `Ctrl+Alt+a` | 開く → キーを渡す → 閉じる（押すたびに順に） |
| `Ctrl+Alt+t` | 浮動ターミナルに新しいシェルを足す |
| `Ctrl+Alt+]` / `Ctrl+Alt+[` | 次 / 前のシェルへ |
| `Ctrl+Alt+w` | 今のシェルを閉じる |
| `Ctrl+q g f` | 今のシェルを通常のタブへ出す。タブのシェルで押すと浮動ターミナルへ入る |

パネルは見出しのドラッグで動かし、端や角で大きさを変えます。見出しのダブルクリックで元に戻ります。**Settings → General → Follow the active pane's folder** を入れると、新しいシェルが今のペインのフォルダーで始まります。

閉じても中のシェルは動き続けます。別の worktree を表示していても、ウィンドウを開き直しても、同じ状態で戻ります。

## ブラウザー

環境ごとのブラウザーで、Web ページやローカルの開発サーバーを Tsumugi の中で開けます。

1. アプリメニュー、またはツリーの行の開始メニューから **Open Browser** を選ぶ。
2. 開いた worktree の **Browser** 見出しの下にページが並びます。
3. アドレス欄に URL（例：`http://localhost:3000`）を入れて開く。

| やりたいこと | 操作 |
| --- | --- |
| 戻る・進む・再読み込み | ツールバーのボタン |
| キャッシュを無視して再読み込み | 再読み込みを Shift+クリック、または右クリック |
| ページ内を検索する | `browser.find`（`Mod+p` → `>browser.find`）。`Enter` で次、`Shift+Enter` で前 |
| 最後に閉じたページを開き直す | `Mod+Alt+t`（macOS は `Cmd+Shift+t`） |

エージェントも、同じ worktree のページを MCP ツールや `tsumugi browser` で操作できます。開く、読む、クリック、入力、スクリーンショット、PDF 出力、コンソールやネットワークの確認などです。エージェントが動作確認する様子を、そのまま横で見られます。

### セッションが動かしている開発サーバー

詳細パネルの **Overview** に、そのセッションが動かしている Web サーバーのポートが並びます。既定のブラウザーで開く、アドレスをコピーする、止める、ができます。別の作業マシンのサーバーも、ペアリングした接続を通して開けます。Web ページを返さないポートも含めて見るには、[Status タブ](basics.md#詳細パネル)を開きます。

## コンソール内の画像

セッションやターミナルのプログラムは kitty graphics protocol で画像を描けます。グラフやプレビューを端末に描くツールが、そのまま Tsumugi でも動きます。

## コマンドラインからターミナルを操作する

起動や入出力はワークホストが実行するので、ウィンドウがなくても使えます。エージェントが開発サーバーやテストを、あなたから見えるターミナルで動かすときにも使います。

```sh
tsumugi terminal start --program shell --dir ~/src/api --json
tsumugi terminal start --program neovim --dir ~/src/api --json
tsumugi terminal start --program command --dir ~/src/api --json -- npm run dev
tsumugi terminal list --json
tsumugi terminal input --terminal <id> --text "hello" --keys Tab Enter --json
tsumugi terminal screen --terminal <id> --json
tsumugi terminal wait --terminal <id> --text "ready" --timeout 60 --new --json
tsumugi terminal stop --terminal <id> --json
```

`--program command` のターミナルは、プログラムが終わっても画面と終了ステータスが残ります。

シェルを浮動ターミナルで始めるには、次のようにします。`--dir` を省くと設定の `floating_terminal.directory` が使われます。

```sh
id=$(tsumugi terminal start --floating)
tsumugi terminal rename --terminal "$id" --name api
tsumugi terminal list --match name:api --match state:running --json
tsumugi terminal dock --terminal "$id"
tsumugi terminal float --terminal "$id"
tsumugi terminal rename --terminal "$id" --clear
```

`dock` でツリーに戻したシェルは、ツリーから選ぶとタブで開きます。`--clear` は自動の名前に戻します。

`--match` を複数指定すると、すべての条件に合う端末が残ります。`name` とプログラムが付けた題名 `title` は部分一致です。`dir` は開始時のフォルダーとその配下が対象で、`cd` しても変わりません。`program` は `shell`、`neovim`、`command`、`state` は `running`、`exited` から選びます。

`screen --terminal "$id" --scrollback --ansi` で流れた行も色つきで読めます。長すぎる出力は末尾が残り、JSON では `truncated` が true になります。`--scrollback` の代わりに `--last-output` を指定すると直前のコマンドの出力だけを読みます。シェルが OSC 133 の印を出していないと終了コード 1 になります。

### コマンドでペインを並べる

エディタの端末を開いて、別のシェルで次の例を実行すると、エディタの右にサーバー、その下にログが並びます。`editor` には `tsumugi terminal list` の先頭列にあるエディタの ID を入れてください。

```sh
editor=YOUR_EDITOR_ID
server=$(tsumugi terminal start --split right --beside "$editor" --program command -- npm run dev)
logs=$(tsumugi terminal start --split down --beside "$server" --program command -- tail -F app.log)
tsumugi terminal layout --terminal "$editor" tall
```

`--beside` には端末 ID のほか、エージェントのセッション ID や短いコードも使えます。省略すると、エージェントからは自分のペイン、それ以外では選択中のペインが基準です。分割できなくても、起動した端末の ID は標準出力に残ります。警告は標準エラーに出て、`--json` では `"placed": false` になります。

- `tsumugi terminal show --terminal "$logs"` でログを表示します。入力欄や別のペインにキーが届いている間、新しいタブは裏に開きます。キーも移すときは `--focus` を付けます。エージェントからは指定できません。
- `tsumugi terminal zoom --terminal "$logs" on` で拡大し、`off` で戻します。入力先を隠す拡大はできません。
- `layout` の `tall` は指定したペインを左に、`fat` は上に置きます。`grid` は格子状に並べ、`equal` は今の分割を均等にします。

浮動ターミナルの `show` はパネルを開いて選びます。分割の基準にしたり、拡大・整列したりするには、先に `dock` で戻して `show` で開きます。
