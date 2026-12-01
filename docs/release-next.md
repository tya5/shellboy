# Shellboy Core next release

Draft. The main sections describe changes on Core main since v0.20.0. The pending items are not yet part of the release.

## Terminal UI and startup

- **See the last recorded owner when startup is refused (#513):** If the owner lock is busy and a valid startup record is available, `serve` can show the recorded PID, command, Core version, and start time. The TUI can show the same information at its existing attach deadline if the observation has already completed. The record does not prove which process currently holds the lock or whether the recorded process is still running.
- **Know what to expect when opening the TUI (#515):** The guides explain that a newly opened TUI can attach to an already-ready owner on the same data directory. That is not reconnection after owner loss. Startup checks whether it can attach and whether the lock is free; it does not verify process absence. The startup failure heading is localized, but the reason, path labels, and next step are in English.

## Interface changes

- **List artifacts across all Threads (#516, IPC 72):** Omit `--thread` from `shellboy artifact list` (or `thread_id` from `artifact.list`) to list this owner's artifacts directly. Results are newest-created first, with ties ordered by artifact ID, independent of Thread activity. Follow the returned cursor with the same scheme filter. Rows still identify their owning Thread; the Thread-scoped form is unchanged.
- **Notice when a foreground Shell is moved to the background (#517, IPC 73):** `events.wait` can return `shell_placement_changes` with the Thread ID, execution ID, and sequence for a successful explicit release to background. Use `shell.get` to read the saved state of that execution. The hint does not carry Shell state, and resync does not replay old hints.

## Pending

- **Pending (#518):** Shell-completion waits report the target's final state, exit code when available, and a bounded output tail. A wait that ends before the condition settles distinguishes its own end from target completion.
- **Pending (#519):** Fresh model-facing Shell results omitted for size show a bounded head and tail and give the exact `shellboy shell read` command with a continuation cursor. Newly compacted placeholders show no excerpt and give a read command without a cursor. Read the saved output instead of rerunning the command.
- **Pending (#520):** `message list --reply-state` selects received asks by reply state and returns the saved state and reply node ID, when present, as `message get` does. `--awaiting` keeps its existing behavior.
- **Pending (#522), breaking:** Fresh History reads identify received asks even when the reply is in another Thread. History no longer returns `provenance.message.reply_state` or `provenance.message.reply_node_id`. To read the current reply state and reply node, run `shellboy message get --message ID` using the History row’s `node_id` as `ID`.

## Upgrade notes

Back up the full data directory. Request shutdown with `shellboy shutdown --data-dir DIR` and [confirm the old owner process has exited](guides/cli-reference.md#terminal-free-owner-startup-5) before updating the owner and IPC clients together. The shutdown acknowledgement is not proof of exit. The landed changes above reach IPC 73 and owner database schema 81; the final numbers depend on what lands before release. Regenerate client types with `shellboy protocol schema` from the release you use.

## Verification

See the [acceptance record](validation/acceptance.md). Exact release-candidate verification has not been performed for this draft; hosted checks are separate from installed, real-data, and real-device verification.

## 日本語

下書きです。本文は v0.20.0 以降に Core の main に入った変更を説明します。保留項目はリリースに含まれることがまだ確定していません。

### ターミナル UI と起動

- **起動が拒否されたときに、最後に記録されたオーナーを確認する（#513）：** オーナーロックが使用中で、有効な起動記録を読めた場合、`serve` は記録された PID、コマンド、Core のバージョン、起動時刻を表示できます。TUI では、既存の接続期限までに読み取りが完了した場合に同じ情報を表示できます。記録は、現在どのプロセスがロックを保持しているか、そのプロセスが動作中かを示すものではありません。
- **TUI を開くときの動作を確認する（#515）：** 新しく開いた TUI は、同じデータディレクトリですでに準備ができているオーナーに接続できます。オーナーを失った既存の TUI の再接続とは別です。起動時に確認するのは接続できるか、ロックが空いているかで、プロセスが存在しないことは確認しません。起動失敗時の見出しは表示言語に従いますが、理由、パスのラベル、次の手順は英語です。

### インターフェース

- **すべての Thread の成果物を一覧する（#516、IPC 72）：** `shellboy artifact list` の `--thread`（`artifact.list` の `thread_id`）を省略すると、そのオーナーの成果物を直接一覧できます。Thread の活動とは無関係に作成日時の新しい順で、同時刻なら成果物 ID の昇順です。続きは同じスキーム条件で返されたカーソルを使います。各行は所有 Thread を示し、Thread 指定時の動作は変わりません。
- **フォアグラウンドの Shell がバックグラウンドに移ったことを知る（#517、IPC 73）：** 明示的なバックグラウンド化に成功すると、`events.wait` は `shell_placement_changes` に Thread ID、実行 ID、シーケンス番号を返すことがあります。保存された実行状態は `shell.get` で読み取ります。通知に Shell の状態は含まれず、再同期でも過去の通知は再送されません。

### 保留

- **保留（#518）：** Shell の完了条件を待つ結果で、実行の最終状態、取得できる場合は終了コード、上限付きの出力末尾を確認できます。条件が成立する前に待機が終わった場合は、待機の終了と実行の完了を区別します。
- **保留（#519）：** 新しい Shell 結果がサイズ上限で省略された場合、モデルには上限付きの出力の先頭と末尾、および続きのカーソルを指定した `shellboy shell read` コマンドが表示されます。新たに圧縮された履歴の代替表示には抜粋がなく、カーソルなしの読み取りコマンドが表示されます。コマンドを再実行せず、保存済みの出力を読み取ってください。
- **保留（#520）：** `message list --reply-state` で受信した依頼を返信状態で絞り、`message get` と同じ保存済みの状態と、該当する場合は返信ノード ID を返します。`--awaiting` の動作は変わりません。
- **保留（#522）、互換性に影響する変更：** 返信が別の Thread に保存されていても、履歴を新しく読み込んだときに受信した依頼を識別できます。履歴から `provenance.message.reply_state` と `provenance.message.reply_node_id` が削除されます。現在の返信状態と返信ノードを読み取るには、履歴行の `node_id` を `ID` として `shellboy message get --message ID` を実行してください。

### アップグレードと検証

データディレクトリ全体をバックアップしてください。`shellboy shutdown --data-dir DIR` で終了を要求し、[旧オーナーのプロセスが終了したことを確認](guides/cli-reference.md#terminal-free-owner-startup-5)してから、オーナーと IPC クライアントを一緒に更新します。応答は終了を保証しません。本文の変更が入った時点では IPC 73、オーナー DB スキーマ 81 です。最終番号はリリースまでに入る変更によって決まります。使うリリースの `shellboy protocol schema` でクライアントの型を再生成してください。

[検証記録](validation/acceptance.md)を参照してください。この下書きに対応するリリース候補の検証は未実施です。ホスト上の CI と、インストール、実データ、実端末での検証は区別します。
