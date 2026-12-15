# 履歴の保存と採用経路

採用設計。フォーク、DAG、原文参照、履歴選択と公開読取り契約を具体化する。由来となった初期履歴・CLI仕様は非同梱。

`node` はIDを再利用しない追記履歴、`edge` は会話接続、`thread_path` はThreadが採用する正確な順序である。分岐DAGをcursorから逆探索して経路を推測しない。`append_node` は呼出し元transaction内でnode・前cursorからのedge・path・cursor・selection revision・GC root revisionを一括更新する。既存IDへの上書き/置換は行わない。会話と出典は別関係に置く。

モデル応答は `assistant_response` nodeのJSONに元のoutput配列とmetadataを保持する。個別tool resultは `function_call_output` を持つ後続nodeにする。`group_id` があれば保存されたtool_group/tool_call/tool_resultと対応させる。forkは指定nodeまでのprefixを共有し、未対応callが一つでも残るprefixは拒否する。これにより全call/全resultを分断しない。前の正常な境界へ黙って丸めない。副作用と実行中processは引き継がず、親Runも停止しない。

forkはcwd/AGENTS参照/profile/model/effort/reasoning境界と採用replacement参照、選択中経路に由来するattachment参照をコピーする。node本体は共有し、attachment実体はコピーしない。相対cwdは親cwd基準で字句的に絶対化する。任意cwdだけが指定された場合もAGENTS.md参照は親から継承する。明示agents指定は下記#51契約に従って上書きする。元Threadの後続追加・採用変更はforkへ反映されない。fork自体のparent_thread_idは系譜でありRun所有辺を作らない。

`select_path` は圧縮採用などのための低水準transaction関数。expected selection revisionをCASし、node存在・重複なし・DAG循環なしを検査し、必要な新edgeを追加してpath/cursorを差替える。summary→既存suffixは正当なDAG接続として受け入れる。replacement/source作成と全group境界検証は呼出し元の同transactionで行う。

公開listは最大200件、抜粋512 Unicode文字。cursorはscope/thread/selection revision/初回watermark/次ordinalに結び、採用経路変更で失効する。本文getは最大64 KiBのUTF-8文字境界で分割する。limitが次の一文字のbyte数より小さければinvalid_argumentとし、無進捗cursorを返さない。本文cursorはnode/payload revision/encodingに結び、encoding変更は専用エラー、payload tombstone化はcursor_expiredとなる。rawの再デコードはshell出力取得側の責務で、JSONの会話本文に任意encoding変換を装わない。

自然言語本文は既知のtext/content/output/summaryから抽出し、encrypted_content/ID/未知拡張を自然言語として取得・索引化しない。元JSONはDBに保持し、モデルreplayで使う。`get` は本文ページと置換出典・会話の前後IDを返す。payload欠落は空の成功本文だけで隠さずtombstone_reasonを返す。参照一覧は件数上限を超えれば明示input_limitとし無断truncateしない。

GCは別の実装段階。会話・推論・要約の期限削除は導入しない。Thread削除後も共有pathと有効なreplacement sourceは到達性rootとして保護する必要があり、単なる「親Thread削除＝node削除」にはしない。本モジュールはroot revisionを更新し、GCが別laneで無検証deleteすることを認めない。

## 検索本文の正本（R2-5）

自然言語本文/role/Unicode offsetは既存 `history::payload::visit` が正本で、text_of_payload・presentation・frontendは引き続きこれを使う。重複walkerを追加しない。indexとRAGが共有する検索用body labels（answer/reasoningの元output ordinalを含む）と既知添付pathの抽出は `history::search_bodies` へ移す。自然言語抽出・検索対象kind/opaque除外・添付path metadataは意味が異なるため、一律に全JSONを歩くwalkerへ統合しない。raw本文取得/寿命とattachment_ref表のpath取得は各reader側に残し、UIのBlockKindはhistoryへ持ち込まない。保存原文・本文文字列・span・課金対象は変更しない。

## 本文readerの行decode（R2-6）

