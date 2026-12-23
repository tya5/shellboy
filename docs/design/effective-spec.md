# 適用仕様

Shellboyの開発で使う採用仕様の入口です。仕様の採用と実装・検証の完了を区別します。現在地は [status](../development/status.md)、改名後の確認範囲は [acceptance](../validation/acceptance.md) に記録します。

## 読む順序

1. 本書で対象範囲と境界を確認する。
2. [Control](control.md) と [状態境界](control-boundary-map.md)、対象領域の [採用設計](README.md) を読む。
3. 操作は [利用ガイド](../guides/README.md)、公開wireは [protocol](protocol.md)、CLIは [cli](cli.md)、設定は [config](config.md)、保存は [storage](storage.md) と配布migrationを照合する。
4. 公開型・設定schema・migration・fixtureと設計の不整合を解消してから実装する。

このリポジトリ内の採用設計を開発基準とし、非公開資料や過去レビュー台帳を前提にしない。同じ事項の変更は対象設計と本書を整合させる。文書の日付・レビュー提案・現状コードだけで契約を変更せず、理由と影響を [判断記録](../development/decisions.md) に残す。

Shellboyへの改名では旧名の実行名・環境変数・既定保存先への互換を提供しない。旧データの移動は不要であり、既存環境を変更しない。新しい既定保存先は [setup](../development/setup.md) に記載する。

## Opaque external strings

