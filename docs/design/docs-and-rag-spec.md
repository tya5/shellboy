# Docs と独立 RAG の採用仕様

状態: 採用、2026-10-25。実装前に固定するローカル仕様。
由来となったRAG・利用パターンの初期提案は非同梱。採用する操作・範囲を本書に示す。ユーザー指定により名称は `docs`、
`skill` は将来の一般的なスキル対応に予約する。

## 入口

`shellboy docs list [--parent ID] [--limit N] [--cursor C]`、
`docs get --id ID [--section ID] [--limit-bytes N] [--cursor C]`、
`docs search --query TEXT [--parent ID] [--limit N] [--cursor C]` を提供する。
同梱ガイドはバイナリと同じ版で、cwd、設定、owner、API、文書DBに依存しない。
一覧は親子関係を持ち、安定ID `shellboy/shell`、`shellboy/delegation` 等で参照する。
Markdown 本文、見出し、内部リンクを取得できる。IDと配置パスは分離する。
モデルへの常時提示は一覧・検索の短い案内のみ。全文は必要時に読む。

Search defaults to keyword over the English bundled catalogue. Matching requires every literal word or quoted phrase in the same section, case-insensitively and in any order; queries are not translated. See the [documentation language policy](documentation-language.md).
Embedding 不在時にも使える。semantic/hybrid は `rag search` で明示選択する。
一覧は既定50、最大200、検索は既定10、最大100件。
本文は既定16KiB、最大64KiBのUTF-8境界付きページ。
cursor は版・条件・offset に束縛し、別条件や更新後の再利用を拒否する。

## Adopted Docs sources

### Registry and browsing tree

Docs has two inputs: the bundled English guides and named folder registrations
in `config.toml`. Each `[[docs.sources]]` entry has a `name` and an absolute
`path`; `shellboy` is reserved for the bundled guides. The registry records roots,
not copies of documents. Removing a registration neither deletes the files nor
changes a RAG index. An unavailable root is reported as an unavailable branch,
not silently removed. Bundled-only reads bypass configuration and work without
an owner, repository, RAG store, or provider.

The public list is the menu: sources are roots, folders are categories, and
Markdown files are guides. `list --parent` returns direct children and
`search --parent` includes descendants; explicit source filters intersect these
selectors. Bundled IDs are catalogue IDs; registered IDs are namespaced by
source and relative path, never an instruction to open an arbitrary absolute
path. The first heading supplies the title (filename if absent) and the first
paragraph supplies the summary. Core reads no frontmatter for metadata or
behavior. There are no special filenames, and browsing does not execute anything
from a source. A Docs tree walk skips descendant symlinks; that traversal rule
is not the same as a direct named `artifact.read`, which may follow a link whose
canonical target remains inside the registered artifact root.

### Registration through the owner

