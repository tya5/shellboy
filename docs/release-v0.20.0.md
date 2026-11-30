# Shellboy Core v0.20.0

Draft, not tagged. The landed changes below are on the reviewed Core `main` baseline. The freeze checklist is not part of the release yet.

## Terminal UI

- **Keep Threads where you can find them (#490):** The Thread list and Watch show newest-created Threads first. New activity no longer moves an existing row in creation order. For recent activity first, use `thread list --order updated` or set `order: updated` in IPC.
- **Quit cleanly when the terminal closes:** If the terminal disconnects during the final screen cleanup after a termination signal, the TUI no longer turns that disconnect into a failed exit.

## Interface changes

- **Tell a deleted Thread from a missing ID (#488, unit 1):** Exact `thread.list` requests can opt into `include_availability`. With 1–200 distinct IDs and no `root` or `state` filter, the `availability` array reports `available`, `deleted` (a retained deletion record), or `missing` for every ID in request order. Only available Threads have summaries; the exact read has no cursor. Without the option, the response shape is unchanged. This is IPC 63; no existing projection was removed.
- **Know whether it is safe to try a refused operation again (#503):** `storage_limit` with `operation_epoch_rolled` means this request caused the roll and was not applied. An explicit new attempt needs an ID from the current epoch. `operation_expired` with `operation_epoch_stale` means this submission did not run, but without a retained receipt the owner cannot tell whether an earlier submission ran. Check saved state and History before trying again; do not retry automatically.
- **Read grouped usage for the requested period directly (#502).** Hour, day, Thread, and model groups no longer page through older history before the requested start. The existing 31-day limit, UTC period boundaries, and accounting rules remain. When upgrading, restart a grouped read without its old cursor if it returns `cursor_expired`. Keep following `next_cursor` while `more` is true and combine repeated groups across pages. The obsolete `excluded_time_count`, `outside_period_count`, and `unknown_time_compaction_records` fields are removed. Shell exit groups, ungrouped reads, and exact-attempt reads are unchanged. An owner database migration adds the indexes for the new read.
- **Read saved Runs by ID (#488, unit 3):** `run.list(run_ids)` or repeated `run list --run ID` returns found Runs in request order with saved state and owning Thread, without paging or usage collection. Running batches exact Run and Thread reads. Exact Thread rows can include a typed `title_fallback` without changing the title string.
- **Request exact History excerpts (#488, unit 4):** `history.read(node_ids)` accepts `excerpt_chars` (1–4096 Unicode scalars). The source limits are 1 MiB per node and 4 MiB per batch. If either budget prevents an excerpt, an available node stays available and reports `excerpt_truncated: true` without excerpt text. Unavailable nodes omit both excerpt fields.
- **Read saved Turns by exact ID (#488, unit 5).** `turn.list(turn_ids)` or repeated `turn list --turn ID` returns found Turns in request order, with owning Run and Thread IDs, saved state, and the end-message ID and typed recovery error when present. Missing IDs are omitted. `recovery_limited` flags recovery detail omitted by the response budget. The read has no cursor or usage walk; `turn.get` is unchanged.
- **Read Shells by execution ID (#488, unit 6):** `shell.list(execution_ids)` returns found executions in request order without a cursor. Missing IDs are omitted. Do not combine exact selection with discovery filters, a cursor, or a nondefault limit.
- **Count pending deliveries (#488, unit 7):** `message.pending(thread_ids)` or repeated `message pending --thread ID` counts accepted or held deliveries that have not entered the saved Thread path, not reply duties. Missing and deleted Threads are omitted. When `total_exact` is false, `total` is a lower bound, even when it is zero.
- **Bound configured connection names (#504):** The decoded name must be at most 256 UTF-8 bytes. Core rejects oversized names on load and on `config.set`; a rejected edit returns `config_invalid` with `details.written: false`. Rename oversized keys explicitly. Core does not truncate names or rewrite saved history.

Core's artifact `owner_title` is unchanged.

## Shared knowledge

- **Share and search a knowledge snapshot (#475).** Publish a closed `rag.db` beside its portable source directory and search it read-only alongside your personal store with `rag search --shared NAME=PATH`. Results identify the source store and report incomplete coverage separately. When embedding spaces cannot be matched, hybrid search reports `keyword_only` and semantic search reports `rebuild_needed`; it does not silently use an incompatible index. If the snapshot needs a storage upgrade, the publisher runs `rag init` and republishes it. Review both the database and source files before sharing: the database includes indexed text and may retain earlier revisions. Do not ship credentials, conversation history, personal data, or SQLite sidecars. See the [snapshot publishing guide](guides/rag.md#share-a-knowledge-snapshot).

## Reliability

- **Keep grouped-usage tests independent of the calendar (#503 / #502):** The test still starts its read at a saved node, but now ends it within the fixture's fixed period instead of at the current date. The existing 31-day grouped-period limit did not change.
- **Check that proactive compaction completed before counting requests:** The regression test now identifies the current request by its user message and waits for its saved compaction report. This is a test correction, not a change to when Core compacts.
- **Test-only reliability changes:** The external Thread-list test first observes the rendered baseline, then checks that CLI create/delete appear without manual refresh (#505). A focused owner-command test covers explicit attachment reload without sending or changing the selection (#507). Compact-preview tests no longer depend on unrelated database metadata counts, and frozen-submission failures report the draft selector and returned state (#508). The auto-compaction test verifies the threshold change at the next Run and Turn boundary without relying on provider arrival order; redundant timing- and fixture-dependent assertions were removed (#509). None of these changes alters product behavior.

## Freeze checklist

Move each item that lands by the cut into the release notes; drop the rest. IPC and migration numbers are assigned at landing.

- Pending — #488 unit 8: Find the first active Shell per Run with `shell.list(active_run_ids)`; report Runs above the candidate limit in `limited_run_ids`.
- Pending — #488 unit 9: Switch Running wait targets to exact reads and remove `ShellWait.target_thread_id` together.
- Pending — #488 unit 10: Switch Watch to exact reads and remove `thread.list`'s `include_detail` and `ThreadListDetail` together.
- Pending — #510: Expose `ipc::call_selected` so a client can bind a request to the selected owner instance.
- Pending — #511: Return saved Turn terminal facts from the same snapshot as the History cut.

## Upgrade notes

- **Backup and pairing:** Back up the full data directory before starting a new owner. Request shutdown with `shellboy shutdown --data-dir DIR`, then confirm the old owner process has exited before upgrading. The command reply only confirms acceptance; see [how to verify shutdown](guides/cli-reference.md#terminal-free-owner-startup-5). Upgrade the owner and its IPC clients together, verify the owner's protocol in `Welcome`, and regenerate typed clients with `shellboy protocol schema` from the selected release. Do not replay saved work or reuse cursors against a replacement owner.
- **Landed IPC and schema:** Core `main` at `876058b` is at IPC 68 (up from 61 in v0.19.0) and owner database schema 80 (up from 79). [Protocol 62](design/protocol-versions/62.md) changes the default Thread order; [protocol 63](design/protocol-versions/63.md) adds opt-in exact Thread availability; [protocol 64](design/protocol-versions/64.md) distinguishes the two operation-epoch refusals; [protocol 65](design/protocol-versions/65.md) updates grouped usage; [protocol 66](design/protocol-versions/66.md) adds exact Turn summaries; [protocol 67](design/protocol-versions/67.md) adds exact Run summaries, History excerpts, Shell execution reads, and pending delivery counts; [protocol 68](design/protocol-versions/68.md) bounds configured connection names. The final versions may change if pending work lands.

| Surface | Before | After |
| --- | --- | --- |
| Thread discovery without an explicit order | Updated order | Creation order. Restart without the old cursor, or use explicit `updated` order to continue an otherwise matching updated-order read. |
| Exact Thread lists | The supplied IDs are read in request order | Same order; omit `order` or specify `created`. Explicit `updated` is rejected. Availability is optional. |
| Grouped usage cursors (hour, day, Thread, model) | Cursors issued before protocol 65 | Restart without the old cursor on `cursor_expired`. Shell exit cursors are unchanged. |
| Operation epoch refusal | An expired ID alone did not distinguish the two cases | Check `details.reason` and `details.request_may_have_been_applied` before deciding whether another attempt is safe. |

## Verification

See the [release readiness table](validation/acceptance.md#core-v0200-release-readiness). No final candidate has been selected. Results for v0.19.0 and individual task branches do not qualify v0.20.0. Exact-candidate hosted CI, installed binaries, real-host upgrade, live provider use, and real terminals remain unverified for this draft.

## 日本語

タグ作成前のドラフトです。取り込み済みの変更と、リリース確定時に確認する項目を分けています。

### ターミナルUIとインターフェース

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
- **ナレッジの共有と検索 (#475):** 移動可能なソースと閉じた `rag.db` を一緒に配布し、`rag search --shared NAME=PATH` で個人用ストアと合わせて読み取り専用で検索できます。検索範囲が不完全な場合はストアごとに表示します。埋め込みの互換性がない場合、ハイブリッド検索は `keyword_only`、セマンティック検索は `rebuild_needed` を返します。ストレージの更新が必要な場合は配布元が `rag init` を実行して再配布します。索引化した本文や以前の版が残る場合があるため、配布前に DB とソースの両方を確認し、認証情報、会話履歴、個人データ、SQLite の補助ファイルは含めないでください。

成果物の `owner_title` は変更していません。

### 信頼性

- **テストのみの変更:** 外部 CLI で作成・削除した Thread が手動更新なしで一覧に反映されることを、既存行の表示を確認してから検証します (#505)。明示的な添付の再読み込みでは、送信や選択の変更が起きないことをオーナーコマンドで検証します (#507)。コンパクションのプレビューは無関係な DB メタデータの件数に依存せず、確定済み送信の検証に失敗した場合は下書きの指定値と応答状態を示します (#508)。自動コンパクションのしきい値変更は、プロバイダーへの要求の到着順ではなく、次の Run と Turn の境界で検証します。タイミングやフィクスチャに依存する重複した検証は削除しました (#509)。製品の動作は変わりません。

### リリース確定時の確認項目

確定までに取り込まれた項目だけを本文に移し、残りは削除します。IPC とマイグレーションの番号は取り込み時に決まります。

- 保留 — #488 ユニット8: `shell.list(active_run_ids)` で Run ごとの最初の稼働中 Shell を取得し、候補数の上限を超えた Run を `limited_run_ids` で示します。
- 保留 — #488 ユニット9: Running の待機先を ID 指定の読み取りに切り替え、同時に `ShellWait.target_thread_id` を廃止します。
- 保留 — #488 ユニット10: Watch を ID 指定の読み取りに切り替え、同時に `thread.list` の `include_detail` と `ThreadListDetail` を廃止します。
- 保留 — #510: 選択したオーナーインスタンスに要求を送る `ipc::call_selected` を公開します。
- 保留 — #511: 履歴の読み取りと同じスナップショットから、Turn の保存済み終了情報を返します。

### アップグレードと検証

データディレクトリ全体をバックアップしてください。`shellboy shutdown --data-dir DIR` で終了を要求し、旧オーナーのプロセスが終了したことを確認してから、オーナーと IPC クライアントを一緒に更新してください。コマンドの応答は要求の受理を示すだけです。[終了の確認方法](guides/cli-reference.md#terminal-free-owner-startup-5)を参照してください。`876058b` 時点の Core `main` は IPC 68、オーナー DB スキーマ 80 です。IPC 62 は Thread の既定順、63 は ID 指定時の存在状態、64 は操作エポックによる拒否理由、65 は使用量集計の変更、66 は ID 指定の Turn 読み取り、67 は ID 指定の Run、履歴の抜粋、Shell 実行、配信件数の読み取り、68 は接続名の上限です。保留中の変更の番号は取り込み時に決まります。クライアントの型は対象リリースの `shellboy protocol schema` で再生成してください。

[リリース準備の検証表](validation/acceptance.md#core-v0200-release-readiness)を参照してください。候補コミットでのホスト CI、インストール、実データの更新、実プロバイダー、実端末はこのドラフトでは未検証です。
