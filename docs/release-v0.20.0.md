# Shellboy Core v0.20.0

The changes below describe the intended Core release. This review revision is untagged and does not yet contain #512.

## Terminal UI

- **See why the owner did not start (#512):** Startup diagnostics report the observed lock refusal, child exit (with status when available), or a child still running without readiness, plus the selected data directory, owner log path, and one next step. On a contended attach deadline the TUI reports that no owner answered and preserves any observed child exit. Explicit `serve` refuses immediately on lock contention without claiming it probed the owner.

- **Keep Threads where you can find them (#490):** The Thread list and Watch show newest-created Threads first. New activity no longer moves an existing row in creation order. For recent activity first, use `thread list --order updated` or set `order: updated` in IPC.
- **Quit cleanly when the terminal closes:** If the terminal disconnects during the final screen cleanup after a termination signal, the TUI no longer turns that disconnect into a failed exit.

## Interface changes

- **Read the named recipient of an exact message (#514):** `message.get` and `message get --message ID` return `named_recipient` with the admitted name for a named ask, including `human` for the human inbox. It is omitted when the ask has no named recipient. The exact read returns the immutable name alongside the current reply state without a discovery read.
- **See ended Turns in the observed History window (#511):** `history.window` with `include_observation: true` returns `observation.ended_turn_ids` for completed, stopped, or failed Turns represented by its returned rows. The owner reads these facts in the same snapshot as History; the default response is unchanged.

- **Tell a deleted Thread from a missing ID (#488, unit 1):** Exact `thread.list` requests can opt into `include_availability`. With 1–200 distinct IDs and no `root` or `state` filter, the `availability` array reports `available`, `deleted` (a retained deletion record), or `missing` for every ID in request order. Only available Threads have summaries; the exact read has no cursor. Without the option, the response shape is unchanged. This is IPC 63; no existing projection was removed.
- **Know whether it is safe to try a refused operation again (#503):** `storage_limit` with `operation_epoch_rolled` means this request caused the roll and was not applied. An explicit new attempt needs an ID from the current epoch. `operation_expired` with `operation_epoch_stale` means this submission did not run, but without a retained receipt the owner cannot tell whether an earlier submission ran. Check saved state and History before trying again; do not retry automatically.
- **Read grouped usage for the requested period directly (#502).** Hour, day, Thread, and model groups no longer page through older history before the requested start. The existing 31-day limit, UTC period boundaries, and accounting rules remain. When upgrading, restart a grouped read without its old cursor if it returns `cursor_expired`. Keep following `next_cursor` while `more` is true and combine repeated groups across pages. The obsolete `excluded_time_count`, `outside_period_count`, and `unknown_time_compaction_records` fields are removed. Shell exit groups, ungrouped reads, and exact-attempt reads are unchanged. An owner database migration adds the indexes for the new read.
- **Read saved Runs by ID (#488, unit 3):** `run.list(run_ids)` or repeated `run list --run ID` returns found Runs in request order with saved state and owning Thread, without paging or usage collection. Running batches exact Run and Thread reads. Exact Thread rows can include a typed `title_fallback` without changing the title string.
- **Request exact History excerpts (#488, unit 4):** `history.read(node_ids)` accepts `excerpt_chars` (1–4096 Unicode scalars). The source limits are 1 MiB per node and 4 MiB per batch. If either budget prevents an excerpt, an available node stays available and reports `excerpt_truncated: true` without excerpt text. Unavailable nodes omit both excerpt fields.
- **Read saved Turns by exact ID (#488, unit 5).** `turn.list(turn_ids)` or repeated `turn list --turn ID` returns found Turns in request order, with owning Run and Thread IDs, saved state, and the end-message ID and typed recovery error when present. Missing IDs are omitted. `recovery_limited` flags recovery detail omitted by the response budget. The read has no cursor or usage walk; `turn.get` is unchanged.
- **Read Shells by execution ID (#488, unit 6):** `shell.list(execution_ids)` returns found executions in request order without a cursor. Missing IDs are omitted. Do not combine exact selection with discovery filters, a cursor, or a nondefault limit.
- **Count pending deliveries (#488, unit 7):** `message.pending(thread_ids)` or repeated `message pending --thread ID` counts accepted or held deliveries that have not entered the saved Thread path, not reply duties. Missing and deleted Threads are omitted. When `total_exact` is false, `total` is a lower bound, even when it is zero.
- **Bound configured connection names (#504):** The decoded name must be at most 256 UTF-8 bytes. Core rejects oversized names on load and on `config.set`; a rejected edit returns `config_invalid` with `details.written: false`. Rename oversized keys explicitly. Core does not truncate names or rewrite saved history.
- **Find the first active Shell per Run (#488, unit 8):** `shell.list(active_run_ids)` returns at most one starting, running, or stopping Shell per Run, with its last saved output time when known. If a Run has more than 128 active candidates, it appears in `limited_run_ids` instead of returning a guessed Shell. Do not combine this selector with `execution_ids` or discovery options.
- **Resolve Running wait targets with exact reads (#488, unit 9):** Running uses exact Shell, Run, Turn, and Thread reads instead of `ShellWait.target_thread_id`, which is removed. Running keeps the base row if a target is absent or a read is refused. Exact Shell reads include the last saved output timestamp when known.
- **Compose Watch detail from exact reads (#488, unit 10):** Watch reads Thread, active Shell, pending delivery, Turn, and History facts separately. `thread.list` no longer accepts `include_detail` or returns `detail` (`ThreadListDetail`). The reads do not form a single snapshot. Discovery and row-only refresh are unchanged.
- **Bind a Rust IPC call to a selected owner (#510):** The existing `ipc::call_selected` is now public. It refuses before sending if the owner instance no longer matches the selection. If `operation_id` is `None`, it mints an ID from that connection's `Welcome` epoch. No retries or wire changes.

Core's artifact `owner_title` is unchanged.

## Shared knowledge

- **Share and search a knowledge snapshot (#475).** Publish a closed `rag.db` beside its portable source directory and search it read-only alongside your personal store with `rag search --shared NAME=PATH`. Results identify the source store and report incomplete coverage separately. When embedding spaces cannot be matched, hybrid search reports `keyword_only` and semantic search reports `rebuild_needed`; it does not silently use an incompatible index. If the snapshot needs a storage upgrade, the publisher runs `rag init` and republishes it. Review both the database and source files before sharing: the database includes indexed text and may retain earlier revisions. Do not ship credentials, conversation history, personal data, or SQLite sidecars. See the [snapshot publishing guide](guides/rag.md#share-a-knowledge-snapshot).

## Reliability

- **Keep grouped-usage tests independent of the calendar (#503 / #502):** The test still starts its read at a saved node, but now ends it within the fixture's fixed period instead of at the current date. The existing 31-day grouped-period limit did not change.
- **Check that proactive compaction completed before counting requests:** The regression test now identifies the current request by its user message and waits for its saved compaction report. This is a test correction, not a change to when Core compacts.
- **Test-only reliability changes:** The external Thread-list test waits for the initial Threads page and its baseline row before recording page and generation counters and checking external CLI create/delete (#505). A focused owner-command test covers explicit attachment reload without sending or changing the selection (#507). Compact-preview tests no longer depend on unrelated database metadata counts, and frozen-submission failures report the draft selector and returned state (#508). The auto-compaction test verifies the threshold change at the next Run and Turn boundary without relying on provider arrival order; redundant timing- and fixture-dependent assertions were removed (#509). None of these changes alters product behavior.

## Upgrade notes

- **Backup and pairing:** Back up the full data directory before starting a new owner. Request shutdown with `shellboy shutdown --data-dir DIR`, then confirm the old owner process has exited before upgrading. The command reply only confirms acceptance; see [how to verify shutdown](guides/cli-reference.md#terminal-free-owner-startup-5). Upgrade the owner and its IPC clients together, verify the owner's protocol in `Welcome`, and regenerate typed clients with `shellboy protocol schema` from the selected release. Do not replay saved work or reuse cursors against a replacement owner.
- **Landed IPC and schema:** This candidate uses IPC 71 (up from 61 in v0.19.0) and owner database schema 80 (up from 79). [Protocol 62](design/protocol-versions/62.md) changes the default Thread order; [protocol 63](design/protocol-versions/63.md) adds opt-in exact Thread availability; [protocol 64](design/protocol-versions/64.md) distinguishes the two operation-epoch refusals; [protocol 65](design/protocol-versions/65.md) updates grouped usage; [protocol 66](design/protocol-versions/66.md) adds exact Turn summaries; [protocol 67](design/protocol-versions/67.md) adds exact Run summaries, History excerpts, Shell execution reads, and pending delivery counts; [protocol 68](design/protocol-versions/68.md) bounds configured connection names; [protocol 69](design/protocol-versions/69.md) adds active Shell selection and removes the bundled Running and Watch fields as their consumers switch to exact reads. [Protocol 70](design/protocol-versions/70.md) adds ended Turns to observed History windows; [protocol 71](design/protocol-versions/71.md) adds the named recipient to exact message reads.

| Surface | Before | After |
| --- | --- | --- |
| Thread discovery without an explicit order | Updated order | Creation order. Restart without the old cursor, or use explicit `updated` order to continue an otherwise matching updated-order read. |
| Exact Thread lists | The supplied IDs are read in request order | Same order; omit `order` or specify `created`. Explicit `updated` is rejected. Availability is optional. |
| Grouped usage cursors (hour, day, Thread, model) | Cursors issued before protocol 65 | Restart without the old cursor on `cursor_expired`. Shell exit cursors are unchanged. |
| Operation epoch refusal | An expired ID alone did not distinguish the two cases | Check `details.reason` and `details.request_may_have_been_applied` before deciding whether another attempt is safe. |

## Verification

See the [release readiness table](validation/acceptance.md#core-v0200-release-readiness). Results for v0.19.0 and individual task branches do not qualify this candidate. The verification record distinguishes hosted checks from installations, real-host upgrades, live provider use, and real terminals.

## 日本語

以下は Shellboy Core のリリース予定の変更です。このレビュー用のリビジョンにはまだ #512 が含まれておらず、タグも作成していません。

### ターミナルUIとインターフェース

- **オーナーが起動しなかった理由を表示 (#512):** 起動時に確認できたロックの取得拒否、起動したプロセスの終了（取得できた場合は終了ステータス）、または準備ができないままプロセスが稼働していることを表示します。選択されたデータディレクトリ、オーナーログのパス、次に行う操作も示します。ロックが保持されている状態で TUI の接続期限を迎えた場合は、期限までに応答がなかったことを示し、確認済みの終了情報も残します。明示的な `serve` は応答の有無を確認せず、ロック取得拒否を直ちに返します。
- **メッセージを ID 指定で読み取り、名前宛ての依頼の宛先を確認 (#514):** `message.get` と `message get --message ID` は、名前宛ての依頼に対し、受理時の宛先を `named_recipient` に返します。人間の受信箱は `human` です。名前宛てでなければこの項目は省略します。一覧を読み直さず、変更されない宛先と現在の返信状態を一緒に確認できます。
- **観測した履歴ウィンドウで終了済みの Turn を確認 (#511):** `include_observation: true` を指定した `history.window` は、返した行に対応する完了・停止・失敗済みの Turn ID を `observation.ended_turn_ids` に返します。履歴と終了状態は同じスナップショットから読み取ります。既定の応答は変わりません。

- **Thread の位置を作成順で維持 (#490):** Thread 一覧と Watch は作成日時が新しい順に表示し、新しい活動があっても行は移動しません。活動の新しい順に読むには `updated` を明示してください。以前のカーソルは破棄するか、同じ条件で `updated` を明示して続けます。ID 指定の読み取りでは順序を省略するか `created` を指定してください。
- **端末が閉じても正常に終了:** 終了シグナルを受けた後、画面を片付ける途中で端末が切断されても、TUI の終了を失敗扱いにしません。
- **削除済みと見つからない Thread を区別 (#488、ユニット1):** ID を指定した `thread.list` で `include_availability` を指定すると、指定順に `available`、`deleted`、`missing` を返します。指定しない場合は従来と同じ応答です。
- **拒否された操作の再実行を判断 (#503):** `operation_epoch_rolled` は、この要求がエポックの切り替えを起こし、未実行だったことを示します。`operation_epoch_stale` は、今回の送信が実行されなかったことを示しますが、レシートがなければ以前の送信が実行されたかは不明です。保存済みの状態と履歴を確認し、自動再送はしないでください。
- **テストの安定化:** 集計テストの終了日時を固定し、保存ノードから始まる読み取りを日付に依存せず検証します。31 日の上限は変更していません。先行コンパクションのテストも、保存された完了記録を確認してから要求を数えるようにしました。
- **期間指定の使用量集計 (#502):** 時間・日・Thread・モデル単位の集計は対象期間から読み始めます。31 日の上限は変わりません。旧カーソルが `cursor_expired` で拒否されたら、カーソルなしで先頭から読み直してください。同じ条件で `more` が false になるまで `next_cursor` をたどり、ページをまたぐ同じグループを合算してください。旧フィールド `excluded_time_count`、`outside_period_count`、`unknown_time_compaction_records` は廃止します。シェル終了の集計、グループ化しない読み取り、試行の ID 指定は変更しません。
- **ID 指定で保存済みの Run を取得 (#488、ユニット3):** `run.list(run_ids)` または繰り返し指定できる `run list --run ID` で、見つかった Run の保存済み状態と所属 Thread を指定順に返します。ページ分割や使用量の集計は行いません。Running は Run と Thread をそれぞれ一括で読み取ります。ID 指定の Thread 応答には、タイトル文字列を変えずに型付きの `title_fallback` を含めることがあります。
- **ID 指定の履歴から抜粋を取得 (#488、ユニット4):** `history.read(node_ids)` で `excerpt_chars`（Unicode スカラー値で 1～4096）を指定できます。読み取る元データはノードごとに 1 MiB、バッチ全体で 4 MiB までです。上限で本文を取得できなくても、利用可能なノードはその状態のまま、抜粋本文なしで `excerpt_truncated: true` を返します。利用できないノードは両方の抜粋フィールドを省略します。
- **ID 指定で保存済みの Turn を取得 (#488、ユニット5):** `turn.list(turn_ids)` または繰り返し指定できる `turn list --turn ID` で、見つかった Turn の状態、所属する Run と Thread、保存されていれば終了メッセージ ID と型付きの復旧エラーを指定順に返します。応答サイズの上限でエラー詳細を省いた場合は `recovery_limited` を返します。カーソルや使用量の読み取りはなく、`turn.get` は変更していません。
- **実行 ID 指定で Shell を取得 (#488、ユニット6):** `shell.list(execution_ids)` は見つかった実行を指定順に返します。カーソルはなく、見つからない ID は省略します。検索用のフィルター、カーソル、既定値以外の件数上限とは併用できません。
- **保留中の配信を集計 (#488、ユニット7):** `message.pending(thread_ids)` または繰り返し指定できる `message pending --thread ID` で、受理済みまたは保留中で、まだ Thread の保存経路に入っていない配信を数えます。返信義務は含まず、削除済みまたは見つからない Thread は省略します。`total_exact: false` の場合、`total` は 0 でも下限値です。
- **設定の接続名に上限を適用 (#504):** デコード後の名前は UTF-8 で最大 256 バイトです。上限を超えると設定の読み込みと `config.set` で拒否され、更新時は `config_invalid` と `details.written: false` を返します。該当するキーは明示的に改名してください。自動切り詰めや保存済み履歴の書き換えは行いません。
- **Run ごとの最初の稼働中 Shell を取得 (#488、ユニット8):** `shell.list(active_run_ids)` は、起動中・実行中・停止処理中の Shell を Run ごとに最大 1 件返します。保存済みの最終出力時刻があれば含めます。稼働中の候補が 128 件を超える Run は、Shell を推測で返さず `limited_run_ids` に含めます。`execution_ids` や検索用のオプションとは併用できません。
- **Running の待機先を ID 指定で解決 (#488、ユニット9):** 廃止された `ShellWait.target_thread_id` の代わりに、Shell、Run、Turn、Thread を ID 指定で読み取ります。待機先が見つからないか、読み取りが拒否されても、一覧の元の行は残ります。Shell の ID 指定の読み取りでは、保存済みの最終出力時刻があれば返します。
- **Watch の詳細を ID 指定の読み取りから構成 (#488、ユニット10):** Thread、稼働中の Shell、保留中の配信、Turn、履歴の情報を個別に読み取ります。`thread.list` の `include_detail` と、応答の `detail`（`ThreadListDetail`）は廃止しました。読み取りは単一のスナップショットを共有しません。検索と行だけの更新は変わりません。
- **Rust の IPC 呼び出しを選択済みオーナーに限定 (#510):** 既存の `ipc::call_selected` を公開しました。オーナーインスタンスが選択時と異なる場合は、要求を送る前に拒否します。`operation_id` が `None` なら、その接続の `Welcome` のエポックから ID を作ります。再試行や IPC プロトコルの変更はありません。
- **ナレッジの共有と検索 (#475):** 移動可能なソースと閉じた `rag.db` を一緒に配布し、`rag search --shared NAME=PATH` で個人用ストアと合わせて読み取り専用で検索できます。検索範囲が不完全な場合はストアごとに表示します。埋め込みの互換性がない場合、ハイブリッド検索は `keyword_only`、セマンティック検索は `rebuild_needed` を返します。ストレージの更新が必要な場合は配布元が `rag init` を実行して再配布します。索引化した本文や以前の版が残る場合があるため、配布前に DB とソースの両方を確認し、認証情報、会話履歴、個人データ、SQLite の補助ファイルは含めないでください。

成果物の `owner_title` は変更していません。

### 信頼性

- **テストのみの変更:** Thread 一覧のテストでは、初回ページの受信と既存行が一覧にあることを確認してから、ページ数と一覧の世代番号を記録し、外部 CLI による作成・削除を検証します (#505)。明示的な添付の再読み込みでは、送信や選択の変更が起きないことをオーナーコマンドで検証します (#507)。コンパクションのプレビューは無関係な DB メタデータの件数に依存せず、確定済み送信の検証に失敗した場合は下書きの指定値と応答状態を示します (#508)。自動コンパクションのしきい値変更は、プロバイダーへの要求の到着順ではなく、次の Run と Turn の境界で検証します。タイミングやフィクスチャに依存する重複した検証は削除しました (#509)。製品の動作は変わりません。

### アップグレードと検証

データディレクトリ全体をバックアップしてください。`shellboy shutdown --data-dir DIR` で終了を要求し、旧オーナーのプロセスが終了したことを確認してから、オーナーと IPC クライアントを一緒に更新してください。コマンドの応答は要求の受理を示すだけです。[終了の確認方法](guides/cli-reference.md#terminal-free-owner-startup-5)を参照してください。この候補は IPC 71、オーナー DB スキーマ 80 です。IPC 62 は Thread の既定順、63 は ID 指定時の存在状態、64 は操作エポックによる拒否理由、65 は使用量集計の変更、66 は ID 指定の Turn 読み取り、67 は ID 指定の Run、履歴の抜粋、Shell 実行、配信件数の読み取り、68 は接続名の上限、69 は稼働中 Shell の指定読み取りと、Running および Watch の個別読み取りへの切り替えです。IPC 70 は観測した履歴ウィンドウでの終了済み Turn、71 は ID 指定で読み取ったメッセージの名前宛先を追加します。クライアントの型は対象リリースの `shellboy protocol schema` で再生成してください。

[リリース準備の検証表](validation/acceptance.md#core-v0200-release-readiness)を参照してください。候補コミットの CI と、インストール、実データの更新、実プロバイダー、実端末での検証は分けて記録します。
