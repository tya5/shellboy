# Shellboy Core v0.20.0

Draft, not tagged. The changes below are on Core `main` unless marked **Pending**.

## Terminal UI

- **Keep Threads where you can find them (#490):** The Thread list and Watch show newest-created Threads first. New activity no longer moves an existing row in creation order. For recent activity first, use `thread list --order updated` or set `order: updated` in IPC.
- **Quit cleanly when the terminal closes:** If the terminal disconnects during the final screen cleanup after a termination signal, the TUI no longer turns that disconnect into a failed exit.

## Interface changes

- **Tell a deleted Thread from a missing ID (#488, unit 1):** Exact `thread.list` requests can opt into `include_availability`. With 1–200 distinct IDs and no `root` or `state` filter, the `availability` array reports `available`, `deleted` (a retained deletion record), or `missing` for every ID in request order. Only available Threads have summaries; the exact read has no cursor. Without the option, the response shape is unchanged. This is IPC 63; no existing projection was removed.
- **Know whether it is safe to try a refused operation again (#503):** `storage_limit` with `operation_epoch_rolled` means this request caused the roll and was not applied. An explicit new attempt needs an ID from the current epoch. `operation_expired` with `operation_epoch_stale` means this submission did not run, but without a retained receipt the owner cannot tell whether an earlier submission ran. Check saved state and History before trying again; do not retry automatically.

- **Read grouped usage for the requested period directly (#502).** Hour, day, Thread, and model groups no longer page through older history before the requested start. The existing 31-day limit, UTC period boundaries, and accounting rules remain. When upgrading, restart a grouped read without its old cursor if it returns `cursor_expired`. Keep following `next_cursor` while `more` is true and combine repeated groups across pages. The obsolete `excluded_time_count`, `outside_period_count`, and `unknown_time_compaction_records` fields are removed. Shell exit groups, ungrouped reads, and exact-attempt reads are unchanged. An owner database migration adds the indexes for the new read.

## Reliability

- **Keep grouped-usage tests independent of the calendar (#503 / #502):** The test still starts its read at a saved node, but now ends it within the fixture's fixed period instead of at the current date. The existing 31-day grouped-period limit did not change.
- **Check that proactive compaction completed before counting requests:** The regression test now identifies the current request by its user message and waits for its saved compaction report. This is a test correction, not a change to when Core compacts.

## Pending changes

Omit any item that has not landed by the release cut. Pending IPC and migration numbers are assigned at landing, not in this draft.

- **Pending: Share and search a knowledge snapshot (#475).** Publish a closed `rag.db` beside its portable source directory and search it read-only alongside your personal store with `rag search --shared NAME=PATH`. Results identify the source store and report incomplete coverage separately. When embedding spaces cannot be matched, hybrid search reports `keyword_only` and semantic search reports `rebuild_needed`; it does not silently use an incompatible index. If the snapshot needs a storage upgrade, the publisher runs `rag init` and republishes it. Review both the database and source files before sharing: the database includes indexed text and may retain earlier revisions. Do not ship credentials, conversation history, personal data, or SQLite sidecars.

### #488: Exact reads and consumer cutovers

Unit 2 is a separate Studio change (#219), not part of the Core release. Core `owner_title` is not removed by these items. Units 3–8 are not on Core `main` yet; the IPC numbers below will only be recorded after landing.

- **Pending, unit 3: Read saved Runs by ID.** `run.list(run_ids)` or repeated `run list --run ID` returns each found Run's saved state and owning Thread in request order, without paging or usage collection. Running batches these reads and the exact Thread titles; exact Thread rows can carry a typed `title_fallback` alongside the unchanged title.
- **Pending, unit 4: Request excerpts with exact History reads.** `history.read(node_ids)` accepts `excerpt_chars` (1–4096 Unicode scalars). If the 1 MiB per-node or 4 MiB batch source budget prevents an excerpt, an available node stays available and reports `excerpt_truncated: true` without the excerpt. Unavailable nodes omit both excerpt fields.
- **Pending, unit 5: Read saved Turns by ID.** `turn.list(turn_ids)` or repeated `turn list --turn ID` returns saved state, owning Run and Thread, and an end-message ID and typed recovery error when present. `recovery_limited` marks recovery detail omitted by the byte budget. The read has no cursor; `turn.get` is unchanged.
- **Pending, unit 6: Read Shells by execution ID.** `shell.list(execution_ids)` returns found Shells in request order without a cursor. Omit discovery filters and nondefault limits; missing IDs are omitted.
- **Pending, unit 7: Count deliveries not yet on a Thread's saved path.** `message.pending(thread_ids)` or repeated `message pending --thread ID` counts accepted or held deliveries for available Threads, not reply duties. `total_exact: false` means the count is a lower bound, even when it is zero.
- **Pending, unit 8: Find the first active Shell per Run.** `shell.list(active_run_ids)` returns at most one starting, running, or stopping Shell per Run, with its last saved output time. If the Run has more than 128 active candidates, its ID appears in `limited_run_ids` instead of a guessed result.
- **Pending, unit 9: Running composes wait targets from exact owner reads.** The TUI cutover and removal of `ShellWait.target_thread_id` belong in the same change; neither is on `main`.
- **Pending, unit 10: Watch switches to exact owner reads.** The Watch consumer cutover is not on `main`; do not assume the previous projections have been removed.

## Upgrade notes

- **Backup and pairing:** Back up the full data directory before starting a new owner. Stop the old owner with `shellboy shutdown --data-dir DIR`. Upgrade the owner and its IPC clients together, verify the owner's protocol in `Welcome`, and regenerate typed clients with `shellboy protocol schema` from the selected release. Do not replay saved work or reuse cursors against a replacement owner.
- **Landed IPC and schema:** Core `main` is at IPC 65 (up from 61 in v0.19.0) and owner database schema 80 (up from 79). [Protocol 62](design/protocol-versions/62.md) changes the default Thread order; [protocol 63](design/protocol-versions/63.md) adds opt-in exact Thread availability; [protocol 64](design/protocol-versions/64.md) distinguishes the two operation-epoch refusals; [protocol 65](design/protocol-versions/65.md) updates grouped usage. The final versions may change if pending work lands.

| Surface | Before | After |
| --- | --- | --- |
| Thread discovery without an explicit order | Updated order | Creation order. Restart without the old cursor, or use explicit `updated` order to continue an otherwise matching updated-order read. |
| Exact Thread lists | The supplied IDs are read in request order | Same order; omit `order` or specify `created`. Explicit `updated` is rejected. Availability is optional. |
| Operation epoch refusal | An expired ID alone did not distinguish the two cases | Check `details.reason` and `details.request_may_have_been_applied` before deciding whether another attempt is safe. |

## Verification

See the [release readiness table](validation/acceptance.md#core-v0200-release-readiness). No final candidate has been selected. Results for v0.19.0 and individual task branches do not qualify v0.20.0. Exact-candidate hosted CI, installed binaries, real-host upgrade, live provider use, and real terminals remain unverified for this draft.

## 日本語

タグ作成前のドラフトです。「保留」と明記した項目はまだ Core `main` に入っていません。

### ターミナルUIとインターフェース

- **Thread の位置を作成順で維持 (#490):** Thread 一覧と Watch は作成日時が新しい順に表示し、新しい活動があっても行は移動しません。活動の新しい順に読むには `updated` を明示してください。以前のカーソルは破棄するか、同じ条件で `updated` を明示して続けます。ID 指定の読み取りでは順序を省略するか `created` を指定してください。
- **端末が閉じても正常に終了:** 終了シグナルを受けた後、画面を片付ける途中で端末が切断されても、TUI の終了を失敗扱いにしません。
- **削除済みと見つからない Thread を区別 (#488、ユニット1):** ID を指定した `thread.list` で `include_availability` を指定すると、指定順に `available`、`deleted`、`missing` を返します。指定しない場合は従来と同じ応答です。
- **拒否された操作の再実行を判断 (#503):** `operation_epoch_rolled` は、この要求がエポックの切り替えを起こし、未実行だったことを示します。`operation_epoch_stale` は、今回の送信が実行されなかったことを示しますが、レシートがなければ以前の送信が実行されたかは不明です。保存済みの状態と履歴を確認し、自動再送はしないでください。
- **テストの安定化:** 集計テストの終了日時を固定し、保存ノードから始まる読み取りを日付に依存せず検証します。31 日の上限は変更していません。先行コンパクションのテストも、保存された完了記録を確認してから要求を数えるようにしました。

- **期間指定の使用量集計 (#502):** 時間・日・Thread・モデル単位の集計は対象期間から読み始めます。31 日の上限は変わりません。旧カーソルが `cursor_expired` で拒否されたら、カーソルなしで先頭から読み直してください。対象外の件数を表す旧フィールドは廃止します。シェル終了の集計、グループ化しない読み取り、試行の ID 指定は変更しません。

### 保留中

- **ナレッジの共有と検索 (#475):** 移動可能なソースと閉じた `rag.db` を一緒に配布し、`rag search --shared NAME=PATH` で個人用ストアと合わせて読み取り専用で検索できます。埋め込みの互換性がない場合は、キーワードのみ、または再構築が必要と表示します。検索側で共有ストアを書き換えません。DB には索引化した本文や以前の版が残る場合があるため、配布前に確認してください。
- **ID 指定の一括読み取り (#488、ユニット3～8):** Run と Turn の保存状態、履歴の抜粋、実行 ID や Run ID に対応する Shell、Thread への未収録メッセージ件数を取得できます。上限により結果を確定できない場合は、その旨を応答に示します。ユニット2は Studio #219 の変更で、Core リリースの対象外です。
- **Running と Watch の切り替え (#488、ユニット9・10):** どちらも保留中です。Running の待機先を ID 指定の読み取りに切り替える際に `ShellWait.target_thread_id` を廃止します。Watch の切り替えも未取り込みです。

### アップグレードと検証

データディレクトリ全体をバックアップし、オーナーと IPC クライアントを一緒に更新してください。現時点の Core `main` は IPC 65、オーナー DB スキーマ 80 です。IPC 62 は Thread の既定順、63 は ID 指定時の存在状態、64 は操作エポックによる拒否理由、65 は使用量集計の変更です。保留中の変更の番号は取り込み時に決まります。クライアントの型は対象リリースの `shellboy protocol schema` で再生成してください。

[リリース準備の検証表](validation/acceptance.md#core-v0200-release-readiness)を参照してください。候補コミットでのホスト CI、インストール、実データの更新、実プロバイダー、実端末はこのドラフトでは未検証です。