The adopted owner protocol (#479) advertises `docs.source.registry` and exposes
`docs.source.list`, `docs.source.add`, and `docs.source.remove`. These operations
use only the running owner's selected configuration, including an explicit
startup `--config`. No request can override that path, and an owner with no
selected file refuses rather than falling back. The standalone Docs CLI remains
available for ownerless use.

List returns `items` and the selected file's `content_hash` without a mutation
receipt. Add requires a `name`, absolute `path`, and `expected_hash`; remove
requires a `name` and `expected_hash`. Clients read the hash from the same owner
before editing. Mutations use ordinary owner receipts, the existing Docs
registry validation, and the same serialized config writer as `config.set`.
The writer fences replacement against the expected hash. A stale hash returns
`operation_conflict` with `reason: expected_hash_changed`, the current hash, and
`request_may_have_been_applied: false`; read again and review before submitting
with a new operation ID.

### Search continuation and resource limits

Offline Docs search matches all query terms within a single top-level ATX section. It scans bundled guides
first, then registered roots in configuration order and entries in path order.
Results are not globally ranked across pages. Continue using `next_cursor` with
the same query, parent, and selected sources; page size may change. A page may be
empty and still have a continuation, and the cursor is omitted at the end.

Work is bounded independently of the number of hits: folder listing examines
up to 200 candidates per page and search uses up to 100 work units, including
skipped entries and text chunks. Over-limit or unavailable branches are reported
without abandoning the other sources. Continuations bind the catalogue version
and request conditions and check the relevant folder and file revisions; they
are not a snapshot of every source. If a cursor expires, start again. Search
preserves its position within lowercase expansions of a Unicode scalar (#477).
An entry whose path cannot fit in the bounded cursor is reported and skipped so
later siblings remain reachable (#473). Read excerpts in full via `docs get`;
its byte pages preserve UTF-8 boundaries.

These are Docs work and response bounds, not a persistent index or client cache.
For native client resource and cache policy, see the
[UI design](ui.md) (Native cache ownership and observation, #476).

## 独立 RAG

`shellboy rag [--db PATH] init`、`source add PATH --name NAME`、`source list`、
`source remove --source ID`、`index [--source ID] [--dry-run] [--mode keyword|semantic]`、
`status`、`inspect --id ID`、`ingest --id ID --source-file PATH --kind KIND
 (--text-file PATH|--text-stdin) [--metadata-file PATH]`、
`search --query TEXT [--scope S ...] [--mode keyword|semantic|hybrid] [--limit N]`、
`get --ref REF [--limit-bytes N] [--cursor C]` を提供する。

owner/生成モデル起動は不要。DBは既定データディレクトリ直下の `rag.db`、
会話DBと別のschema/UUIDを持つ。未初期化の読み取りでDBを作らない。
パス解決は既存CLI同様 `--data-dir` / `SHELLBOY_DATA_DIR` / OS既定の順で、
`--config` はembedding接続用。TOML data_dirはRAGの保存先や履歴scopeを切り替えない。
初期化は明示的 `init`、他のmutationは未初期化をエラーにする。
登録対象は単一ファイルまたはフォルダ。canonical path ごとに一つの新規登録のみを許可し、別名は既存名を提示して拒否する。既存の重複を自動統合しない。登録・dry-run はAPIを呼ばない。
変更なしは再抽出/embeddingを省略。内容hashで判定しmtimeのみは変更扱いにしない。
フォルダ全走査成功時だけ消失を確定し、アクセス失敗で既存索引を消さない。
登録解除は管理索引のみを対象にし、原本を変更・削除しない。
既存版は更新失敗で壊さず、旧版が公開中である旨を明示する。
embeddingの成功分を永続化して中断・失敗後に再利用する。

原本はUTF-8 text/Markdown、文字層PDF、DOCX/PPTX/XLSXを対象とする。
PDF/Office はOSS backendを使うadapterを同梱する。backend実行ファイルは
明示設定し、自動取得/黙示切替はしない。OCR、旧Office、マクロ、完全な版面再現は
今回の対象外。第三者のJSON extractorも同じblock契約で利用可能にする。
位置情報はbackendが示した範囲のみ。元ファイル位置と抽出本文offsetを区別する。

外部生成済み解説/要約/抽出本文のingestを正式提供する。元の参照/hashと生成本文hashを
区別し、producer等は任意の出典情報とする。LLM生成は内部では行わない。
派生本文は通常ファイル同期で上書きしない。

## 共通検索と原文

RAG scopes are `history`, `history:THREAD`, and `source:ID` (registered names
also resolve). The default covers all registered sources; history is opt-in.
There is no `docs` scope. Keyword search is the default.
semantic/hybrid は既存embedding接続設定を共用する。未設定・接続失敗・
異なるendpoint/model/次元の混在は明示エラー。無断keyword fallbackはしない。
異なるspaceのdistanceは直接比較せずRRF(k=60)で融合し、同一参照を重複統合する。
ヒットはscope、原文参照、版/hash、種類、位置、native provenance、距離とspaceを持つ。
履歴ノードの存在と採用経路所属を混同しない。

get は検索時の保存版を返し、現在ファイルへのすり替えをしない。
新しい版の公開成功時にその文書の旧版を回収する。公開失敗時は旧版を保持し、
回収や解除等で取得不能なら `revision_unavailable`。
参照は保存先識別子/種類/ID/版/hashを持つopaque値で、任意pathは開かない。
文書storeは永続UUID、UUIDのない既存会話storeはpath hash・filesystem identity・node witnessで識別する。
history は明示read-only SQLite adapterでlive/offline共通。owner起動、復旧、migration、
writer fallbackはしない。短いsnapshotでschema/space/source witnessを検査し、API中は
transactionを保持しない。SQLiteのWAL/SHM調整はあり得るが論理変更はしない。

各scopeは個別snapshotであり全scope一括snapshotとは称さない。
一部失敗は部分結果とscope別エラー、終了コード非0で返す。空結果と障害を区別する。
stdout は既存CLIと同じ単一JSON。standalone用envelopeは `protocol_version`,
`ok`, `result`, `error` を持ち、部分失敗ではresultとerrorを併記する。
ownerのoperation receiptへ登録せず、`--operation-id`は無視する。

## 完了条件

1. repo外cwd、owner/API/設定無しで英語catalogueの階層閲覧とkeyword検索。Unicode本文は引き続きliteral検索・UTF-8境界を検証。
2. 新規モデルが短い入口からガイドを自ら読み、shell/子への依頼を正しいIDで実行。
3. text/PDF/DOCX/PPTX/XLSXおよび第三者adapterから検索→同版get。
4. 差分同期、消失、読取失敗時の版保持、公開後の旧版回収、派生ingest、dry-runとAPI呼出し省略。
5. 実LiteLLM embeddingで索引とsemantic/hybrid、明示scopeと部分失敗。
6. live/offline履歴参照、schema不一致、space変更、GC/更新後の参照失効、
   owner正常終了との並行動作。秘密・実会話は検証記録へ含めない。
7. cursorの条件/版束縛、UTF-8境界、入力/出力上限、並行writer busy、
   timeout/異常終了/巨大出力、標準チェック。

段階実装中は各項目の未完了を明記し、docsだけの完了を全体完了としない。

## 同梱ガイドの明示semantic索引（G14）

`docs index --source shellboy` explicitly exports bundled Markdown and indexes
it as an ordinary semantic RAG source. Use `rag search --scope source:shellboy`
after indexing. The standalone store upgrade retires the old built-in scope's
registration and references but retains embeddings for identical chunks.

The handoff is one-way: Docs hands an exported or registered root to generic
RAG, which applies its own format and exclude rules. RAG does not discover Docs
registrations, alter the Docs menu, or export guides during search.

The managed bundled export lives at `DATA_DIR/docs-export/shellboy/`. It uses
stable filenames derived from guide IDs, serializes export, replaces changed
managed files atomically, and retires obsolete managed files. Unexpected
entries are refused, not deleted or passed to RAG.

`docs index --source shellboy --dry-run` previews Docs counts and indicates
potential cost; it does not predict RAG changes, create the export, write the
store, or call a provider. Semantic indexing and query embeddings can incur
cost. See the [Docs guide](../guides/docs.md) and [RAG guide](../guides/rag.md).

## Thread-scoped keyword history (Issue #34)

The explicit `history:THREAD` scope shares the current-path plus transitive
completed replacement-source membership of semantic `history search --thread`.
Summary, spill, and omit sources are included, without extending to unrelated
parent/fork history. Keyword mode needs no embedding or selected semantic index.
Hits distinguish `thread_scope.on_current_path`; merged matches from several
explicit Threads retain `thread_scopes`. `provenance.current_thread_paths`
remains a current-path-only projection. The same SQL scope helper is used for
ranking, candidate filtering and snapshot revalidation. A deleted/missing Thread
is a scope failure, not an implicit all-history search. Keyword retrieval shares
a 2,000-node per-call budget across history scopes, before Thread membership
checks; an unvisited scope receives a start cursor. A `partial` scope
emits `history_keyword_limit` and a `next_cursor` that resumes the same query and
history scope in keyword mode; a single history scope also exposes it at
`result.next_cursor`. Continue until null. Result-count and response-byte budgets
can end a page within a node; the cursor verifies that node on resumption. Mixed
scope or hybrid responses expose a cursor to replay the focused keyword stream
from its starting boundary, because fusion can discard its initial hits. Pages
are ranked independently. The high-water rowid is fixed but no cross-call
snapshot is promised; see `docs-and-rag.md` for mutation and budget details.

### Overlapping retrieval scopes and deleted Threads

Repeated/global/Thread/fork selectors over the same reference are not independent
rank evidence. RRF keeps the best rank once per reference and method across those
selectors, while retaining all matching scope labels. Keyword and semantic remain
independent contributions. A selected Thread deleted during query embedding is a
`thread_not_found` scope failure after the read snapshot is reopened, rather than
a retryable index-change diagnostic.