history read・index source・standalone RAG nodeは、既にpayloadを読むreaderとしてcrate内NodeRowを共有する。named fieldはkind/payload/revision/body_hash/deleted_reasonで、共通decoderの列対応を一箇所に固定する。history readのprojectionは未使用body_hashをNULLにし、従来読まなかったhashの不正型で失敗しない。各readerのNULL/tombstone判定、revision cast、本文size limit、JSON parse、エラー公開は各境界に残す。witnessのpayload存在判定や2〜3列の参照queryに本文取得を持ち込まない。DDL・保存bytesは変更しない。

## 局所helperの整理（R2-8）

history listのfilter fingerprint、cursor束縛/範囲検証、row→snippetをprivate関数へ分ける。validation→Thread/count→fingerprint→cursor→SQL→since→limit→本文decode→execution/provenanceの順序、filter JSON bytes、512文字抜粋、watermark/selection revision/state変更による失効は維持する。本文page終端は固定toolchainのstr::floor_char_boundaryを用い、開始位置検証・無進捗invalid_argumentは従来通り。

SHA-256のlowercase hexだけはcrate内digest関数を共有する。node JSON、summary keyのserde bytes、embedding/profile/文書cacheの独自framingとincremental hashは各domainで生成し、hash対象の意味を統合しない。新しい保存形式/依存/workerはない。

## Selection revisionの生存条件（R1-4）

scalar revision読取はThreadScope::Live/Anyを呼出し元に明示させ、同じ2つのSELECTだけを共有する。Liveはdeleted_at IS NULL、Anyは削除済みを含み、存在しない行のQueryReturnedNoRowsとOptionalExtensionを選ぶ位置は従来通り保持する。履歴/添付のCASはLive、既に割当済みsource/edit fork/driver snapshotの観測は既存通りAnyとする。cwd等を同時に読むcompound queryを分解してDB jobやlookupを増やさず、削除競合のvalidationを弱めない。

## TUI履歴readerの責務（R5-2）

DB workerは生存Threadのselection revision、最大50件のnamed row、採用経路と保存済みattempt対応を取得する。原文JSONのdecode/共通visitor/有限本文窓/Markdown投影は既存の有限presentation workerへ残し、RawNodeが所有する入力からUI nodeを一度に作る。位置指定は先頭からのUnicode文字位置と末尾からの位置を区別し、rebase時のanchorは投影結果のtotal_charsでclampする。新たな全文cloneや独自payload walkerは追加しない。

HistoryReaderは既存Control・更新sender・描画幅の借用をまとめ、query・project・enrich・deliverを分ける。成功/失敗の宛先は同じThread/世代/必要なview revisionへ束縛し、stream確定通知を本文窓より先に届ける。ページqueryとanchor周辺queryの異なる順序/範囲は保持し、共通の件数・row decode・生存revisionだけを共有する。pinは原文readerの既存所有を使い、表示のために別pin表・worker・queue・FrontendSessionを増やさない。

削除Threadの条件は既に各page入口がlive_thread_revisionを使う版を基準に照合する。場所の整理とは別に、通常page・cursor続頁・rebase・指定窓で削除済みと存在しないThreadを拒否する回帰の証拠を確認し、古いレビューのSQLとの差だけで新しい挙動修正を捏造しない。保存形式・公開CLI/UiUpdate契約は維持する。

R5-2の配送先はpage用のReplyとview revisionを持つWindowReplyを区別し、成功と失敗で同じ識別値を使う。DBで返すordinal/nodeとpage metadataは名前付きの一回限りの値として投影workerへ移動する。selection revisionは既存ThreadScope::Liveのscalar getterを使う。本文を読む列の異なるUI行へ未使用のhash/revision列を追加せず、rawのpin寿命は既存shell readerに残す。明示node_idの本文窓は従来通り個別nodeの可用性で判定し、Threadの採用経路とは区別する。

## Explicit instruction references (#51)

