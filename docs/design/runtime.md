# 起動と受付の実装設計

P2ではowner・Control・ThreadDriver・UIを分離する。モデル通信やシェル完了を待つThreadDriverが、外部CLIや自Thread CLIを受けるControlを占有しない。

## 保存先の所有

owner.lockはOS file lockを使い、存在判定やPIDで代用しない。DB専用threadが同じlock guardを保持し、呼出し元の取消し・Dropでもwriter終了まで解放しない。終了時は新規受付停止→全実行停止→DB保存/drain/close→endpointとsocket掃除→lock解放。別data-dirは独立する。

endpoint.jsonはprotocol_version、instance_id、transport、address。秘密を含めない。起動時に同じdata-dir内へ一時保存してrenameし、古いendpointの存在では生存と判定しない。Unix socketはOS長制限を避ける短いprivate一時ディレクトリ内、Windowsはinstance固有のnamed pipeに置く。新ownerは古いPIDをkillせず、前回未終端を中断・結果未確認として保存する。

## 操作の順序

Control受付とDB commitを順序の基準にする。operation receiptを同transactionで保存してから実行タスクを起動する。現在instanceのoperation_idは同要求を再実行せず結果を返し、異内容ならconflict。旧instance IDは保存済み結果の照会だけ。

各ThreadのDriverは一つ。モデルresponseの全toolを事前検証し、順に結果を確定する。追加指示・通知・設定変更は安全な要求境界で反映。停止/取消しは独立tokenで伝え、DB応答後・API開始直前にも世代を照合する。

所有shellの出力イベントは有限byte予算を保持したままDBへ保存し、その後予算を返す。completion watchの到達だけで終端保存しない。イベント経路をdrainし、状態と原文を保存してから完了通知を配送する。

## 起動の進捗と取消し試験

The startup path is the sole writer of `startup-stage.json` in the locked data directory. The DB worker publishes transitions from the same `StartupStage` producer used by the TUI watch. The CLI reads the bounded atomically replaced snapshot on `app_not_running`, without opening SQLite. A clean close clears it. An unclean exit, even after readiness, may leave the last observation. Configuration and lock acquisition remain local to the initiating UI; endpoint metadata is untouched.

For #548, the same lock holder also publishes `startup-progress.json` (version 1,
maximum 1024 bytes) through the existing private atomic-file writer. The legacy
stage string and its 64-byte read bound are unchanged. The rich record includes
the startup instance ID, stage, stage-start and last-progress Unix millisecond
observations, and a fixed interruption class. In-stage activity writes are
throttled to at most one per second.

Core #550 adds an optional `plan` to the same version-1 record. Older readers
can ignore it and missing facts mean unknown. The initial record includes
`quick_check_required` from the clean-marker decision (no clean marker does not
prove a crash) and `interrupted_work: true`, which means the recovery phase is
scheduled, not that there is work to settle. After schema and ledger validation,
`pending_migrations` counts the runner's pending numbered entries; a fresh DB
reports zero but still initializes the current schema. After migration and final
schema validation, the existing persisted FK intent determines `foreign_keys`:
`none`, `scoped`, or `full`. These facts are published as they become known,
without moving the last-progress timestamp. They describe the path if startup
reaches it, not durations, completion, or a no-estimate reason. No other file,
writer, or predictive database read is used. For the size bound, migration
records can carry numbered migration and previous-migration timing fields but
not historical check inputs; other stages cannot carry either migration field.
The maximal-width witness covers both cases, including the
full plan in each case.
Missing, invalid and old records are unknown or historical observations, never
proof of liveness or a stall. There is no pre-ready IPC and no extra timer.

SQLite checks report cache-miss activity during the scan, not unique pages.
An existing dirty database is observed in the query-only, no-close-checkpoint
preflight before journal changes and migrations; a fresh dirty database is
observed after bootstrap.
A successful full FK or quick check with usable database identity logs scope,
total activity, scan duration (separate from stage duration), and
`PRAGMA main.page_count`. Bounded rotating logs supply only
same-generation samples (file identity and creation time). A full foreign-key
check and a quick check each use only the latest completed sample of that kind.
Table-scoped foreign-key checks report raw activity only: their actual table
closure can vary, so no historical sample is collected.
Scale prior activity and duration by current pages divided by prior pages.
Show the fraction only while measured activity is below the scaled activity
baseline. Show remaining time only after at least two misses and one second,
while both baselines still support it. Exhausted baselines do not produce a
near-100% clamp or a zero countdown. `estimate_source: "last_check"` identifies
any displayed check estimate, not measured page coverage. Migrations report
progress callbacks and the known version count, not time estimates. Settlement
reports callback activity and, during the staged-capture pass, its Thread count
and known total. The capture pass can retain its count after it finishes, but
its estimates then disappear: the settlement transaction may still be running.
The pass ETA requires at least two items and one second of measurement.
Prior stage durations are diagnostic facts, not estimates: a launch must share
one startup instance ID from configuration through successful endpoint binding.
Do not assemble a launch across missing, unreadable, or truncated log data.
The reader is bounded to three log files, at most 5 MiB from each,
and parses at most 4 KiB per line; missing observations remain unknown.



StartupStageは観測通知で、DatabaseはDB workerの受付前に通知される。watchは中間値をまとめ得るため、通知の受信をmigration途中の同期barrierとして扱わない。起動取消しはDataOwner初期化を途中dropせず、移行・回復の終了後に実DB closeを待って返す。外部SQLite writerとの競合は既存の有限busy timeoutで失敗し得る。

試験では既存の進捗callbackを通すprivate helperを使い、Database通知の同じ呼出し内で取消す。移行完了、返却後のowner lock解放、endpoint未公開を確認する。受付済みDB処理が全呼出し元のdrop後もlockを保つことは、storageのchannel同期付き所有試験で別に確認する。時計・scheduler・外部writer待機に依存した2秒以内の操作順序は要求しない。新しい公開API・状態・global test hookは追加しない。

| Stage | Interruption effect |
| --- | --- |
| Configuration | Reread configuration; no owner database work started. |
| Owner lock | OS releases the lock; directory preparation or dirty holder marker may remain. |
| Database | Reopen; creation and journal recovery already performed can persist. |
| Database pragmas | Reapply connection settings; journal mode may already be persistent. |
| Database validation | Recheck metadata; prior commits remain. |
| Database migration | Retain committed versions; restart from the first unapplied version. |
| Foreign keys / quick check | Restart the applicable read-only check; no saved scan cursor. |
| Interrupted work | Roll back uncommitted settlement and retry; preceding file cleanup can persist. |
| Control | Recreate services; previously committed recovery pages remain. |
| Endpoint | Rebind; stale metadata does not mean a listener is live. |
| Closing | Committed work remains; an interrupted close can leave the owner dirty. |


## Owner lock holder diagnostic (#513)

The OS lock remains the only ownership authority. Unix retains `flock`. Windows
locks one byte at offset `0x40000000` on `owner.lock`, beyond the record and
inside the old full-file range, so both lock versions still exclude each other.
Owner startup writes a bounded active line with its PID, UTC start time,
command basename and Core version before directory setup. The line describes
the last publication, not necessarily the process that now holds the lock. Clean shutdown still writes
the existing durable clean marker. A contender reads only for the diagnostic (`details.last_recorded_owner`);
missing, partial, invalid or unreadable content leaves the existing message.
Explicit `serve` reads it once on the blocking startup path. TUI attach uses
only the observation already available at its existing readiness deadline.
The record is not a process identity or liveness proof. No other file, retry,
process lookup or ownership decision depends on it.
