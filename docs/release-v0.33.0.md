# Shellboy Core v0.33.0

Changes since the v0.32.0 tag. This release makes replies and agent recovery easier to follow, and fixes delays when starting a Turn in a long conversation.

## 日本語

### 気づく変更

- 依頼先のスレッドで作業を手動で再試行する必要があると、返信を待つエージェントに通知が届きます。依頼先の作業を再試行してください。返信を待つエージェントは依頼を送り直さないでください。中断時に引き継いだメッセージも再試行に含まれます。履歴には通知時点の状態が残ります。現在の状態はスレッドや依頼で確認してください。
- 依頼を実際に受け取ったランから返信できます。返信せずにランが終了すると、通常は未回答として依頼が閉じます。ただし、エージェントが自分の追加質問への回答を待っている間は、元の依頼は開いたままです。
- 受け付けられた回答は取り消せません。訂正は別のメッセージで送ってください。依頼の取り消しで返信の必要はなくなりますが、処理中のターンに割り当て済みの入力は消えません。
- 停止処理中にもう一度停止を要求すると、その要求より前に予約した履歴の圧縮や編集は取り消されます。その要求より後に予約したものは取り消されません。
- 長い会話で新しいターンを始めるときに、以前の設定を探すためにほかのスレッドまで待たされる問題を修正しました。
- 外部エージェントにプロンプトを渡す前に起動に失敗した場合、対応するエージェントから報告があれば、どの段階で何が起きたかを確認できます。
- 外部エージェントのバックグラウンド作業が残っているときにモデルを変更しても、その作業の続きが再試行待ちに取り残されなくなりました。接続先や作業ディレクトリの変更で作業が終了した場合は、そのスレッドで次のターンを処理するときに履歴に通知が表示されます。
- `config check` が成功すると、使っている設定で起動する方法を案内します。インストーラーはキーが不要な接続先の設定と更新を案内します。保存済みの会話の開き方とアンインストールの手順はガイドにあります。

### 変わる契約

- **ネイティブ IPC は 142 から 147 になります。** オーナー、CLI、エージェントのハンドラー、ネイティブクライアントは、IPC の版が一致するように更新してください。一致しないと `protocol_mismatch` で拒否されます。143〜146 は未公開の途中の版です。
- 147 では、エージェントの起動失敗 `start_failed`、設定変更でバックグラウンド作業が終了したことを示す `agent_background_ended`、受け付け済み回答を取り消せないことを示す `already_answered`、および復旧待ちの通知と履歴の `reply_recovery_wait` を扱えます。
- **CLI 契約は 2 のままです。設定項目と既定値も変わりません。**
- **オーナー DB スキーマは 106 から 108 になります。** 起動時に移行します。

### 更新する前に

TUI は `/quit` で閉じます。`serve` で起動した Core は、旧版の `shellboy` で `shutdown --data-dir "DIR"` を実行します。`DIR` には対象データディレクトリの絶対パスを指定してください。`accepted` は受付を示すだけです。[停止ガイド](https://github.com/tya5/shellboy/blob/v0.33.0/docs/guides/user-guide.ja.md#core-を停止して終了を確認する)に従って Core の終了を確認し、データディレクトリ全体と別の場所にある設定をバックアップしてください。旧版に戻す場合は、起動前に更新前のバックアップを復元してください。

## English

### What you will notice

- A waiting agent is notified when work in the Thread handling its request needs a manual retry. Retry that work, including messages carried forward after an interruption; the waiting agent should not resend its request. History records which Thread needed recovery at the time. Check the Thread or request for its current state.
- The Run that actually takes a request can answer it. If the Run ends without replying, the request normally closes unanswered. If the agent is still waiting for an answer to its own follow-up, the original request stays open.
- An accepted answer cannot be cancelled. Send a correction instead. Cancelling a request ends the duty to reply but does not erase input already assigned to the active Turn.
- If you Stop a Run again while it is still stopping, that Stop cancels conversation compaction or edits queued before it, not work queued after it.
- Starting a Turn in a long conversation no longer makes other Threads wait while Core looks up earlier settings.
- If an external agent reports a startup failure before it received the prompt, Core shows the reported step and reason.
- Changing the model while an external agent has background work no longer strands its follow-up waiting for a retry. If changing the connection or working directory ends that work, a notice appears in History when Core processes the next Turn in that Thread.
- A successful `config check` shows how to start Core with the settings you checked. The installers explain keyless setup and upgrades. The guides explain how to reopen saved conversations and uninstall.

### Contracts that change

- **Native IPC moves from 142 to 147.** Update the owner, CLI, agent handlers, and native clients so their IPC versions match. A mismatch is refused with `protocol_mismatch`. Numbers 143–146 were unreleased intermediate versions.
- IPC 147 includes `start_failed` for agent startup failures, `agent_background_ended` when a settings change ends background work, `already_answered` for attempts to cancel an accepted answer, and the `reply_recovery_wait` notice and History descriptor.
- **The CLI contract stays at 2. Configuration keys and defaults are unchanged.**
- **The owner database schema moves from 106 to 108**, migrated at startup.

### Before you upgrade

Quit the TUI with `/quit`. If Core was started with `serve`, run `shutdown --data-dir "DIR"` with the old `shellboy` binary, using the full path to its data directory. `accepted` only acknowledges the request. Follow the [stop guide](https://github.com/tya5/shellboy/blob/v0.33.0/docs/guides/user-guide.md#stop-core-and-confirm-it-exited) to confirm Core has exited, then back up the entire data directory and any configuration stored elsewhere. Before running the old version again, restore the pre-upgrade backup.