The [per-Thread instruction reference contract](agents-reference.md) supersedes
previous fixed-reference wording: explicit create/set/fork selection is allowed,
while cwd changes alone never rediscover instructions and same-Turn retry
continues using its durable snapshot.

### Persistence-only Rust fork helpers

`History::fork` and `history::fork_thread` only inherit the saved instruction
reference. They reject any explicit `agents: Some(...)`, including an empty
string, with invalid_argument before writes, directing callers to Control
thread.fork. These DB-only helpers do not acquire file workers or invent an
actor. `History::fork` returns a typed `HistoryForkResult` containing only the
persisted child identity/settings, including the raw nullable spill override; it
does not claim effective connection policy. Product Control/CLI/TUI fork uses
the shared ThreadDetails projector and one owned current Config snapshot for
`effective_spill`. Explicit instruction references still require Control
validation, CAS and audit before invoking the primitive with an inherited/default
argument.

## Rewind (#236)

`thread rewind --thread T --node NODE` cuts T's selected path back to end at NODE.
**Branches are Threads**: the cut-off part is preserved as a child Thread made by
`fork_thread` at the old end of the path, so undoing is opening that child; there
is no branch table and no in-place forward. T keeps its ID, title and settings.
The path is rewritten by `select_path` (CAS on the selection revision, whole
path), the unfinished-tool-call boundary is checked by `validate_group_boundary`
on the new end (an error rolls back the child and every other write), attachment
selections whose source message leaves the path are deleted (the child keeps
them), and the operation is refused while T has a live/stopping Run or queued
(accepted/held) messages. NODE may also be an original inside a summary or spill T
holds: the summary is expanded back to its originals (nested summaries followed,
a context marker's `original_order` honoured) and the path is cut at NODE; a
`pruned` replacement or a reclaimed original is refused as target_unavailable.
Shell side effects are not undone; the result lists shell executions of T's Runs
started after NODE's creation time and child Threads whose first own activity (or
fork node) is after it, each as count plus up to 20 items, and unanswered replies to messages T sent. `exclude_node` ends the path at the node just before NODE. `dry_run` (#246) runs the same operation in a savepoint that is rolled back, so the result (facts and refusals) is what a real rewind would report, with `"dry_run": true` and no `branch_thread_id`; the preview occupies the DB writer like a real rewind (about 20 µs per path node, see D-236-1), since it performs the same writes before rolling back; the executor still journals the call itself (`operation_receipt`, quota counters) but no conversation state changes; `removed` gives the nodes and Turns that leave the path. The latest attempt's input size is treated as pending (stale) when none of its output nodes is on the path, so a rewind never feeds proactive compaction a pre-cut size. A path above 200,000 nodes is refused (`input_limit`); a summarized-range expansion may add up to 65,536 nodes beyond it. Deleting the branch child frees nothing while T's Turns own the nodes (`thread prune` releases originals). See
[the study](thread-prune-rewind-branches.md) R1 and the cost record in
[decisions](../development/decisions.md).

## Branches (#237)

**Branches are Threads.** A branch is a child Thread (`thread.parent_thread_id`)
made by fork, `/edit` or `thread rewind` that shares a `thread_path` prefix with
its parent. `thread branches` and the TUI branch view add no event, worker or
queue; they read one DB-worker transaction (`src/history/branches.rs`). The one
table is the writer-maintained divergence relation (`thread_divergence`, #669).

- **Family.** Walk `parent_thread_id` upward from the requested Thread (at most
  32 ancestors; a missing or deleted parent, or a cycle, ends the walk and the
  Thread roots its own family), then list the ancestor chain followed by a breadth-
  first walk of live children, capped at 256 Threads (`family_truncated`). The
  chain is never cut, so the requested Thread is always listed.
- **Divergence.** For a child C of P the divergence node is the last node both
  selected paths share. It is stored as C's `thread_divergence` row, settled in the
  transaction that forks C, replaces either path (compaction, rewind), splices a
  recovered result into it, reparents C or deletes C or P (`src/history/divergence.rs`);
  a tail append never moves it. The listing and inline marker details use that relation; page marks read
  the accompanying mark keys. The writer finds the node by bisection over `(thread_id, ordinal)`
  point lookups (about 2 log2 N lookups). The probe at ordinal 0 must agree first, otherwise
  `divergence_unknown = no_shared_prefix`. Bisection assumes agree-then-disagree. A
  wrong point is possible only when a stretch of disagreement is followed by
  ordinals that agree again, which needs a replacement that keeps later ordinals in
  place (for example both paths separately compacted the same range into stretches
  of equal length); a one-sided compaction shifts later ordinals and stays
  different. Documented, not guarded. A rewind child extends its parent
  (`parent_continues = false`), which holds only until the rewound Thread writes
  again.
- **Size and time.** `path_nodes` is `MAX(ordinal)+1` (ordinals are contiguous),
  O(log N); payload bytes are not summed (`bytes` null). The tip time is the tip
  node's `created_at`. The last request is the newest `kind='user'` node within 256
  path rows of the tip; payloads over 64 KiB are not parsed.
- **Paging.** Items are the family list in that order. The cursor is the offset,
  bound to a fingerprint of the listed tree (ordered Thread and parent pairs plus
  the truncation flags). It expires (`cursor_expired`) only when the tree changes,
  not on appends in any Thread (those bump `root_revision`, which is not used).
- **Marks.** The writers of the divergence relation also settle `branch_mark`,
  the exact mark at each (viewed Thread, node) key: the direct children that
  leave the viewed path there and whether the viewed Thread itself leaves its
  parent there. Deletion publishes surviving owners of changed marks with the
  deletion commit. The page read (`thread branches --revision N --range FIRST:LAST`)
  compares the History window revision in the same snapshot. If stale, it
  returns the current revision without marks. Otherwise it returns every mark
  in one inclusive ordinal range, in path order, with its exact ordinal and
  anchor. It scans the parent/ordinal divergence index and looks up the viewed
  Thread's own fork by primary key. Work grows with the child divergences in
  range, not the number of path positions. If the complete encoded reply exceeds
  8 MiB, Core returns `input_limit` rather than partial marks. The marker detail
  (`markers()`, History observation) groups, for a
  member of the viewed lineage (the viewed Thread and its live ancestors), the
  members of its (owner, node) key in the same relation: the owner and the
  children leaving it there, ordered by the creation time of their first node
  after the point. The deepest lineage member among them is followed and shows
  the viewed Thread's own last request; the others show their tip's last request
  (the bounded 256-row search). It projects identity and excerpt only and never
  reads the family. History observation admits these inline facts only within
  its existing work bound: a group is admitted whole when the stored count at
  its key fits the remaining `INLINE_MARKER_THREADS` (256, the bound the family
  read had) and is otherwise omitted, so a popular fork point costs one scalar
  read. Membership is never cut; the full set stays with `thread branches`.
  The presentation keeps one marker per anchor, so the inline projection
  admits one group per anchor: the nearest lineage member (the viewed Thread,
  then its ancestors) with children leaving there. This precedence is independent
  of the order or presence of unrelated children in the family listing. The marker
  looks the same, but in the rare case of multiple owners at one anchor the
  nearest group wins even if the former traversal selected a farther group.
  If the winning group does not fit, the anchor has no marker; a farther
  owner's group is not shown instead.
  A display cut keeps only groups anchored on returned rows. The reply's frame
  owner (`history.window`, `conversation.observe`) then charges the groups
  last, whole and in order, against the exact envelope the rows and their
  provenance leave (one counting pass, no extra buffer), and omits a group
  that does not fit; markers never displace a row or make the read exceed the
  frame.
  Markers are cosmetic: a failed or omitted read leaves the ordinary rows.
- **Deleted parents.** A child of a deleted parent is a family root without a
  divergence; deleted children are not listed. Deleting a branch child does not
  change the parent.

Design record: [the study](thread-prune-rewind-branches.md) (B1, option d, adopted
as branches-are-Threads) and [decisions](../development/decisions.md) D-237-1.

## Pruned originals (#235)

`thread prune` releases a Thread's hold on originals of adopted summaries and
spills (see [GC](gc.md)). Readers treat such an original as not retained as soon
as the prune commits, if no other root (path, another Thread's Turn, receipt,
pin, unpruned consumer) holds it: `history read` returns `target_unavailable`
with a "pruned ... not retained" message, and a tombstoned body records
`deleted_reason=pruned_unreachable`; the check does not wait for the GC.
`searchable` excludes the node. Summary and spill nodes, edges and
`replacement_source` rows remain, so `history read` of a summary still lists
source IDs.

## Raw Thread override inheritance

Child creation, fork, rewind branches and edited-request forks copy the source
Thread's raw automatic threshold, target percentage, summary character limit,
model output-token limit and spill override within their existing creation
transaction. NULL stays NULL and continues to inherit the selected connection's
current defaults; resolved defaults are not frozen into the new Thread. Explicit
zero automatic threshold and explicit false spill remain explicit overrides.
Later changes or clearing in the source Thread do not alter existing branches.
The shared raw-override constructor is not authority to copy GC fact state,
active jobs, Runs, leases or processes. Existing path/group, attachment, current
identity and transaction rollback rules remain unchanged.

### TUI canonical copy (#311 Unit 2)

An explicit Copy reads one exact immutable node identity through native
`history.read` against the selected owner. The body's UTF-8 cursor is scoped to
node, source revision, encoding and projection. A different revision, missing
or pruned source, or tombstone refuses copy; the client never copies an excerpt
or a successfully read prefix instead. Requests use at most 64 KiB per page;
the client retains at most 64 pages, 1 MiB for a code-block search (128 blocks),
and 64 KiB for plain copy or clipboard output. No automatic history scan is
performed. The response includes typed provenance. Canonical body text must not be
omitted silently.

An explicit body inspection uses the same owner read, but obtains only the
requested page (one node, at most 64 KiB of text and the native frame limit).
Its continuation stays bound to the original source revision. A failed, stale,
or tombstoned source cannot become a successful page of replacement text. The
report may omit displayed text under its existing field budget; detail retains
its separately bounded view of the captured page, not a fresh source lookup.

Explicit history-list reports now use the existing native `history.list`.
Each page is scoped to one selected Thread and the literal filter, with the
path revision and watermark carried by the cursor. Existing limits apply:
200 returned rows, 4096 excerpt characters per row, and the native frame
limit. Omitted provenance and display fields are not replacement text. This
reuses the public filter engine: its examined rows may span the selected path
and its matching relations, even when the returned page is small. This route
is for explicit list reports, not recurring viewport refresh.

The explicit window report uses native `history.window`. It seeks one selected
Thread at its tail or one anchor and returns that snapshot's path revision and
ordinals. It has no cursor: use a fresh anchor, with expected node identity
when continuing by ordinal. Existing limits are 200 rows, 4096 excerpt
characters per row, 1 MiB of stored source JSON per admitted node, and the native
frame limit. Source and response budget omission states are passed through;
an omitted body is not an empty source. Execution link scan bounds are the
existing `history.window` bounds, not a separate inspector query.
With `include_observation: true`, [ended Turn IDs](protocol-versions/70.md#ended-turns-in-a-history-window)
are read from the same snapshot as the returned rows.

### TUI input recall (#311 Unit 2)

Up/Down reads `history.recall` for one selected Thread from the tail or an
exact ordinal/node anchor, in the requested direction. Each read examines an
indexed window of 200 ordinals plus one lookahead and returns at most one
input, without copying attachments or adopting a truncated body. Tombstones
are skipped within the window. A boundary returned by `not_in_window` includes
the path revision and is exclusive when continuing. The TUI follows at most
one boundary, for a total of 400 candidates and at most two lookaheads per
keypress. A revision mismatch refuses continuation; a coverage or byte limit
is distinct from an actual end of history. The owner admits at most 8 MiB of
saved source JSON for the one selected input, applying both the draft byte
limit and the existing native frame limit to the response.
