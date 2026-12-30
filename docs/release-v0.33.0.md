# Shellboy Core v0.33.0

Changes since the v0.32.0 tag. This release makes replies and agent recovery easier to follow, and fixes delays when starting a Turn in a long conversation.

## 日本語

### 気づく変更

- 依頼先のスレッドで手動の再試行が必要になると、返信を待つエージェントに通知が届きます。中断後に次のターンへ引き継いだメッセージも再試行できます。履歴を読むクライアントは、どのスレッドが復旧を待っていたかを表示できます。通知はその時点の記録です。現在の状態はスレッドや依頼で確認してください。
- 依頼を実際に受け取ったランから返信できます。ランを再開しても、取り消した依頼は再び届きません。受け取った依頼に回答しないままランが終了すると、その依頼は未回答のまま閉じられます。
- 受け付けられた回答は取り消せません。訂正は別のメッセージで送ってください。処理中のターンにすでに渡された入力も、取り消せたとは表示しません。
- 同じランをもう一度停止しても、その後に予約した無関係な履歴の圧縮や編集は取り消されません。
- 長い会話で新しいターンを始めるときに、以前の設定を探すためにほかのスレッドまで待たされる問題を修正しました。
- 外部エージェントにプロンプトを渡す前に起動に失敗した場合、対応するエージェントから報告があれば、どの段階で何が起きたかを確認できます。
- 外部エージェントのバックグラウンド作業が残っているときにモデルを変更しても、その作業の続きが再試行待ちに取り残されなくなりました。接続先や作業ディレクトリの変更によって作業が終了した場合は、通知で分かります。
- `config check` が成功すると、使っている設定で起動する方法を案内します。ガイドとインストーラーには、キーが不要な接続先の設定方法、保存済みの会話の開き方、更新とアンインストールの手順を明記しました。

### 変わる契約

- **ネイティブ IPC は 142 から 147 になります。** オーナー、CLI、エージェントのハンドラー、ネイティブクライアントは一緒に更新してください。版が一致しないと `protocol_mismatch` で拒否されます。143〜146 は未公開の途中の版です。
- 147 では、エージェントの起動失敗 `start_failed`、設定変更でバックグラウンド作業が終了したことを示す `agent_background_ended`、受け付け済み回答を取り消せないことを示す `already_answered`、および復旧待ちの通知と履歴の `reply_recovery_wait` を扱えます。
- **CLI 契約は 2 のままです。設定項目と既定値も変わりません。**
- **オーナー DB スキーマは 106 から 108 になります。** 起動時に移行します。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。`serve` のないオーナーは、そのプロセスを終了してください。移行後のデータベースは旧版では使えません。旧版に戻すときは、更新前のバックアップを復元してください。

## English

### What you will notice

- An agent waiting for a reply is told when the Thread handling its request needs a manual retry. Messages carried into the next Turn after an interruption can still be retried. History clients can show which Thread was waiting for recovery. The notice records what happened at the time; check the Thread or request for its current state.
- The Run that actually takes a request can answer it. Cancelled requests are not delivered again after a Run resumes. If a Run takes a request and ends without answering, the request closes unanswered.
- An accepted answer cannot be cancelled. Send a correction instead. Core also no longer reports that it cancelled input already assigned to the active Turn.
- Stopping the same Run again no longer cancels unrelated conversation compaction or edits queued after it.
- Starting a Turn in a long conversation no longer makes other Threads wait while Core looks up earlier settings.
- If a supported external agent fails to start before it receives the prompt, you can see which step failed and why.
- Changing the model while an external agent has background work no longer strands its follow-up waiting for a retry. If changing the connection or working directory ends that work, Core tells you.
- A successful `config check` shows how to start Core with the settings you checked. The guides and installers clarify setup for endpoints without a key, how to reopen saved conversations, and how to upgrade or uninstall.

### Contracts that change

- **Native IPC moves from 142 to 147.** Update the owner, CLI, agent handlers, and native clients together. Versions must match exactly or the connection is refused with `protocol_mismatch`. Numbers 143–146 were unreleased intermediate versions.
- IPC 147 includes `start_failed` for agent startup failures, `agent_background_ended` when a settings change ends background work, `already_answered` for attempts to cancel an accepted answer, and the `reply_recovery_wait` notice and History descriptor.
- **The CLI contract stays at 2. Configuration keys and defaults are unchanged.**
- **The owner database schema moves from 106 to 108**, migrated at startup.

### Before you upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has exited, and back up the whole data directory and any configuration kept elsewhere. For an owner without a serve loop, close its process instead. The old version cannot use a migrated database; to go back, restore the backup made before the upgrade.