Core stores externally defined values without interpreting them. It provides
bounded pages and existing change hints; external clients own meaning and
delivery. See the [2026-11-20 decision](../development/decisions.md#opaque-external-strings-2026-11-20).

## #41 delivery ownership (2026-11-01)

User-authorized offloads #107–#109 own unfinished list/status, retained source and
confirmation/external observation work. They require distinct leaf-file ownership
and coordinator integration after G. Product reactivity remains adopted; these
features are not claimed shipped by #41. See the current issue41 plan for exact
retained G scope, count-only completion gates and ordering.

Reviewer-approved #115 separately tracks lifetime-growing context/latest-summary
reads and small query/catalogue maintenance followups found in G54e377b. These
are not claimed solved by G, and the user explicitly excludes them from G's
admission blockers. #107–#109 integration/registration follows G main landing.

## #41 performance acceptance policy

User/reviewer decision6543044236 makes p95/CPU/DB-work durations observations,
not acceptance thresholds. Keep zero display-work, indexed/bounded SQL/query,
cache and total-draw count gates; do not repeat for variance or strict bins.
See [the adopted count policy](conversation-redesign.md#performance-counts-and-observations-6543044236)
and the source-qualified F record. Operational deadlines/rate semantics and
watchdogs remain unchanged.

## Current conversation storage

Core main uses owner schema **64**, standalone RAG schema **5**, and IPC protocol **22**. The owners are [storage](storage.md), [standalone RAG](docs-and-rag.md), and the [protocol contract](protocol.md). The numbered examples below are historical, not a complete migration ledger.

Issue #170 adds schema21 derived event-retention lookup indexes and bounded
maintenance of terminal-Run pending deliveries and unreferenced shell
completion events. See [GC](gc.md#dead-delivery-and-shell-event-retention-170).

Conversation schema27 records selected-path admission (13), Turn interruption
and draft indexes (14), derived readback indexes (15), bounded Thread
observation lookup indexes (16), the F parent lookup index (17), summary usage
metadata accounting (18), the completed-attempt scope index (19), index-source
GC lookup indexes (20, #164), event-retention lookup indexes (21), and
trigger-maintained logical usage counters plus the pending attachment-delivery
operation index (22, #171; see [storage](storage.md)), bounded activity
indexes (23, #172), and the Revisit completion-delivery index with the #36
metadata dropped (24, #187), the history attempt index (25), the pending-reply partial index (26, #194), and the interrupted embedding-job recovery index (27, #172). Version 19 was reused without schema changes for
[opt-in Responses cache diagnostics](cache-diagnostics.md); standalone
RAG was at schema 3 at that point. The existing migration2
`tool_result_node(node_id)` index supports #41's retained-source query batching;
no new index/migration is required for that B+C query. F separately requires
the parent index; see [storage](storage.md). Historical version
notes below describe their own releases, not the current schema number.

Conversation schema32 (#222 stage 1) adds the nullable `thread.archived_at`
column and two partial list indexes; archive is organization metadata only. See
[thread organization](thread-organization.md) and [thread browser](thread-browser.md).
Re-parenting (#222 stage 2, no schema change) lets `thread set --parent-thread` move a Thread under another live
Thread or detach it; live Run ownership is never transferred. See the same documents.

Human decision requests (#262) reuse reply receipts. Schema36 adds a partial
index for the cross-Thread human inbox; recursive keyset seeks select a bounded
candidate page before its exact count/oldest aggregation. `thread.get` remains
the bounded per-Thread unified reply inbox. See [reply-expected messages](reply-expected-messages.md#thread-scoped-reply-inbox-262-unified-for-webtui).

Conversation schema34 (#222 stage 3) adds the `thread_tag` table, its `(tag, thread_id)` index and the partial
`threads_cwd_updated` index: `thread tag`, `thread tags`, `thread list --tag/--cwd` and `tags` in `thread list`/`thread get`.
Tags and the cwd filter are organization metadata only. See [thread organization](thread-organization.md).

Conversation schema33 (#253) adds the nullable `index_space.int8_scale` column;
logical index bytes follow the element size. Explicit, API-free conversion of the
active space to int8: [search and relations](search-and-relations.md#int8-conversion-253).

## Current bounded reads, replay, and upgrades

- #381: [status and Thread paging](protocol-versions/19.md), [bounded history observations](protocol-versions/20.md), and [Thread search and excerpts](protocol-versions/21.md) own their respective limits. Follow a nonempty cursor even on an empty page; a lower-bound count is not an exact total.
- #382: [attachment provenance](attachment-provenance.md#attachment-replay-and-adopted-notices-382) owns original slots, authorization before reuse, and bounded adopted notices. A previously saved notice is not a new delivery status.
- #388: [model HTTP](model-http.md) owns diagnostic sanitization; [configuration](config.md#stored-api-keys-and-connection-test-269) owns private credential-file creation and advisory permissions. Lossless exports are not a redaction surface.
- #392: [storage](storage.md#windows-owner-directory-392) owns resolved local Windows owner paths and the typed refusal of network storage.
- #397: [storage](storage.md#migration-scoped-foreign-key-validation-210) owns scoped precommit and crash-persistent startup validation. This is independent of unclean-start `quick_check` and does not expose a new startup phase.

## History GC diagnostics (#225)

The DB footer links to F1, where a bounded in-memory snapshot shows history GC
stage, scanned work, deferrals, restarts, elapsed time, age since cursor
advance, and retained-over-budget nodes, receipts, and TEMP marks. The UI does not read the database for
this display. Details and limits are in [storage](storage.md#history-gc-diagnostics-225).

## DB worker activity visibility (#190, 2026-11-03)

An active DB job is read from an in-memory watch snapshot, never by queuing a
read behind the writer. The snapshot includes fixed operation kind, lane, start
time, and the existing no-progress state; no SQL or request content is exposed.
When a job runs longer than one second, the existing status/footer row shows
`DB <operation> <elapsed>` at the right edge. An active no-progress entry takes
priority as `DB! <operation> no progress`; otherwise the bar stays unchanged.
Both messages and help are localized in English and Japanese. Do not add a row,
setting or persisted schema. The indication and timing are observational, not a
completion-time promise.

## Signed reasoning and history edits (#182, 2026-11-03)

Every replacement keeps reasoning strictly before its earliest edited position
byte-identical and stops sending reasoning saved at or after it
(`history::select_path`: new epoch plus a kept set in `app_meta`, no schema
change). Selective automatic edits (spill, trims) wait until the latest
assistant output has no tool call; overflow before that falls back to the
active-Turn summary. Proactive order: ordinary summary of earlier Turns first,
then the active-Turn summary, which replaces every tool round of the Turn with
one summary carrying the latest round as text and keeps the request prefix
byte-identical. A documented thinking-binding rejection is resent once with
the epoch advanced and the resend recorded, only when a retry slot remains.
With zero slots the typed refusal is retained without resending. No vendor
knob is sent. See
[compaction](compaction.md#summary-adoption).

## 0.2.0 compatibility boundary

Historical Issue #33 decision (superseded by protocol 3 in #244 and protocol 4 in #275): the wire is current-only with exact version matching; the version at that time was 2. It required Message/Run/Turn/HistoryBody context, HistoryBody provenance, HistorySnippet provenance/context/selection, genuinely optional Thread/fork context, current index profile/query-marker validation, and no expired status-operation alias, old-owner field defaults, legacy index fallback, attachment-origin repair, or duplicated RAG degradation warnings in `scope_errors`. Conversation schema advanced to v11; standalone RAG schema remained v3. An isolated startup migration removes obsolete non-object index failure counters and the unused receipt-turn-source index; fresh conversation DBs use the complete current schema. Keep the general schema migration runner, ledger/user_version checks, and protocol-version rejection. Historical compatibility notes in adopted designs are superseded by their current-only sections.

Release 0.2.0 is published without a backward-compatibility promise for earlier releases. Historical schema upgrades remain isolated in startup migration modules; Core accepts only current formats. In particular, RAG does not preserve Windows
backslash document keys: a complete synchronization indexes current slash keys
with new identities and removes absent legacy keys from active search. Recreating
the database is unnecessary; slash normalization already shipped in 0.1.6.
Do not add fallback lookup or identity migration for those keys. This records the
Issue #20 clarification; it does not trigger deletion or conversion of user data.

## Revisit and application-exit visibility (#36, #38, #39)

Adopt [Revisit](revisit.md) (#187) as an ordinary message sent with
`--deliver complete`, released into the existing receipt path when the Thread's
live Run would complete normally, or delivered immediately when none is live. A
held Run-completion receipt does not block subsequent ordinary input while the
Run is active (#391).
It replaces the #36 per-Run reservation, its commands, event kind, metadata and
limit; schema v24 drops that metadata. Existing
shutdown and [Thread browser](thread-browser.md) projections expose interrupted
latest Runs without adding a lifecycle state or automatically resuming work.

## Reply-expected messages (#194, adopted 2026-11-03)

Adopt [reply-expected messages](reply-expected-messages.md): a message sent
with `message ask` carries a per-message reply state on its existing receipt,
answered once by `message reply`, awaited with `wait reply_received`, and
reminded once at Run completion before it becomes `ignored`. The Turn's last
assistant text is the "end message", not a reply; public `answer_node_id` /
`last_answer` / `--final-answer-only` names are replaced without aliases.
`exec --result reply|turn-end|run-end` (default `reply`) selects the result;
an empty end message is a successful empty result (exit 0, not
Schema-validated), while a Turn ended by
Esc has no end message and exits 4 like a stopped Turn. No new table, worker or queue is added by this feature; human decision
requests share the bounded per-Thread inbox but are not model reply duties,
reminders or `ignored` outcomes. The cross-Thread human inbox uses the schema36
partial index and page-first keyset aggregation described in [reply-expected
messages](reply-expected-messages.md#thread-scoped-reply-inbox-262-unified-for-webtui).

## Interrupted tool groups (#37)

Adopt [tool-group recovery](tool-group-recovery.md): startup records original
interruption facts, repairs missing current-format results atomically (including
already-terminal Turns), and cancels unapplied shell-origin deliveries before
completing groups. It never repeats OS side effects. Saved real results and DAG
edges remain immutable; only the model replay projection places outputs next
to their calls and validates complete pairs before HTTP. No schema/protocol
version, worker, queue or dependency is added.

## 変えない責務

Rust / Ratatui / Crossterm / Tokio / bundled SQLite / sqlite-vec を使い、依存版は固定する。
UIのメインOSスレッドは描画・入力・メモリ上の状態更新を担当する。I/O、DB、join、キュー空き待ちは置かない。
共有async runtime、専用DB worker、有限blocking file workerを使う。
モデルのツールはshellだけで、履歴・送信・子・待機・添付の操作は同じ `shellboy` CLIへ集める。

Controlが受付・順序・所有を管理し、Storeが短いtransactionで保存し、Driverが要求を進める。
Frontendは保存済み情報から人向け表示を作る。別のジョブエンジン、常時監視poller、汎用遷移DSLを足さない。
Coreの背景移行通知は対象execution・解除理由・未実行取消件数という事実を渡し、人向け文言はFrontendが組み立てる。既存のin-process通知だけを使い、wire・保存event・実行状態は増やさない。
UIは既存のイベント・世代付き応答へリアクティブに追従し、表示用の時刻アニメーションも局所的に描画を要求する。
欠けた事実を作らず、未取得をidle、受付を完了、Turn完了をRun完了として表示しない。

履歴は不変DAGとThreadの採用経路を分け、summary/spillの出典と元の前後へ到達可能にする。
会話・回答・推論・要約は期限だけで自動削除しない。外部ファイルは参照し、履歴のためにコピーしない。
原文/anchor、保存済み割当、generation、取消しと遅着、永続互換の境界を維持する。

新しい型・表・event・worker・依存を加える場合は、既存責務では足りない理由と上限・終了責任を判断記録へ残す。
表数やソース行数だけでは過剰設計を判定しない。局所module分割や重複削減は通常のRust構成内で行う。

## 適用する値と契約

| 対象 | 適用する契約 | 根拠・影響 |
|---|---|---|
| TUIの観測経過 | 現在画面がTurnの活動を観測した単調時間。選択前・再起動前・未取得期間は含めず、復旧/Turn終端で停止。送信直後の時計は送信要求からのUIローカル経過 | [実行状態表示](tui-activity-indicator.md)、[UI](ui.md) |
| owner wait | 既定30,000ms、0は即確認、非負有限値。any、timeoutでも対象は生存 | [wait](wait.md)、[protocol](protocol.md) |
| 履歴semantic検索 | 既定10件、最大50件。ページcursorなし | [protocol](protocol.md)、[index](index.md) |
| 論理容量上限とsemantic閲覧 | 既存spaceの明示検索はquery embeddingを許可し、索引pauseを変更しない | [index](index.md)。新source/vector/jobの停止を維持し、queryの外部費用や物理disk/receipt別予算を免除しない |
| owner一覧 | 既定50件、最大200件 | [protocol](protocol.md)。cursorはscope/版/watermarkへ束縛 |
| owner本文取得 | 既定/最大64KiB、rawはraw bytesと専用decoder/cursor | [protocol](protocol.md)、[output](output.md) |
| docs検索/本文 | 検索既定10件・最大100件、本文既定16KiB・最大64KiB | [docs/RAG採用仕様](docs-and-rag-spec.md)。owner履歴検索の50件上限と混同しない |
| Thread session | 会話・要約のResponsesへThread UUIDのheaderを既定付与。本文prompt_cache_keyは任意・既定無効。embedding/一覧へ自動付与しない | [model HTTP](model-http.md)、[config](config.md) |
| Prompt caching (#127) | 共通のキャッシュの目印を既定で送る（`prompt_caching=false` でopt-out）。Messagesは最後のtool・system・末尾のShellboy通知（event・保存済み文脈行）の手前の会話末尾に5分の `cache_control`（最大3個）。Responses/Chatは新規送信なし | [model HTTP](model-http.md#common-cache-hint-127)、[config](config.md) |
| Turnの文脈行 (#183) | `Shellboy context v1` は要求ごとに末尾へ付け直さず、kind=`context` の履歴nodeとして保存する。初回観測、設定変更、または選択経路から外れた後に追記する。現在のRun/Turn IDは直近の `turn_started` eventで確認する。同じTurnの連続要求は厳密な追記 | [replay cache](replay-cache.md#turnの文脈行183)、[model HTTP](model-http.md#common-cache-hint-127) |
| 要約要求usage (#133/#303) | manual/closed/activeの単一要約要求でproviderが報告したinput/cached/cache_creation/outputを `app_meta summary.usage.*` に圧縮単位で保存。未報告は不明のまま。map/reduce別request/cache/segment情報は廃止。`usage get` の `compaction` と `compact list` の `metrics.summary_usage` で会話要求と分けて表示 | [compaction](compaction.md#limits-and-readback)、D-020/#303 |
| 接続先/モデル | Responses proxy経由、利用可能モデル・context長・価格の内蔵カタログなし | [models](models.md)、[model HTTP](model-http.md)。特定proxy製品への実装依存なし |
| 再試行 | Failure-driven: no pre-POST estimate. First transient failure retries unchanged; eligible second failure reduces maximally. Explicit context overflow reduces immediately. All resends share the configured consecutive budget (default eight); success resets it. | [failure-driven reduction](failure-driven-reduction.md) |
| HTTP期限 | 接続確立は固定30秒。Responsesは要求開始からheader受領まで接続別120000ms（正整数）、header後の受信停滞600000ms（0で無効）、embeddingは全体60000ms、モデル一覧は全体設定と20000msの短い方 | [model HTTP](model-http.md)、[config](config.md)。timeoutは索引の既存retry/pauseへ渡す。生成全体期限は追加しない。会話の停滞timeoutは再試行条件に従う。要約/索引/RAGの再試行は変更しない |
| ストリーム完了 | 検証済み最終responseを採用。途中との差分は診断・保存だけとし、差分だけで復旧待ちにしない | [model HTTP](model-http.md)。ツールは最終responseの採用成功後だけ実行し、失敗時の受信本文も保存・参照可能にする |
| Unix IPC | XDGが利用不能でも専用0700一時領域を自動用意。接続両側でpeer uidを照合 | [protocol](protocol.md)。モデルshellはSHELLBOY_SOCKET、人CLIはendpoint.jsonで接続。通常の一時候補は保存先祖先に依存せず、最後の保存先候補は保護された祖先を要する |
| origin | 発行元の誤識別防止。OSユーザー隔離やpermission engineではない | [control](control.md)、[operation](operation-observability.md)。tokenを表示/モデル入力/保存結果へ複製しない |
| receipt | 観測はreceipt不要で再観測。変更/waitの同ID/同要求は保全中結果、異要求はconflict。24時間経過保守/圧迫で結果だけを回収し同IDを期限切れにする。pending/参照保護を維持 | [operation](operation-observability.md)。保存outcome8MiB/operation receipt256MiB、事前予約・旧terminal回収・receipt不要status照会 |
| AGENTS読込 | 新Turnごとに有限file workerで本文を読み直す。同Turn retryは保存済みsnapshotを維持。送信時だけ実snapshot pathを安全に示す1行を本文先頭へ付け、本文/hash保存・優先順位は変えない | [control](control.md)。mtime/size一致の内容変更も反映する。ファイルの原子的snapshotは保証しない |
| Unix shell起動のfd headroom (#450) | `ShellSupervisor`構築時に1回soft `RLIMIT_NOFILE`をhard範囲で1,024に設定。開始受付で `open + 起動追加10 + IPC予約(現在の接続上限: 69 + 4 × live handler slot数, #738) <= soft`（macOSは`kern.maxfilesperproc`との小さい方）を生存値で検査し、不足は`invalid_state`/`descriptor_budget`、実行はfailed・reason `descriptor_budget`。Windowsは対象外 | [shell設計](shell.md#descriptor-headroom-at-shell-start-450)、[protocol](protocol.md)。permit・queue・設定・status項目・process/memory上限なし |
| shell stdin EOF | 既知の閉鎖済みstdinへのEOF再送は`invalid_state`で拒否される。未知IDやwriteの閉鎖済み入力への送信は別に検証 | [shell設計](shell.md)。acceptedは新規閉鎖・送信・shell終了の証拠ではない |

接続ごとの `ssl_verify` は既定true。明示falseだけHTTPS証明書検証を無効化し、会話・要約・embedding・モデル一覧へ一貫して適用する。

設定の正本は [設定設計](config.md) と `src/config.rs` の検証済みschema。
起動引数 > `SHELLBOY_DATA_DIR` > TOML > OS既定（接続CLIはTOMLを読まない）。
存在する不正設定を黙って無視しない。接続・モデル・embedding未設定は捏造せず、必要な操作だけを開始前に拒否する。
例示URLやmodel名は製品の既定接続ではない。

## 合意済み拡張と責務の置き場所

次の機能を採用する。設計の存在は、現在のsourceでの検証成功を意味しない。

| 採用対象 | 適用する設計 | 境界 |
|---|---|---|
| 設定と状態 (#534) | [状態の保存先と反映時期](state-policy.md) | 変更者で保存先を、途中で変わる影響で反映時期を決め、理由を表に記録する |
| Markdown、コード強調、リンク、構造化出力 | [TUI表示](tui-presentation.md)、[popup共通基盤](tui-popup-framework.md) | OSSを利用。会話欄へ管理JSONを流さず、原文/完全値は別導線で保持 |
| 親子Thread一覧・一覧からの削除・タイトル・モデル選択・入力補完 | [Thread一覧](thread-browser.md)、[models](models.md)、[composer](composer.md) | 系譜とRun所有は別。Threadとモデルの取得/変更は既存操作を共用 |
| activityとスクロール | [activity](tui-activity-indicator.md)、[scroll](tui-scrolling.md) | Turn/Run/背景処理を区別。自動圧縮中は既存app_metaの一時witnessを投影し、新規lifecycle・表・workerは追加しない (#165) |
| raw期限とcanonical検索 | [index](index.md)、[gc](gc.md) | raw期限/encoding変更はtool_rawだけを無効化し、保存済み引用/添付パスを期限で検索から消さない。旧欠落分の暗黙有料再構築はしない |
| 添付所属・順序 | [添付provenance](attachment-provenance.md)、[attachments](attachments.md) | 元source/要素位置を維持。後のmessageへ付替えない |
| `thread export` / `history.export` (#344) | [Thread export](thread-export.md) | Read-only live paging over retained nodes and tombstones; the CLI publishes a complete JSONL file. |
| `thread import` / `thread.import` (#345) | [Thread import](thread-export.md) | Bounded atomic import into a new Thread; source identities are provenance and never replay authority. |
| 履歴filter・provenance・直接関係 | [検索と関係](search-and-relations.md) | DB順位付け前filter、L2距離、採用経路と生成元を区別。無制限DAG探索は追加しない |
| 削除影響・操作追跡・実行context | [全体](observability-and-deletion.md)、[削除](deletion-impact.md)、[操作](operation-observability.md)、[context](execution-context.md) | 読取りの判定材料。reclaimable容量や未記録時刻を捏造しない |
| docs・独立RAG | [採用仕様](docs-and-rag-spec.md)、[実装設計](docs-and-rag.md) | docsはowner/API不要。RAGは別store。履歴は明示read-only scope、生成モデルなし |
| 現在の作業状態・実行との関連・回復導線 | [work observability](work-observability.md) | 既存保存情報のprojection。statusはdurable_onlyでOS生存/独立RAGの統合snapshotではない |

Thread artifacts are versioned metadata only; see [Thread artifacts](thread-artifacts.md). They follow the
[opaque external strings principle](../development/decisions.md#opaque-external-strings-2026-11-20).

PTY、MCP、permission engine、pipeline、Windows本体からのWSL直接起動、
常駐する所有外Run、モデル価格カタログ、RAG内部でのLLM生成は採用対象に含めない。
Shellboy CoreにはWeb UIを含めない。ブラウザ向けのclientは同一マシンの外部IPC client/bridgeとして扱う。
Thread archiveは#222 stage 1としてmainに実装済み。将来一般的なskill対応と衝突させず、同梱ガイドのコマンド名は `docs` とする。

## 人向けの状態と復旧契約

通常画面は [User Guideの概念対応](../guides/user-guide.md#conversations-and-work-states) に従い、
内部IDを常に読み解く必要がない表示にする。詳しいID・原文・理由を失わない。
現在の処理と、過去に選択した管理結果の参照対象は別に保持する。古い結果を開いても現在の停止/復旧対象は変えない。

復旧待ちでは対象、理由、保全済み本文/受付、未確認の副作用、次の操作を示す。
同じTurnの明示retry、人間の新指示、停止を区別する。既存経路はF8のRun再試行、CLI `run retry`、
Ctrl+Cの現在Run停止、CLI `run stop`。TUIの `/retry` を現在の復旧待ちRunへのRunRetry、`/stop` を現在Threadの優先停止へ写す短い入口とする。
公開CLI契約・コア状態は増やさず、対象を別Threadの管理結果から継承しない。

設定変更や時間経過だけで復旧Turnを自動再開しない。通常の機械messageは人間の明示再開の代わりにならない。
再起動は実行の再開ではなく、前回の状態・不確実な結果を保存し、新指示で新Run/Turnを作る。
「retryではツールは絶対に再実行されない」と約束しない。確定済みtool resultは再利用し、不明な副作用を自動で再実行しない。

## 資源と受入の境界

有限queue・cache・出力・要求の予算は各対象設計と設定schemaに従う。cacheの合計をRSS上限と称さず、SQLite・allocator・進行中HTTP等を区別する。UIはDBやキュー空きを待たず、受理済み操作の所有と終了時の解放を維持する。

新しい公開操作・永続表・Core event・worker・queue・依存を加える場合は、既存責務では不足する理由、代替案、上限、所有者、寿命、終了時回収、互換を対象設計へ記録する。新しい汎用frameworkや状態機械を局所整理の目的で導入しない。

受入は [検証状況](../validation/acceptance.md) で実施と未実施を分ける。改名前の全件チェック、過去の私的ログ、合成mock、手順の記述を、現在のsourceの全環境成功として扱わない。強制終了後の孤児完全回収、外部ファイルの過去実体復元、全OS・モデル・介入順序の網羅は保証しない。実機のないOSや端末は未実施とする。


Issue #16〜#18の範囲選択・明示spill/summary・prefix/途中omit・復元は[圧縮と採用](compaction.md)に従う。共通のgroup境界検証と既存replacement/Thread経路を使い、原文を削除しない。Thread getの`context_usage`は直近成功usageと現在経路の概算を区別し、キャッシュhitや将来の受入可能性を保証しない。

Issue #19の削除確定と後片付け警告は[Thread一覧](thread-browser.md)、#20〜#22のsource除外・hybrid準備状態・独立RAGの状態投影は[Docs/RAG設計](docs-and-rag.md)、#23の抜粋制限とpayload_charsは[履歴検索設計](search-and-relations.md)に従う。独立RAGの除外列以外に表を増やさず、会話Coreの操作・worker・event・queueは追加しない。

Issue #24の内部形式変換の廃止と原本付きingestは[Docs/RAG](docs-and-rag.md)、#25/#26の末尾採用・CAS・DB v10の索引は[経路とhot query](history-adoption-performance.md)、#27/#28の有限readonly検索と出力通知は[readerとwait](history-search-readers-and-waits.md)に従う。新しい一次情報の表や汎用pool/ジョブengineは作らない。独立RAGはschema 4へ前進し、会話DBのmigrationとは分ける。

Issue #29/#30のrender-unit再利用、可視範囲の幅再描画、有限outboxとUI専用購読は[描画・配送設計](tui-render-delivery-performance.md)に従う。layout予算は既存合計を維持し、重要結果は最新状態へ集約しない。新しい永続表/worker/event型は作らず、有限UI channelの所有とpriority終了経路を明示する。

English is the default documentation language. Unsuffixed guides and the bundled docs catalogue are English; only the User Guide has a Japanese translation (`user-guide.ja.md`), and the Agent Guide is English only. See [documentation language and the UI evaluation](documentation-language.md). The UI remains unchanged; the bilingual UI recommendation is a future implementation proposal, not a current configuration contract.

Issue #34 adds early maximum safe reduction, an explicit-hint-only pre-POST
check, and keyword `rag search --scope history:THREAD`. Semantic history and
scoped RAG reuse the selected-path plus completed-replacement-source scope.
Membership in that scope and membership on the current selected path remain
separate. Original nodes are not deleted. Automatic reductions have no numeric
target (`target_tokens: null`); manual edits retain their explicit target.

HTTP attempt diagnostics record body-source consumption, header elapsed time,
receive phase and known pool generation. Source consumption is not proof of TCP
write completion or peer receipt; exact socket reuse remains unknown. A failed
pool generation is retired for future requests, without claiming immediate
closure of existing concurrent HTTP/2 requests. Repeated known-incomplete body
sources stop automatic retries. No new persistent state, table, worker, queue
or dependency is introduced.

Issues #44/#45 share the saved activity classifier between the paged Thread
list and conversation footer, and expose read-time live-shell duration plus
latest retained output time on shell get/status. Native lifecycle state and
terminal monotonic duration are unchanged. See [Thread browser](thread-browser.md),
[shell](shell.md) and [work observability](work-observability.md). No table,
worker, poller or migration is added.

Issue #46 adopts [measured CI test performance](ci-test-performance.md): preserve
all native test identities and assertions while reducing repeated integration
linking and fixture-only commits. Keep native timing evidence distinct from
policy tests and do not add product machinery for the test runner.

Issues #42/#43/#55 adopt [index operations](index-operations.md): saved pause
observations and recovery UI, deterministic bounded embedding batches, and
explicit dimension rebuild/probe using existing spaces/app_meta/workers.

Issue #51 adopts [explicit instruction references](agents-reference.md): one
reference per Thread, strict explicit-path validation, atomic settings and
next-new-Turn notification without altering same-Turn snapshots.

Issue #49 adopts [standard usage measurements](usage-accounting.md): persist
validated standard numbers only and read legacy large usage through guarded SQL
scalar extraction. Task-boundary cleanup is Agent Guide guidance, not Core automation.

Issue #186 adopts [request input byte accounting](input-byte-accounting.md):
measured UTF-8 bytes of each attempt's sent body by source, tagged before
dialect conversion, summing exactly to the body length, saved in the attempt
manifest and read by `usage get`. No token estimate per category; TUI display
awaits approval.


Issue #53 adopts [interrupted message recovery](message-recovery.md): persist
path-admission facts, share terminal repair, and recover known unadmitted input
only at an authorized explicit resume. Ambiguous historical admission remains
visible and requires explicit restoration; original assignments remain immutable.
Issue #56 adopts [tool cancellation reasons](tool-cancel-reasons.md): distinguish
failed prerequisites from released waits using saved facts without changing
execution policy or adding an automatic background timer.

Issue #52 adopts [pending messages and human Turn interruption](pending-messages.md):
one reactive saved queue with paired history reads, per-message cancellation,
durable draft correlation, explicit foreground release and a Turn-only human
interrupt. Full Run stop remains separate; automatic timed backgrounding is deferred.

Issue #47 adopts [saved usage totals](usage-aggregates.md): indexed read-time
SQL over saved attempt states/standard usage and saved Run/model/shell timing,
first measured at synthetic scale. All-time only; unrecorded summary/embedding
coverage is explicit. No schema, producer observation or persistent totals are
added unless measured slowness justifies a separately approved minimal follow-up.

Issue #58 adopts [reactive history retention](tui-history-retention.md) before
the independently reviewable conversation redesign increments tracked in
[the #41 plan](../development/issue-41-plan.md). Follow ownership, finite visible
working sets and paid-text hydration remain invariants throughout those changes.

Issue #41 adopts [conversation redesign](conversation-redesign.md) in independently
usable increments following #58. The delivery ledger includes G operation/forms
requirements added through6519745314. Adoption does not claim all increments implemented.

## #50: factual reduction

[Failure-driven reduction](failure-driven-reduction.md) supersedes the estimated
75k/hint preflight and once-per-Turn policy in older compaction/retry sections.
Only failure facts activate automatic reduction; all resends share the normal
consecutive retry budget. Context edit sizes are characters, never token estimates.

## Message sender facts (#59)

Adopt [sender inspection](protocol.md#message-sender-inspection-59): expose
credential-free receipt provenance and optional bounded self-asserted labels.
Absent historical evidence stays unknown; new external CLI is not called human.
Labels have no authority. No schema migration or conversation rendering change.


## Finished draft submission copies (#60)

Adopt the body-free receipt binding and terminal-copy lifecycle in
[pending messages](pending-messages.md#terminal-submission-copy-retention-60).
Conversation schema stays14. Unknown/submitting copies and cancellation archives
remain protected; autosave/restore fences survive admitted/cancelled copy disposal.


## Noninteractive exec client (#65)

Adopt [exec](cli.md#noninteractive-saved-work-exec-65) as a composition of existing
owner operations and local bounded subset validation. No Core execution engine,
owner auto-start, provider structured-output dependency, table/worker/queue or new
crate. Ordinary history.read stays unchanged; its optional end-message-only read projection (`--end-message-only`)
has an independent cursor scope and supports exact saved end-message validation.

Issue #303 supersedes the historical Issue #73/D-015 bounded map/reduce
contract. Closed, manual and active summaries use one typed request and one owned
transactional adoption path; `segment_chars`, `reduce_rounds`, request budgets,
per-part cache generation, and stage-specific usage fields are retired. Configuration
remains strict and rejects those removed keys. The applied migration 43 removes
per-Thread segment/reduce columns without archiving or translating their saved
values. Existing history, receipts and usage JSON are not rewritten. Values
already removed by that migration are not recoverable from the current schema
alone; any preservation or recovery change requires a separate authorized
forward migration. Migrations 40–43 remain immutable. The former owner-wide automatic threshold and summary-size fallbacks are removed;
connections and Threads use their existing next-Run precedence over built-in defaults. Historical `history read --parts` remains read-only for existing saved
cache records; current summaries neither create nor consume map/reduce parts.


## Automatic indexing kinds (#254)

Automatic indexing takes in the node kinds listed in `indexing.auto_kinds`
(default user, summary and assistant_response) and no others; explicit commands add kinds for chosen
Threads with `--kind`. Existing vectors and queued jobs are untouched, no table,
queue or worker is added, and search reports the kinds that semantic coverage
omits while `rag search --mode keyword` covers every kind. Details are in the
index design (automatic indexing targets), configuration design and protocol.

## Additive index-status projection defaults (#71 review)

The user-approved #71 review permits serde defaults for the additive
IndexStatus.auto_history and held_auto_history response fields only. This is a
narrow exception to the earlier no-old-owner-field-defaults rule, not a general
Core compatibility parser, schema fallback or request-format downgrade.
Configuration still defaults auto_history to true; an absent response bool
uses the requested serde default false, not an inferred owner setting.


## Saved readback (#75)

The adopted CLI contract now includes compact list, latest retained compaction in
thread get, usage get half-open start-time periods, and cross-conversation shell
list with bounded snippets and cursor pages. These are receipt-free saved facts,
not provider calls or permission grants. Active-state shell filters use the
existing active partial index before the historical candidate limit (#304), so
newer terminal history cannot hide old active work. Other history/filter and
cursor/redaction bounds remain unchanged. Heavy reads use the shared finite
presentation pool and read-only WAL snapshots. Schema 15 adds four justified
indexes, not tables/workers/queues; see storage and CLI designs for costs, boundary
semantics and explicit retention/unknown coverage. Use a matching owner and CLI.

## On-demand owner memory (#80)

Adopt the [CLI owner memory observation](cli.md#on-demand-owner-memory-80) and
[wire routing](protocol.md#owner-memory-observation-80). Existing budgeted cache
accounting and native OS facts are observed only on request, outside the DB worker.
Unknown values remain unknown; no cache cap, schema, worker or work queue is added.
F8 presentation and untracked allocator/request-copy investigations are separate.

## Bounded Thread observations (#74)

Adopt [Thread observations](thread-observation.md) for cursor-bearing Thread
settlement waits and separate own end-message (`last_end_message`)/received-input projections.
The existing Run, recovery event, receipt and Turn facts remain authoritative;
root recovery retains the existing event without parent delivery so resume does
not erase an unobserved transition. Schema16 adds lookup indexes, not tables.
No new worker, queue or model-facing tool is introduced.

## External Shell Error Catalogue (#72)

Adopt [the external catalogue](error-catalog.md) for explicitly built, sanitized,
rebuildable failure statistics and observed recovery associations. This is an
optional script, not Rust Core, UI, an owner worker, automatic guidance or LLM
processing. Conversation data is read-only; derived data has independent bounds.

## Guarded Thread Deletion (#122)

Adopt the optional bounded target marker and transaction-local comparison in
[deletion impact](deletion-impact.md#guarded-target-set-deletion-122). The current protocol (see the CLI reference) is in force;
`thread.delete` adds no mandatory request field. #244 and #275 advanced the handshake earlier. Marked execution never falls
back to unbounded selection; incomplete or different targets return typed preview_stale before
mutation. Legacy unmarked behavior and existing Run-state checks remain. The UI
uses a fresh preview and new confirmation after stale rejection, never an
automatic deletion retry. No schema/queue/worker is added. Changed events do not
invalidate an open deletion or index confirmation (#257); the owner's marker and
live-Run check at write time is the guard. Queued-input cancel (`/queue` D/A) needs no
Y; the text stays in `/restore list`, and a reply duty is not restored.

## Display language and terminal width foundation (#139 / #35 stage A)

`[ui] language` accepts `"en"` (default) or `"ja"`. Other values fail
configuration validation; the OS locale is not a selector. The typed UI message
boundary resolves complete messages, including typed arguments and language-
appropriate plural forms. Stage A migrates the force-quit confirmation and the
terminal-width diagnostic as examples; other screens remain for stage B. It does
not translate or rewrite model/user content, saved data, protocol values or CLI
output.

Unix sessions use one application-owned terminal input reader. Windows retains
native console input without VT capability queries; unsupported observations
remain unmeasured rather than exposing query replies as native keystrokes.

At every Unix TUI startup, send terminal width, DA and keyboard enhancement queries
before the first frame without waiting. A common capability-probe mechanism
represents each capability as `Unmeasured` or `Measured(value)`; the input
reader consumes matching replies only for outstanding queries, at most one per
query, and never filters bracketed paste. Cursor reports must match the probe
row, not the row encoded by modified F3. A measured layout change causes one
redraw. Until a valid measurement, use conservative fallback glyphs and widths.
Keyboard enhancement stays off until confirmed; silence does not imply support.
There is no `ui.ambiguous_width` setting. Strict configuration parsing rejects
that removed key; users must remove it from existing configuration.

Shellboy's own layout uses the observation; unknown reserves two cells for
ambiguous characters, and emoji sequences reserve their component widths.
Ratatui remains unmodified and uses its default widths, which can differ from
Shellboy layout on some terminals. Generated application decorations use their
original glyphs only when ambiguous width is measured as one column; with two
columns or an unknown observation they use width-invariant ASCII alternatives.
Generated Markdown borders are marked separately before any fallback conversion,
so user/model text is not rewritten. Emoji alert icons use conservatively
computed Unicode widths. Source positions, copying and persisted values retain their original
contents. See [the stage A design and stage B slices](ui-language-stage-a-draft.md).

Unix IPC namespace selection (#163) retains the existing protected temporary
bases first and may use the validated private data directory as the final base.
Failure exposes bounded reason/count/errno summaries without filesystem paths;
see [protocol](protocol.md). Windows named-pipe selection is unchanged.

## Usage-limit retry cutoff (#188)

For an explicit provider `usage_limit_reached` reset, compare the reported reset
time with the complete remaining automatic retry schedule. If reset is later, go
directly to existing recovery wait; if shorter, keep ordinary retries.
Missing/invalid facts do not change current retry behavior. Recovery uses the
existing reason/message and symbols. No guessed reset or automatic provider switch. See [model HTTP](model-http.md).
The saved fact has two sources: an HTTP attempt's error body, and an agent
handler's failed `agent.turn.finish` with the `usage_limit` failure reason
(#737, [external agent backends](external-agent-backends.md#failure-reasons-620-726-737)).
The cutoff compares only the HTTP source's reset with a retry schedule; a handler
reports no schedule.

## One retry at the saved usage-limit reset (#321)

The existing owner maintenance deadline includes the earliest eligible saved
`usage_limit_reached` reset. The shared `run.retry` writer rechecks the saved
live Run and parked Turn at admission, consumes that reset in the saved reason
and records `recovery_resumed` with actor `owner` for an automatic admission.
Manual admission also consumes the reset. A second limit can arm only a newer
future reset. An unknown reset, explicit stop, or superseded wait does not arm.
Automatic paths do not resend or probe before the saved reset. An explicit human
retry may reach the provider early; it does not clear the saved connection limit
until success. There is no automatic provider switch, second timer, or
continuation for remaining held messages beyond the existing one-batch limit.
Startup and graceful shutdown preserve eligible parked waits, not in-flight
attempts; a preserved overdue wait is eligible once at startup. Turning off
`recovery.auto_retry_usage_limit` retains the old manual-only lifecycle.
The same path serves both sources of the saved fact (#737): an agent Turn whose
handler reported a future reset is parked with `details.usage_limit` and is
resumed once at that reset, with the same setting, consumed marker and
admission recheck; an agent Turn whose reset is unknown, past or invalid is not
armed and stays in recovery for a person. A wake Turn settles `failed` and never
arms. An HTTP connection's shared gate has no agent counterpart.

## Connection model lists (#319)

Core filters `model.list` at the common response boundary with the selected
connection's loaded `models.include` then `models.exclude`. Matching uses only
case-sensitive `*` and `?` wildcards; invalid patterns fail config validation.
`connection.test` is a separate diagnostic and reports the unfiltered provider catalog.

## Configuration read and write (#266, 2026-11-07)

`config.get`, `config.set` and `config.adopt` are owner operations; `config init` and `config check` stay standalone. `config.set` stages only the named edits against the current live generation. A hand edit is read-only until `config adopt --expected-hash HASH` explicitly publishes the file's live settings. Both publish under the existing write guard and hash fence. Readback distinguishes pending values and their application boundary.
Credential values never leave the owner, `default_connection`, `default_model` and non-embedding connection changes apply live (every other change, including the embedding connection, requires a restart) and there is no standalone edit path. Shared instructions are owner-held global layers, not live TOML settings. See
[config](config.md#reading-and-changing-through-the-owner-266) and
[protocol](protocol.md#reading-and-changing-the-configuration-file-configget-configset-266).

## Stored keys and connection test (#269, 2026-11-07)

Stages A and B of the owner-side connection setup are adopted: `credentials.set` / `credentials.clear` keep an API key
per connection in `credentials.toml` beside `config.toml` (plain text, `0600` on Unix, never returned or logged), the
environment variable wins over the stored key, and `connection.test` defaults to one model-catalog GET. An explicit `--post-model MODEL` opts into one additional conversation probe (#386).
`config.get` states each connection's key source (`env` / `stored` / `none`). No table, worker, event, queue or
dependency is added; no migration. Stage C (applying `connections` changes without a restart) is implemented; see
[decisions](../development/decisions.md#d-269-connection-setup-stages-a-and-b-2026-11-07). See
[config](config.md#stored-api-keys-and-connection-test-269) and
[protocol](protocol.md#stored-keys-and-connection-test-credentialsset-credentialsclear-connectiontest-269).

## #276 post-v0.11.0 revision

Runs own shells, not Runs. Thread hierarchy is organizational, admission is independent, stop does not cascade
across Runs, and child lifecycle notifications/owned-child rows are removed. Delegation uses an expected reply and
normal message delivery after the sender Turn ends. Explicit wait conditions remain observations without a
resource/cycle graph. Direct waits on the invoking Run/Turn/shell, or a `thread_settled` condition including the authenticated caller Thread, return `self_wait`. Thread-get has one recipient-tagged pending reply list. Shell ownership,
Thread parentage and Run-end unanswered reply reminders remain. Adopted revisions in the control/wait/reply/UI
specifications supersede earlier Run ownership rules; no legacy compatibility branch is retained.

## Selected request-history inspection (#284)

The adopted [CLI inspection contract](cli.md#selected-request-history-diagnostics-284)
distinguishes recorded active missing outputs, interrupted history and invalid or
unresolved associations through existing invalid_state details. It preserves one
read snapshot, saved-prefix scope and normal strict replay. No private-incident
cause or automatic repair/retry is established by this change.

### #296 Candidate: Opt-In Saved History Items

`history.window` accepts optional `items: true`; the default false preserves the
existing window fields and omits all per-node item projection fields. Existing
selected-path ordinals, anchors, revision checks and 200-node paging remain the
rewindow mechanism. There is no new operation, item cursor or reconstruction API.

Opt-in nodes expose `items`, an ordered array of saved typed items, or null with
`items_unavailable_reason: "response_budget"`. Text items carry opaque canonical
`item_identity`, authoritative `text` and required `text_complete`. Tool call/result
items expose verified `execution_ids`, never argument/output JSON as prose. A delegated step's tool call also carries an optional bounded `display { description?, argument_excerpt? }` from the display outline's argument extraction; native calls and all results do not ([#729](protocol-versions/131.md)). Readable reasoning (#299) uses `reasoning_text { item_identity, text,
text_complete }` only for non-whitespace strings in exact saved
`assistant_response.output[].type = reasoning` leaves: `summary[]` parts tagged
`summary_text`, then `content[]` parts tagged `reasoning_text`, preserving order
within each array. Each qualified leaf appears once under its exact JSON pointer;
there is no duplicate parent marker. Text is copied unchanged (no trimming), with
the same UTF-8 prefix and response-byte accounting as ordinary text. Whitespace-only,
empty, encrypted-only or unsupported reasoning remains `reasoning_unavailable`.
All `provider_opaque` envelopes, including Anthropic thinking, remain unavailable
reasoning without inspecting their block. Internal compaction extraction does not
confer public history authority. Ciphertext, signature, arbitrary extra fields and
redacted data are never serialized as reasoning. Readable reasoning is Work,
explicit-open/default closed, and excluded from tool counts/status.
Unknown/pruned/legacy content becomes explicit `unavailable`, not guessed text.
Empty text is a body/group boundary. Reasoning markers are transparent to grouping;
unavailable markers partition unknown content. Tool sequences may span nodes until
body text. Revision is provenance, not part of item identity.

Adopted policy limits (not performance measurements): node source 1 MiB checked
before Rust payload materialization, each text item's UTF-8 prefix 16 KiB, verified
execution links 8 per item, response sum of item text 4 MiB. Truncation never splits
a codepoint; `text_complete: false` does not offer fragments or reassembly. Each
node array is atomic. First node exceeding response text budget and all later
ordinary window nodes remain present with null items and response_budget; rewindow
from that first node's existing ordinal. Missing/untrusted size metadata never falls
back to raw body retrieval. Response budget is decoded item text, not a new encoded
JSON budget.

The existing Store::execute read_lane dispatch (control/db.rs:455) sends
HistoryWindow through inspection_work/open_inspection: an existing read-only,
query_only connection and caller transaction, not the writer queue. Classification
and the actual branch must be traced together. Earlier candidate source reports
claiming this operation used the shared writer were incorrect and are superseded
by this source correction. Claude1528 permits existing-route reuse; no new
reader/executor/deadline or migration is introduced. Publication/owner-read gates
remain separate; agent shells never install/signal/restart/rollback owner4140.


### #298 Bounded Structural Tool Descriptors

The approved initial increment extends existing ToolCall/ToolResult, without a
reader or schema migration. Canonical node/leaf identity and verified execution
links are unchanged. The sole qualification/availability/budget table is in
`docs/development/issue-298-structural-tools-plan.md`, Fixed Proposed Wire And
Budget Table (adopted). Current saved typed call name/call_id, and result call_id,
are explicitly public structural authority. No result name is inferred. Arguments,
output, extras and provider_opaque never qualify names, IDs or descriptions.

Descriptor per-field closed availability is available/missing/invalid/field_budget/
not_applicable; invalid and overbudget strings are omitted atomically, never
truncated. Exact names use <=256 ASCII nonwhitespace/control bytes; call IDs use
<=256 UTF-8 nonempty bytes. This syntax validator is not a secret detector.
Descriptor availability differs from detail_availability: execution_linked means
only actual existing verified IDs route to the execution resource, not that output
is retained; zero-exec items report unavailable and remain visible.

Both available descriptor strings are counted in the existing shared 4 MiB
text/reasoning response ledger. Existing 1 MiB source and atomic node/deferred
suffix policy remain. #274 spill links/pages/truncation stay unchanged; there is no
call-ID global join, adjacency/prose association, generic reader or body recovery.

### Bounded Scope Identity (Forward Source Repair)

Automatic input-usage facts use one framed SHA-256 identity for the exact
connection/model name tuple. Provider-facing names are unchanged and acquire no
internal 256-byte restriction. Runtime facts recognize format v2 only. Forward
migration 46 converts valid v1 facts inside the existing startup migration
transaction, preserving scope/boundary counters, first-known usage (including
zero), unknown usage, attempt and reset provenance. Historical nonempty IDs of
at most 256 UTF-8 bytes are not required to be UUIDs. Invalid or non-TEXT raw rows
remain byte/type-exact and invalid, not reset or silently treated as zero. SQL
failure rolls conversion and its migration checkpoint back together. This does
not authorize installed data migration or solve the separate ordinary-response
failure-domain isolation work.

See [instruction layers](protocol-versions/79.md) for runtime resources and precedence.
