# Android から Tailcat で Tsumugi を使う

Tailcat を使うと、外出先の Android 端末から、作業マシンで回答を待っている
Tsumugi のセッションを見て、短いメッセージを返せます。

## ペアリング済みなら

1. セッションが動いている**作業マシン**の端末で次を実行し、そのまま開いておきます。

   ```sh
   tsumugi remote tailcat
   ```

2. Android で Tsumugi を開き、画面上部のマシン名から接続先を選びます。
   アプリを前面に出している間、回答待ちの一覧が更新されます。

ペアリング情報は保存されています。外からつなぐ日は、上のコマンドを起動すれば
同じアドレスで接続できます。端末で `Ctrl+C` を押すと Tailcat 経由の接続が
終わり、作業中のセッションは作業マシンで動き続けます。

作業マシンでは、コマンドを実行する端末の `PATH` に Tailcat v0.8.0 が必要です。
`tailcat version` で確認でき、見つからなければ OS と CPU に合う配布ファイルを
展開して `tailcat` を `PATH` にあるディレクトリに置きます。
Android 側の Tailcat は Tsumugi アプリに組み込まれています。
[Tailcat v0.8.0 の配布ページ](https://github.com/tailscale/tailcat/releases/tag/v0.8.0)

## 作業マシンで常時つなげるようにする

Linux で systemd を使う場合、メモリ不足で子プロセスが終了してもゲートウェイは動き続けます。Tailcat の通常の停止は失敗扱いになりません。

ログインし直したり再起動したりしても接続を受け付けるには、作業マシンで Tailcat をサービスとして有効にします。ログインシェルの `PATH` に Tailcat v0.8.0 が必要です。

| やりたいこと | 操作 |
| --- | --- |
| サービスを有効にする | Settings → **Accept connections** → **Internet (Tailcat)**、または `tsumugi remote tailcat enable` |
| 状態を確認する | `tsumugi remote tailcat status`。既定インスタンスのアドレスと QR コードは Settings → **Accept connections** → **Show QR & address** で表示します |
| Tailcat を止める | 同じスイッチをオフにするか、`tsumugi remote tailcat disable`。ゲートウェイは引き続き接続を受け付けます |

## 「No session waits on you.」が出るとき

選んだ作業マシンにつながっていて、**あなたの回答を待っているセッションがいまはゼロ件** という意味です。エージェントが作業中なら、ターンが終わるまで待ちます。起動したばかりで未入力のセッションや、休止・終了したセッションも一覧の対象外です。

ターンが終わっても、エージェントが **報告しただけ**（質問をしていない）なら、あなたの返事を待っているとは数えられず、idle として扱われます（[返事を待っているか、報告だけか](android.md#セッション)）。

1. 作業マシンの Tsumugi で Codex などに「接続確認とだけ答えて、最後に『よろしいですか？』と質問して」のように、質問で終わる依頼を送ります。
2. エージェントが答え終わると、そのセッションが返事待ちになります。次の指示を送らずに Android アプリを前面に出します。同じ作業マシンを選んでいれば、**あなた待ち** の中にそのセッションが現れます。
3. セッションを開いて、会話の下の入力欄に次の指示を書いて送信します。選択肢や許可の操作が表示されているときは、[質問と許可に答える](android.md#質問と許可に答える)を参照してください。

## それでも見つからないとき

| Android の表示・状況 | 確認すること |
| --- | --- |
| 質問で終わったはずなのに `No session waits on you.` が続く | 画面上部で正しいマシンを選びます。作業マシンで複数の Tsumugi インスタンスを使っている場合は、Tailcat をセッションがあるインスタンスで起動します。既定以外を使うなら `tsumugi remote tailcat --instance <名前>` のように指定します。 |
| `Connecting…` や `Cannot reach the work machine through Tailcat` が出る | 作業マシンで Tailcat サービスか `tsumugi remote tailcat` が動いているか、Android にそのアドレスが保存されているかを確認します。 |
| 同じ Wi-Fi ではつながる | アプリは LAN を優先します。Tailcat 経由で確認するには、作業マシンはそのままにして、Android だけをモバイル回線やスマホのテザリングなど別のネットワークに切り替えます。 |

## Tailcat アドレスを登録する

**LAN でペアリング済みの場合**は、作業マシンで
`tsumugi remote tailcat` を起動します。Android の画面上部のマシン名から
**Edit …** を開き、表示された Tailcat アドレスを
**Add or update Tailcat address** に貼り付けて **Save** を押します。

**初回ペアリングの場合**は、作業マシンで `tsumugi remote tailcat --pair`
を起動します。Android で **Enter address or Tailcat** を選び、表示された
Tailcat アドレスを貼り付けます。Android に表示されたペアリングコードを
作業マシンの端末に入力します。

Tailcat アドレスと、それを表す QR コードには接続用の秘密が含まれます。
自分の端末への入力に使い、チャットやスクリーンショットでの共有は避けてください。

[Android アプリ](android.md) ／ [Android アプリの仕様](../spec/android.md) ／ [リモート接続の仕様](../spec/remote-execution.md#paired-work-machines)
