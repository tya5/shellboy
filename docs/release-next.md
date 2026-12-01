# Shellboy Core next release

Draft. The main sections describe changes on Core main since v0.20.0. The pending items are not yet part of the release.

## Terminal UI and startup

- **See the last recorded owner when startup is refused (#513):** If the owner lock is busy, `serve` refuses startup with `details.reason: "owner_lock_held"`. When it can read a valid startup record, the error includes `details.last_recorded_owner` (`pid`, `command`, `core_version`, `started_at`). The TUI can show the same information at its existing attach deadline if the observation has already completed. The record does not prove which process currently holds the lock or whether the recorded process is still running.
- **Know what to expect when opening the TUI (#515):** The guides explain that a newly opened TUI can attach to an already-ready owner on the same data directory. That is not reconnection after owner loss. Startup checks whether it can attach and whether the lock is free; it does not verify process absence. The startup failure heading is localized, but the reason, path labels, and next step are in English.

## Interface changes

- **List artifacts across all Threads (#516, IPC 72):** Omit `--thread` from `shellboy artifact list` (or `thread_id` from `artifact.list`) to list this owner's artifacts directly. Results are newest-created first, with ties ordered by ascending artifact ID, independent of Thread activity. Use `--scheme SCHEME` to filter by the latest URI scheme and follow `next_cursor` with the same scope and scheme. Owner-wide rows identify their owning Thread with `thread_id` and do not add `owner_title`; the Thread-scoped form is unchanged.
- **Notice when a foreground Shell is moved to the background (#517, IPC 73):** `events.wait` can return `shell_placement_changes` with the Thread ID, execution ID, and sequence for a successful explicit release to background. Use `shellboy shell get --execution ID` to read that execution. These hints carry no Shell state, follow the existing Thread filter and cursor, and are not replayed on baseline, timeout, or resync.
- **Read the target outcome from a Shell completion wait (#518, IPC 74):** A `shell_ended` match includes the target's `state`, `exit_code` (when available), and `output_complete` in `result.snapshot.conditions`. It also carries `output_tail` or `output_tail_unavailable` (`output_expired` or `wait_budget_exhausted`). If the target was observed still live, the snapshot carries `notice: "wait ended, target still running"`. The wait command's exit is not the target's exit, and ending the wait does not stop the target.
- **Filter received asks by reply state (#520, IPC 75):** `message list --reply-state` selects received asks by reply state and returns the saved state and reply node ID, when present, as `message get` does. `--awaiting` keeps its existing behavior.
- **Identify received asks after a reply (#522, IPC 76; breaking):** Fresh History reads identify received asks even when the reply is in another Thread. History no longer returns `provenance.message.reply_state` or `provenance.message.reply_node_id`. To read the current reply state and reply node, run `shellboy message get --message ID` using the History row’s `node_id` as `ID`.
- **Read retained output when a Shell result is omitted (#519):** Fresh model-facing Shell results omitted for size show a bounded head and tail and give the exact `shellboy shell read` command with a continuation cursor. Newly compacted placeholders show no excerpt and give a read command without a cursor. Read the saved output instead of rerunning the command.

## Pending

- **Pending (#524), guides only:** Clarify how the target Shell ID in get/read/wait results differs from the ID of the shell that ran the observation command. No wire change.

## Upgrade notes

Back up the full data directory. Request shutdown with `shellboy shutdown --data-dir DIR` and [confirm the old owner process has exited](guides/cli-reference.md#terminal-free-owner-startup-5) before updating the owner and IPC clients together. The shutdown acknowledgement is not proof of exit. The landed changes above reach IPC 76 and owner database schema 82; the final numbers depend on what lands before release. Regenerate client types with `shellboy protocol schema` from the release you use.

## Verification

See the [acceptance record](validation/acceptance.md). Exact release-candidate verification has not been performed for this draft; hosted checks are separate from installed, real-data, and real-device verification.

## 日本語

下書きです。本文は v0.20.0 以降に Core の main に入った変更を説明します。保留項目はリリースに含まれることがまだ確定していません。

### ターミナル UI と起動

- **起動が拒否されたときに、最後に記録されたオーナーを確認する（#513）：** オーナーロックが使用中の場合、`serve` は `details.reason: "owner_lock_held"` で起動を拒否します。有効な起動記録を読めた場合は、`details.last_recorded_owner` に `pid`、`command`、`core_version`、`started_at` を返すことがあります。TUI では、既存の接続期限までに読み取りが完了した場合に同じ情報を表示できます。記録は、現在どのプロセスがロックを保持しているか、そのプロセスが動作中かを示すものではありません。
- **TUI を開くときの動作を確認する（#515）：** 新しく開いた TUI は、同じデータディレクトリですでに準備ができているオーナーに接続できます。オーナーを失った既存の TUI の再接続とは別です。起動時に確認するのは接続できるか、ロックが空いているかで、プロセスが存在しないことは確認しません。起動失敗時の見出しは表示言語に従いますが、理由、パスのラベル、次の手順は英語です。

### インターフェース

- **すべての Thread の成果物を一覧する（#516、IPC 72）：** `shellboy artifact list` の `--thread`（`artifact.list` の `thread_id`）を省略すると、そのオーナーの成果物を直接一覧できます。Thread の活動とは無関係に作成日時の新しい順で、同時刻なら成果物 ID の昇順です。`--scheme SCHEME` は最新版の URI のスキームで絞ります。続きは同じ範囲とスキームで `next_cursor` を使います。オーナー全体の各行には `thread_id` があり、`owner_title` は追加されません。Thread 指定時の動作は変わりません。
- **フォアグラウンドの Shell がバックグラウンドに移ったことを知る（#517、IPC 73）：** 明示的なバックグラウンド化に成功すると、`events.wait` は `shell_placement_changes` に Thread ID、実行 ID、シーケンス番号を返すことがあります。保存された実行状態は `shellboy shell get --execution ID` で読み取ります。通知には Shell の状態が含まれず、既存の Thread 条件とカーソルに従います。初回の基準取得、タイムアウト、再同期では過去の通知を再送しません。
- **Shell 完了待機の結果で対象の実行結果を読む（#518、IPC 74）：** `shell_ended` が成立すると、`result.snapshot.conditions` に対象の `state`、取得できる場合は `exit_code`、および `output_complete` が含まれます。さらに `output_tail`、または `output_tail_unavailable`（`output_expired` か `wait_budget_exhausted`）を返します。対象がまだ動作中だと確認できた場合は `notice: "wait ended, target still running"` を返します。待機コマンドの終了は対象の終了を示さず、待機の終了で対象を停止しません。
- **受信した依頼を返信状態で絞る（#520、IPC 75）：** `message list --reply-state` で受信した依頼を返信状態で絞り、`message get` と同じ保存済みの状態と、該当する場合は返信ノード ID を返します。`--awaiting` の動作は変わりません。
- **返信後も受信した依頼を識別する（#522、IPC 76、互換性に影響する変更）：** 返信が別の Thread に保存されていても、履歴を新しく読み込んだときに受信した依頼を識別できます。履歴から `provenance.message.reply_state` と `provenance.message.reply_node_id` が削除されます。現在の返信状態と返信ノードを読み取るには、履歴行の `node_id` を `ID` として `shellboy message get --message ID` を実行してください。
- **省略された Shell 結果の保存済み出力を読む（#519）：** 新しい Shell 結果がサイズ上限で省略された場合、モデルには上限付きの出力の先頭と末尾、および続きのカーソルを指定した `shellboy shell read` コマンドが表示されます。新たに圧縮された履歴の代替表示には抜粋がなく、カーソルなしの読み取りコマンドが表示されます。コマンドを再実行せず、保存済みの出力を読み取ってください。

### 保留

- **保留（#524）、ガイドのみ：** get/read/wait の結果が示す対象 Shell の ID と、観測コマンドを実行した Shell の ID の違いを明記します。通信形式は変更しません。

### アップグレードと検証

データディレクトリ全体をバックアップしてください。`shellboy shutdown --data-dir DIR` で終了を要求し、[旧オーナーのプロセスが終了したことを確認](guides/cli-reference.md#terminal-free-owner-startup-5)してから、オーナーと IPC クライアントを一緒に更新します。応答は終了を保証しません。本文の変更が入った時点では IPC 76、オーナー DB スキーマ 82 です。最終番号はリリースまでに入る変更によって決まります。使うリリースの `shellboy protocol schema` でクライアントの型を再生成してください。

[検証記録](validation/acceptance.md)を参照してください。この下書きに対応するリリース候補の検証は未実施です。ホスト上の CI と、インストール、実データ、実端末での検証は区別します。
