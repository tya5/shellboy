# Shellboy Core v0.21.0

## Terminal UI and startup

- **See the last recorded owner when startup is refused (#513):** If the owner lock is busy, `serve` refuses startup with `details.reason: "owner_lock_held"`. When it can read a valid startup record, the error includes `details.last_recorded_owner` (`pid`, `command`, `core_version`, `started_at`). The TUI can show the same information at its existing attach deadline if the observation has already completed. The record does not prove which process currently holds the lock or whether the recorded process is still running.
- **Know what to expect when opening the TUI (#515):** The guides explain that a newly opened TUI can attach to an already-ready owner on the same data directory. That is not reconnection after owner loss. Startup checks whether it can attach and whether the lock is free; it does not verify process absence. The startup failure heading is localized, but the reason, path labels, and next step are in English.

- **See recovery options in the TUI (#527):** The recovery banner shows the saved reason and applicable actions: Retry when admitted by Core, Stop, and change model. Sending new text from a Thread waiting for recovery continues the recovering Turn rather than silently holding the message.

## Interface changes

- **List artifacts across all Threads (#516, IPC 72):** Omit `--thread` from `shellboy artifact list` (or `thread_id` from `artifact.list`) to list this owner's artifacts directly. Results are newest-created first, with ties ordered by ascending artifact ID, independent of Thread activity. Use `--scheme SCHEME` to filter by the latest URI scheme and follow `next_cursor` with the same scope and scheme. Owner-wide rows identify their owning Thread with `thread_id` and do not add `owner_title`; the Thread-scoped form is unchanged.
- **Notice when a foreground Shell is moved to the background (#517, IPC 73):** `events.wait` can return `shell_placement_changes` with the Thread ID, execution ID, and sequence for a successful explicit release to background. Use `shellboy shell get --execution ID` to read that execution. These hints carry no Shell state, follow the existing Thread filter and cursor, and are not replayed on baseline, timeout, or resync.
- **Read the target outcome from a Shell completion wait (#518, IPC 74):** A `shell_ended` match includes the target's `state`, `exit_code` (when available), and `output_complete` in `result.snapshot.conditions`. It also carries `output_tail` or `output_tail_unavailable` (`output_expired` or `wait_budget_exhausted`). If the target was observed still live, the snapshot carries `notice: "wait ended, target still running"`. The wait command's exit is not the target's exit, and ending the wait does not stop the target.
- **Filter received asks by reply state (#520, IPC 75):** `message list --reply-state` selects received asks by reply state and returns the saved `reply` object, including its node ID when replied, as `message get` does. Terminal states require a Thread or named inbox. `--awaiting` keeps its existing behavior.
- **Identify received asks after a reply (#522, IPC 76; breaking):** Fresh History reads identify received asks even when the reply is in another Thread. History no longer returns `provenance.message.reply_state` or `provenance.message.reply_node_id`. To read the current reply state and reply node, run `shellboy message get --message ID` using the History row’s `node_id` as `ID`.
- **Read retained output when a Shell result is omitted (#519):** Fresh model-facing Shell results omitted for size show a bounded head and tail and give the exact `shellboy shell read` command with a continuation cursor. Newly compacted placeholders show no excerpt and give a read command without a cursor. Read the saved output instead of rerunning the command.

- **Register attachment paths atomically (#525, IPC 77; breaking):** Repeat `--path` with one `--kind` to add several paths as one source. If any path fails validation, no references are registered. A file above the existing per-file limit returns `input_limit` with `actual_bytes` and `limit_bytes`. The wire accepts a nonempty `paths` array instead of `path` and returns an array of attachment records. One `--path` and `attach PATH` still work; draft and send-time omission behavior are unchanged.
- **Continue saved Threads after switching to a Messages model (#526):** Replay sends representable PDF and UTF-8 text documents and uses short placeholders for historical files or images that Messages cannot represent. Invalid saved function arguments become an empty object in the outgoing request while preserving the tool pair; the tool is not re-executed. Saved History and attachment registrations are unchanged, and Responses replay is unchanged.
- **Page direct children (#529, IPC 78):** `thread list --parent THREAD_ID` lists direct children in creation order. The cursor belongs to that parent and the same filters. Unknown or deleted parents return `thread_not_found`; combining `--parent` with updated order or `--cwd` returns `invalid_argument`. Each item has `has_children`, which reflects non-deleted direct children under the requested archive mode, independently of other filters.

## Guides and test reliability

- **Preflight before a Git push or Thread tool call (#521):** The Agent Guide adds three patterns: check the expected worktree and branch, update a task branch onto `main` using the exact inspected lease SHA, and check for required Thread tools before relying on them.
- **Distinguish the observed Shell from the observing command (#524):** The guides distinguish the target execution ID in get/read/wait results from the execution ID of the Shell that ran the observation command. No wire change.
- **Isolate the detached-lock test (#528):** The CI fixture checks that a detached child does not retain the caller's lock and that its guard reaps the child, in a separate test process. No runtime behavior change.

## Upgrade notes

Back up the full data directory. Request shutdown with `shellboy shutdown --data-dir DIR` and [confirm the old owner process has exited](guides/cli-reference.md#terminal-free-owner-startup-5) before updating the owner and IPC clients together. The shutdown acknowledgement is not proof of exit. This release uses IPC 78 and owner database schema 83. Regenerate client types with `shellboy protocol schema` from the release you use.

## Verification

See the [acceptance record](validation/acceptance.md#core-v0210-release-readiness) for exact-candidate evidence. Hosted checks are recorded separately from installed-binary, real-data, and real-device verification.

## 日本語

### ターミナル UI と起動

- **起動が拒否されたときに、最後に記録されたオーナーを確認する（#513）：** オーナーロックが使用中の場合、`serve` は `details.reason: "owner_lock_held"` で起動を拒否します。有効な起動記録を読めた場合は、`details.last_recorded_owner` に `pid`、`command`、`core_version`、`started_at` を返すことがあります。TUI では、既存の接続期限までに読み取りが完了した場合に同じ情報を表示できます。記録は、現在どのプロセスがロックを保持しているか、そのプロセスが動作中かを示すものではありません。
- **TUI を開くときの動作を確認する（#515）：** 新しく開いた TUI は、同じデータディレクトリですでに準備ができているオーナーに接続できます。オーナーを失った既存の TUI の再接続とは別です。起動時に確認するのは接続できるか、ロックが空いているかで、プロセスが存在しないことは確認しません。起動失敗時の見出しは表示言語に従いますが、理由、パスのラベル、次の手順は英語です。

- **TUI で復旧時に選べる操作を確認する（#527）：** 復旧バナーに保存済みの理由と、実行可能な操作を表示します。Core が許可する場合は再試行でき、停止やモデル変更も選べます。復旧待ちの Thread で新しいテキストを送ると、メッセージを保留せず復旧中の Turn を続行します。

### インターフェース

- **すべての Thread の成果物を一覧する（#516、IPC 72）：** `shellboy artifact list` の `--thread`（`artifact.list` の `thread_id`）を省略すると、そのオーナーの成果物を直接一覧できます。Thread の活動とは無関係に作成日時の新しい順で、同時刻なら成果物 ID の昇順です。`--scheme SCHEME` は最新版の URI のスキームで絞ります。続きは同じ範囲とスキームで `next_cursor` を使います。オーナー全体の各行には `thread_id` があり、`owner_title` は追加されません。Thread 指定時の動作は変わりません。
- **フォアグラウンドの Shell がバックグラウンドに移ったことを知る（#517、IPC 73）：** 明示的なバックグラウンド化に成功すると、`events.wait` は `shell_placement_changes` に Thread ID、実行 ID、シーケンス番号を返すことがあります。保存された実行状態は `shellboy shell get --execution ID` で読み取ります。通知には Shell の状態が含まれず、既存の Thread 条件とカーソルに従います。初回の基準取得、タイムアウト、再同期では過去の通知を再送しません。
- **Shell 完了待機の結果で対象の実行結果を読む（#518、IPC 74）：** `shell_ended` が成立すると、`result.snapshot.conditions` に対象の `state`、取得できる場合は `exit_code`、および `output_complete` が含まれます。さらに `output_tail`、または `output_tail_unavailable`（`output_expired` か `wait_budget_exhausted`）を返します。対象がまだ動作中だと確認できた場合は `notice: "wait ended, target still running"` を返します。待機コマンドの終了は対象の終了を示さず、待機の終了で対象を停止しません。
- **受信した依頼を返信状態で絞る（#520、IPC 75）：** `message list --reply-state` で受信した依頼を返信状態で絞り、`message get` と同じ保存済みの `reply` を返し、返信済みの場合はそのノード ID も含みます。終端状態を選ぶ場合は Thread または名前付き受信箱の指定が必要です。`--awaiting` の動作は変わりません。
- **返信後も受信した依頼を識別する（#522、IPC 76、互換性に影響する変更）：** 返信が別の Thread に保存されていても、履歴を新しく読み込んだときに受信した依頼を識別できます。履歴から `provenance.message.reply_state` と `provenance.message.reply_node_id` が削除されます。現在の返信状態と返信ノードを読み取るには、履歴行の `node_id` を `ID` として `shellboy message get --message ID` を実行してください。
- **省略された Shell 結果の保存済み出力を読む（#519）：** 新しい Shell 結果がサイズ上限で省略された場合、モデルには上限付きの出力の先頭と末尾、および続きのカーソルを指定した `shellboy shell read` コマンドが表示されます。新たに圧縮された履歴の代替表示には抜粋がなく、カーソルなしの読み取りコマンドが表示されます。コマンドを再実行せず、保存済みの出力を読み取ってください。

- **複数の添付パスをまとめて登録する（#525、IPC 77、互換性に影響する変更）：** 同じ `--kind` で `--path` を繰り返すと、複数のパスを一つの添付元として登録できます。検証に失敗したパスが一つでもあれば参照は登録されません。既存のファイル単位の上限を超えた場合は、`actual_bytes` と `limit_bytes` を含む `input_limit` を返します。通信形式は `path` から空でない `paths` 配列に変わり、結果は添付情報の配列です。単一の `--path` と `attach PATH` は引き続き使え、下書きと送信時の省略の動作は変わりません。
- **Messages モデルに切り替えたあとも保存済みの Thread を続ける（#526）：** 再送できる PDF と UTF-8 テキストは文書として送り、Messages で表現できない過去のファイルや画像は短い代替表示にします。保存済みの不正な関数引数は、ツール呼び出しと結果の対応を保ったまま送信時に空のオブジェクトにします。ツールは再実行しません。保存済みの履歴と添付登録、Responses の再送は変わりません。
- **直接の子 Thread をページ単位で取得する（#529、IPC 78）：** `thread list --parent THREAD_ID` は直接の子を作成日時順に一覧します。続きには同じ親とフィルターが必要です。親が不明または削除済みなら `thread_not_found`、更新順や `--cwd` との併用は `invalid_argument` を返します。各行の `has_children` は、指定したアーカイブ条件で表示できる削除されていない直接の子があるかを示します。他のフィルターはこの値に影響しません。

### ガイドとテストの信頼性

- **Git の push や Thread ツールの実行前に確認する（#521）：** Agent Guide に三つの手順を追加しました。作業ツリーとブランチを確認する手順、確認したコミットの SHA を push のリースに使って作業ブランチを `main` の上に更新する手順、必要な Thread ツールが使えるかを確認する手順です。
- **観測対象の Shell と観測コマンドを区別する（#524）：** get/read/wait の結果にある対象の実行 ID と、観測コマンドを動かした Shell の実行 ID の違いをガイドに明記しました。通信形式は変わりません。
- **デタッチ時のロックをテストするプロセスを分離する（#528）：** デタッチした子が呼び出し元のロックを保持せず、ガードが子の終了を回収することを、CI では独立したプロセスで検証します。実行時の動作は変わりません。

### アップグレードと検証

データディレクトリ全体をバックアップしてください。`shellboy shutdown --data-dir DIR` で終了を要求し、[旧オーナーのプロセスが終了したことを確認](guides/cli-reference.md#terminal-free-owner-startup-5)してから、オーナーと IPC クライアントを一緒に更新します。応答は終了を保証しません。このリリースは IPC 78、オーナー DB スキーマ 83 を使用します。使うリリースの `shellboy protocol schema` でクライアントの型を再生成してください。

対象コミットの結果は[検証記録](validation/acceptance.md#core-v0210-release-readiness)を参照してください。ホスト上の CI と、インストール済みバイナリ、実データ、実端末の検証は別々に記録します。
