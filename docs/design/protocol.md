# P1 公開操作・ローカル通信の実装契約

## Current-only contract (Issue #33, 0.2.0)

Before 1.0.0, release-specific backward-compatibility paths are not part of the contract. The general schema migration runner, `user_version`/ledger validation, and protocol-version checks remain. Earlier sections describing an old-format fallback, deprecated alias, metadata repair, or compatibility shim are historical and superseded by this section; they must not be used to justify a runtime fallback.

採用状態: 実装基準。公開wire・型・エラー・永続化境界を本書で具体化する。契約の由来となった初期仕様資料は非同梱であり、現行の採用範囲は [適用仕様](effective-spec.md) と本書を正本とする。

`src/protocol.rs` がTUI/Control/CLIで共有する公開型である。CLIの空白区切り操作名はwireでは `thread.list` のようなドット区切りとする。操作を `Command` の閉じたenumと各操作専用argsへ対応させる。shell起動はこのenumに含めず、モデル唯一のshellツール `ShellToolArgs` のみで表す。`attach` はCLIで `attachment.add` に正規化する。`--text-stdin` はCLIが読み取り `text` に正規化し、wireへOSのstdinハンドルを送らない。

要求は `protocol_version/operation_id/command/args/origin`。未知のtop-levelとargsキーを拒否する。`Request::validate` で版、空ID、limit、wait空配列、明示index対象を検査する。宛先省略は `Option<String>` のまま有効originをControlで検証して解決する。文字列origin IDだけで所有権を与えない。`Origin` のDebugはtokenを隠す。明示別data-dir接続時のorigin除去はCLIの責務。

`thread.set` のeffort未指定は変更なし、空文字はeffort解除とする。`thread.create` では未指定が継承/既定、空文字が明示的effortなしを表す。モデルへの空文字送信はしない。この区別はCLIの `--effort ''` でも利用できる。cwd/model/parent/対象IDの空文字は拒否する。本文空文字は空テキストと画像添付等の操作を許容し、送信内容の最終妥当性は添付選択も含めてControlが検査する。

S6a automatic-spill settings (protocol v5, additive): `ThreadSetArgs.spill: Option<String>` omits for unchanged, accepts only `on`, `off`, or `""` to clear; JSON null deserializes as ordinary Option omission/no-change. `ThreadDetails.spill: Option<bool>` is the raw nullable Thread override, and `effective_spill: bool` is always resolved. The connection's native optional TOML boolean is `connections.<name>.spill`; there is no global compaction spill key. Resolution is Thread override, connection override, then built-in `true`. Invalid strings/JSON shapes are rejected before mutation. Schema45 persists one nullable constrained scalar; children, forks and rewind branches copy the raw value. Details: [compaction](compaction.md), [config](config.md), [storage](storage.md).

成功/失敗は `Response<T>`。`success/failure` を利用し、受信時 `validate` を行う。片側だけを出力し、hint/details/run_id/turn_id/next_cursor等の未確定値は省略する。`MessageAccepted::validate` はpending時のID不在と割当済み時の両ID存在を検査する。各操作のcore結果をThread/Run/Turn/Shell/History/Attachment/Index/Storageのrecordで表し、provider payloadやwait snapshotのみJSON拡張値を許す。状態enumは原文のRun/Turn/attempt/shell/message/managed/index状態に対応し、Turnのfailedは論理DDLのCHECKに合わせて含める（引継ぎの遷移表は網羅列挙ではない）。API/proxy attempt errorはこの操作errorと区別する。

wait条件は `type` tagの `turn_completed` / `run_ended` / `shell_ended` / `shell_output` / `reply_received` / `thread_settled`。timeout既定30,000ms、0を許容、非負u64。any判定、同snapshot成立集合、呼出元Run/Turn/shell自身のID待ち拒否（依存とカーソルは [wait](wait.md) を参照）、登録と状態確認の直列化、停止とは独立したRPC取消しはControl実装の責務であり、型fixtureだけで検証完了とは扱わない。

通信frameは4 byte unsigned big-endian長＋UTF-8 JSON、版はenvelopeに置く。1 frameの上限は8MiB。最大1MiBのdraft/stdinがJSONで制御文字ごと6 byteへ展開されてもmetadataと共に収まるための境界であり、入力本文上限を引き上げるものではない。prefix前EOFは正常切断、途中prefix/payload EOFはio_failed、0/超過長はinput_limit、JSON不正はinvalid_argument。長さ検査を割当より先に行う。

IPC serves one request per connection. A request whose `operation_id` exceeds
1,024 UTF-8 bytes is rejected before dispatch with `invalid_argument` and
`details: {field: "operation_id", limit_bytes: 1024, ...}`. This is the only
reply that omits `operation_id`; the connection correlates the rejection. A
valid-length ID is echoed exactly, never truncated or hashed.

一覧は `Page<T>`。既定50/最大200、検索既定10/最大50、本文既定/最大65,536 bytes。抜粋512 Unicode文字、多バイト境界、raw stream独立decoderは各取得実装の責務。`PageCursor` はbase64url(JSON)のopaque version1 token。scope/filter/selection又はbody revision/encoding/watermark/last sort keyを保持する。query/revision変更はcursor_expired、encoding変更はcursor_encoding_mismatch。ページsizeをtokenへ含めず変更可能とする。これは改ざん防止署名ではなく個人ローカル操作の整合境界。shell raw cursorはsequence/stream/offset/retention/decode持越しを必要とするため、PageCursorへ無理に流用せずshell実装の専用型とする。

## External client stability and versioning (Issue #244 A2)

The local owner handshake is the compatibility boundary for external clients, including an IPC client in a separate repository. Protocol 3 added an explicit capability list to `Welcome`; protocol 4 adds independently opt-in `events.reasoning_activity` to `events.wait` (#275). `events.reasoning_activity` advertises support. Clients must compare `protocol_version` first, ignore capability names they do not recognize, and use only known capabilities the owner advertises. This owner advertises `events.reasoning_activity` and `id.resolve`; the latter is an additive, read-only CLI preflight gated by its Welcome capability, so old CLIs never send it and new CLIs use full IDs when it is absent. There is no silent downgrade across protocol versions. `Endpoint` and `Welcome` tolerate unknown additive fields so metadata readers can ignore future fields, but typed RPC results tolerate additive fields only on the records explicitly marked as open result records. Request args remain strict: unknown operations/fields/types are rejected before dispatch with A1's typed `invalid_argument` and `request_may_have_been_applied: false`.

A wire change that a supported peer cannot safely ignore requires a protocol version bump and coordinated release. Use additive result fields only where the older client uses tolerant decoding; never infer compatibility from syntactic JSON parsing. The dynamic `events.wait` result may carry an additive field only with a protocol-version bump: typed RPC results are strict even when JSON is syntactically extensible. A capability documents the feature but does not make an old client tolerant. External clients may rely on documented commands/arguments, response fields and omission rules, enumerated errors, cursor behavior, sender provenance, capabilities, and documented bounds. They must not depend on SQLite tables, internal logs, undocumented `details`, implementation module names, event timing, or incidental ordering not stated here. Operation receipts make retries safe only with the same operation ID and same request; transport uncertainty is not evidence a mutation was unapplied. Cursor tokens are opaque and scoped to the issuing owner/query; restart or expiry requires resynchronization, not decoding or editing the token.

What each protocol version changed, from 5 on, is in [protocol-versions](protocol-versions/), one file `N.md` per version; a wire-changing patch adds its own file there (see [setup](../development/setup.md#protocol-number-at-landing-356)).

### Core v0.16.0 upgrade from IPC 18

Upgrade the owner, CLI, and RPC clients together: IPC **18 → 26**. The
numbered change records cover [19: status and reply counts](protocol-versions/19.md),
[20: bounded history windows](protocol-versions/20.md),
[21: Thread search and connection diagnostics](protocol-versions/21.md),
[22: advisory credential-file warnings](protocol-versions/22.md),
[23: Run request ceiling and model recovery](protocol-versions/23.md),
[24: shell and Turn intervention](protocol-versions/24.md),
[25: additional diagnostic hints and advisories](protocol-versions/25.md), and
[26: opt-in shell stream ranges](protocol-versions/26.md). Restart
reads with expired `status` or state-filtered `thread list` cursors without
those cursors. See [release upgrade notes](../release-v0.16.0.md#upgrade-notes)
for database, CLI, and configuration details.

Protocol 50 (#450) adds the required `Welcome.operation_epoch` and
`status.operation_epoch`, both `<instance_id>.<n>`. New operation IDs are
`<operation_epoch>:<nonce>`; an unknown ID with any other prefix is refused
with `operation_expired`. The owner moves to the next epoch, without a
restart, when receipt space stays full after a quiet reclamation pass and
finished current-epoch receipts hold it; the request that triggered the move
gets `storage_limit` with `details.reason=operation_epoch_rolled` and
`request_may_have_been_applied=false`. Clients that let the owner mint IDs
read the epoch at each handshake. See
[operation observability](operation-observability.md) and
[the original version note](protocol-versions/50.md). For the distinction
between the request that rolled the epoch and an unknown old ID, see
[operation epoch refusals](protocol-versions/64.md#operation-epoch-refusals).

Refusals that mean "the owner is stopping" or "this owner cannot stop" carry
`details.reason` (#773), next to the unchanged code `invalid_state` and message:
`owner_shutting_down` is every operation's refusal while the owner stops (refused at
admission or request entry, or cut by the stop while running: an operation, an
observation or a search), and
`not_a_serve_owner` is the refusal of `owner.shutdown` on an owner that has no serve
loop to stop. An operation's own `invalid_state` ("already answered", "stop every
selected Thread before deleting it") carries neither; no other refusal gets a reason
for this. A client must treat a reason it does not know, or none, as none and keep
showing the refusal by its code. See [the protocol note](protocol-versions/139.md).

Core #294 adds `Welcome.owner_version` as optional metadata and does not bump
protocol 7: existing Welcome decoders ignore additive fields, and older owners
can omit it. This is the only public owner software-version source. The value
is at most 128 ASCII bytes: Cargo package SemVer, followed when available by a
space and a full lowercase 40-hex Git SHA supplied at build time via
`SHELLBOY_BUILD_GIT_SHA`. If the build does not supply a valid SHA, the revision
is unknown and only the package version is reported. An absent or malformed
value means the software version is unknown. The value is fixed for the owner
instance; it is not read from disk or recomputed from a runtime checkout.

`protocol schema` exports the handshake, envelope, per-operation args/results, capabilities, and version from Rust types to `docs/reference/protocol.schema.json`. Results still represented by `serde_json::Value` are explicitly opaque. The committed document is exact-compared with generated output in the existing test suite; it is a client aid, not a replacement for these behavioral rules.

The generated schema contains the current wire version; [numbered protocol notes](protocol-versions/)
record historical deltas. The generated schema marks `connection.test` as
opaque because its result is still constructed as JSON, not a Rust wire record.
The result contract is documented below; request-side constraints and omission
rules in Rust still apply even where JSON Schema cannot express them.

#### Typed operation results (#278)

Type the four existing wire projections from the current Rust read paths: `status` activity and memory modes, `shell.list`, `usage.get`, and `config.get`. Keep operation names/order and protocol version unchanged. `status` is an untagged schema union for the existing activity snapshot and memory JSON shapes; it adds no discriminator, wrapper, or runtime behavior. Preserve open unknown response fields and nullable-versus-omitted behavior. `status.reply` exposes known object fields plus additive fields, with a raw-value fallback for unusual legacy shapes; absent/null replies remain omitted by the existing projection. Config settings and redaction values remain open JSON leaves; provider-specific usage details and group-key-dependent rows remain open only at their existing dynamic leaves. Shell commands are the post-redaction excerpt projection, never raw command text. Do not apply `deny_unknown_fields` to response records or invent defaults.

Shell `status` Work items (#681) include optional `description` and
`command_excerpt` strings. These are saved display facts, normalized and
redacted like `shell.list`: at most 80 and 512 Unicode scalar values,
respectively. Each field is omitted when unavailable; non-shell items omit
both. Only the bounded page projects these fields, and the command is never
returned raw. These are additive fields on an open result record.

The #278 typing change preserves existing protocol-v5 projections. The combined contract also includes #283: `stdin_open` and `stdin_last_write_at` are nullable saved facts on shell records. Older records may omit them; readers must treat missing facts as unknown, not infer an open pipe or a write time. Open older result-record decoders ignore these additive fields. It makes no new #279 claim that `response_nodes` plus node-level history readback can separate mixed message/commentary bodies.


## P1 fixture 対応

`tests/protocol.rs` の匿名fixtureが入力/出力契約を固定する。

| テスト | 原文対応・証拠 |
|---|---|
| all_public_commands_have_typed_roundtrip_fixtures | CLI 3節の全35操作、正規化wire、serde roundtrip |
| rejects_unknown_fields_and_invalid_limits_without_echoing_inputs | CLI 1/6/7節、版・limit・空ID・未知field・対象未指定拒否 |
| success_and_error_envelopes_match_contract_and_omit_absent_fields | CLI 1/4節、envelopeと未確定ID省略 |
| assignment_never_exposes_fabricated_or_partial_ids | CLI 4節、pendingと割当IDの整合 |
| wait_conditions_and_timeout_are_typed_and_any | CLI 5節、全4条件・timeout既定/0・未定義条件拒否。実際のany判定は対象外 |
| cursor_binds_query_revision_encoding_and_watermark | CLI 6節、scope/filter/revision/encoding不整合拒否 |
| shell_defaults_and_origin_debug_do_not_leak_token | CLI 2/3節、shell既定とtokenのDebug秘匿 |
| frames_roundtrip_and_reject_truncation_oversize_and_invalid_json | 詳細設計12節、frame往復・EOF/途中切断・割当前上限 |

これらはP1 schema fixtureである。receipt冪等性、送信/削除race、wait循環、self stop、ページ中追加削除、raw文字コード再decodeはP2以降の実装テストが別途必要。

2026-10-24 macOSローカルで `cargo test --test protocol` は9件成功、`cargo clippy --test protocol -- -D warnings` は成功。追加の `fixed_error_codes_and_persisted_state_values_are_closed` はCLI 7節の18固定error codeと永続状態の閉集合を確認する。この結果はAPI/OS/実行制御の受入完了を示さない。

P1照合追記: Thread作成/変更argsの `connection` は名前付きResponses接続プロファイル、`model` はモデルIDとして独立に保持する。どちらも未指定は継承又は現状維持、空文字は拒否。`ThreadDetails.connection` で有効プロファイルを返す（仕様5節と設定契約）。`ShellToolArgs` はOSへ渡せないcommand NULとencoding名NULを事前拒否し、改行commandと初期stdinのNULは許可する。既知encodingの解決はshell runtimeで行う。

frame上限8MiBは固定通信境界である。設定でdraft/stdin上限を増やしてもframe上限を黙って変更せず、超過は `input_limit` として返す。入力本文検査はUTF-8本文byte数と設定値の両方で別途実施し、JSON envelopeのサイズ判定で代用しない。途中切捨ては行わない。追加fixture `connection_profile_changes_are_independent_and_shell_nul_is_preflight_error` がこの型境界を検査する。

P3照合修正: ShellReadArgs.encodingをOptionへ変更し、省略時にexecutionの保存済みdecode設定を維持する。明示指定だけが変更である。ShellOutputへdecode_errorsを追加し、完了端での不完全文字や不正byteの代替を表示と別に確認できる。詳細は [raw output設計](output.md) を参照。 `shell.read` accepts optional `segments: true` (default false); the result then includes stream-labeled half-open UTF-8 byte ranges for nonempty `text`. The field is omitted by default; raw bytes and cursor semantics are unchanged.

`model.list` の追加契約・接続解決・receipt規則は [models.md](models.md#cliと共有control操作2026-10-25採用) を参照。原文32操作に対する採用済み追加である。


2026-10-25の添付契約是正により、AttachmentDetailsへ必須 `source_node_id` と `delivery_status` を追加した。`attachment.add`はAttachmentDetails、`attachment.list`は`Page<AttachmentDetails>`を返す。添付listは既定50・最大200で、Threadと発行時の添付順序の上限に束縛したopaque cursorで`selected_order,id`順に進む。履歴の追記・圧縮・巻き戻しではcursorを失効させない。filesystem path observationは返却ページのみで行う。受付済みと反映済みを混同せず、CLI添付追加の出典IDを人間のmessage_idとして表現しない。所属と状態の扱いは [添付の所属](attachment-provenance.md)。

For `attachment.add` and `draft.submit` without `expected_thread_revision`, a
changed cwd or newly unmeasured protected attachment at commit returns
`operation_conflict` with `details.reason: "expected_attachment_selection_changed"`
and `details.request_may_have_been_applied: false`. Neither input is saved; Core
does not repeat it. Explicit revision checks keep their existing contract.


## 検索filter・出典・直接関係の追加契約

ユーザー採用の拡張であり、この追加時点では保存原文の32操作にmodel.listとhistory.relationsを加えて34操作となった。現行数は末尾の削除影響追加節を参照。詳細は [検索・関係設計](search-and-relations.md)。

`HistorySearchArgs` は既存query/limitへ任意thread_id/from/toと既定空配列kinds/exclude_kindsを追加する。未指定の新fieldはserializationで省略し、従来要求を保つ。queryは非空、limitは1〜50（既定10）。各kind配列は最大32件、各値は非空・最大64 Unicode文字。未知kindは将来拡張を妨げず、完全一致条件として扱う。from/toはoffset付きRFC3339を検査し、from inclusive/to exclusive、両端指定ならfrom < to。kind内はOR、その他はAND。Thread対象は現在pathとcompleted置換の出典閉包。thread_id省略時はglobalで自己対象解決をしない。

検索はfilter後にL2距離で順位を決め、chunkをnode単位にまとめる。同じ内容の異なるnodeは統合しない。各hitはnode_id/excerpt/distance/spans/provenanceを持つ。spansはsource_revision/content_hash/body_kind/start/endを持ち、抽出本文のUnicode scalar位置 `[start,end)` を示す意味検索chunk範囲である。語の一致範囲ではなく、threshold指定もない。Thread限定時だけthread_scope={thread_id,on_current_path}を返し、採用path上ならtrue、completed出典としてだけ対象ならfalse。globalではこのfieldを省略し、所属を推定しない。

`NodeProvenance` はkind/created_at/source_revisionと任意turn_id/run_id/origin_thread_idを持つ。履歴のassistant_response nodeに限り、既存output_itemのnode associationが一意な場合は任意attempt_idを投影する。association無し／曖昧なら省略し、唯一のowner IDが不正ならinvalid_stateとする。未確定のIDを生成せず省略し、originを共有nodeの全所属と同一視しない。`HistoryBody.provenance` is required and is derived from the saved node. 詳細は[検索・関係設計](search-and-relations.md#provenanceと区間)に従う。

For a user node created by `message.send`, the selected-path history readers
(`history.list`, `history.window`, and `history.read`) may include
`provenance.client_operation_id`. It is read from the unique direct `receipt`
for that node and its original Thread, using `receipt_message_node` with a
maximum-two lookup; only a unique, nonempty ID of at most 256 UTF-8 bytes is
emitted. An instance prefix plus a UUID fits comfortably within this cap.
Zero, duplicate, malformed or oversized candidates are omitted, never
resolved by choosing a winner. A shared node viewed in a different Thread does
not receive this field. This is an additive read projection: no receipt write,
index, migration, `operation_receipt` scan, payload JSON parse, or relation API
change. A client matches this ID only against its own plain-send pending records;
the field names the creating send/draft-edit/reply-delivery operation in Core
general, not a claim about which verb the client invoked.

The Turn trigger is a distinct fact. `turn_started.change.input_operation_id`,
the live-text `input_operation_id`, and a saved Turn-start notification's typed
`provenance.notification.input_operation_id` are projections of the same closed
producer snapshot. The ID names the triggering send, not a History node or the
selected input frontier. See the [producer contract](notification-producer-predicates.md)
and the [snapshot writer](https://github.com/tya5/shellboy/blob/3d4c7f984b6773016b716d2b495d5cf1bd0047e6/src/control/context.rs#L39-L81).

`history.read`, `history.list`, and `history.window` may return a saved
`provenance.notification` of `{"kind":"reply_recovery_wait","thread_id":"..."}`.
The ID names the asked Thread and the time is `provenance.created_at` on the
History node. This is a past fact, not a current recovery indicator: it does
not change after Retry, answer, cancellation, or deletion of the asked Thread.
Read the Thread or request for current state. Earlier notices without a saved
descriptor remain unnamed; clients do not parse the model notice text.

The same field is `{"kind":"agent_session_started_fresh","start":"fresh|handoff"}`
for the record of a new external agent session, including records saved before the
descriptor existed (`start` is absent where it was not saved). Such a row has an
empty `items` list because the record has no text, unlike the other named
notifications, which carry the model's notice as one `text` item. A client that
does not know the kind skips the row; its ordinal stays in the page.


`HistoryRelationsArgs` はnode_id、必須relation（previous/next/sources/replacements）、limit既定50・最大200、任意cursor。`Page<RelationItem>` の各要素はnode_id/provenanceと、置換関係に限るreplacement_id/source_revision/source_hashを持つ。previous/nextは会話辺、sourcesはcompleted置換出力→出典、replacementsは出典→completed置換出力である。relation item直下のsource_revision/hashは置換記録時の出典witness、provenance.source_revisionは返却nodeの現在版であり区別する。cursorは対象node・relation・revisionとwatermarkに束縛し、追加関係を途中pageへ混入させない。履歴変更・無制限の祖先/子孫探索は含めない。採用経路は既存history.listで取得する。

`history.list` and `history.window` execution links may include `description`:
the shell execution's text description, passed through the same bounded,
control-character-safe label formatting as the TUI. The field is omitted when
missing, non-text, or empty after formatting. It is display metadata only and
does not alter the command or execution. Reading it adds no table scan.

#### history.window（#268）

For selected pending reconciliation, `history.pending_cohort` takes only an
exact `thread_id` and returns `{read_sequence, pending}` from one saved read
cut, capped at 128 admitted messages. The owner orders snapshot pinning and
stamping on its writer, then reads the cohort on the existing inspection lane.
It does not read History, Activity, attempt or Turn projections. Failure does
not fall back to a full observation. `history.window` is unchanged by this
operation. A base `history.window` observation without placement runs on the
inspection lane independently of writer admission. Its pending projection is
for that reply only, not an input to selected TUI pending reconciliation. The
TUI takes pending from writer-ordered placement observations,
`conversation.observe`, or `history.pending_cohort`.

`HistoryWindowArgs` はthread_id、任意のordinal又はnode_id（両方は不可。どちらも無ければ末尾が基準）、任意のexpect_node_id（ordinalと併用のみ）、before・after（各既定20）、excerpt_chars（history.listと同じ）。`before + after + 1` は最大200（`MAX_LIST_LIMIT`）で、超過は`invalid_argument`。結果`HistoryWindow`は`{thread_id, revision, total, items}`で、itemsはhistory.listと同じ`HistorySnippet`（`selection.ordinal`が位置）を位置の昇順に並べる。cursorは持たず、絞り込み（run/since/state）も受けない。history.listの引数は変えない。

- `total` は採用経路の最後のordinal+1、`revision` はThreadのselection_revisionである。ordinalは全ての本番writer（追記はMAX+1、経路の採用＝rewind・compactionは0..nの書き直し、forkは接頭部の複製、中断tool結果の挿入は後続を後ろへ移して連続を保つ）で0から欠番なく連続するため、totalは件数と一致する。欠番は書き手のバグであり、windowは存在する行だけを返し、totalは最後の位置+1のままとする。
- 追記でrevisionは進むが既存の位置は変わらない。rewind・compactionはrevisionを進め、位置が移動又は消える（pruneは本文だけを回収し経路と位置を変えない）。revisionだけでは追記と巻き戻しを区別できないので、呼び出し側は保持している位置のnodeを`expect_node_id`として渡す。
- 失効：ordinalが末尾より後、nodeが採用経路上に無い、`expect_node_id`が一致しない場合は`cursor_expired`を返し、`details`に現在の`revision`と`total`を付ける。呼び出し側は基準無し（末尾）又はtotal内の位置で読み直す。存在しないThreadは`thread_not_found`。
- 費用：総数は`thread_path`の主キー末尾の1回のseek、基準nodeはUNIQUE(thread_id,node_id)の1回のseek、窓は主キー範囲（`ordinal>=? AND ordinal<=?`）で、経路の長さに依存しない。EXPLAIN QUERY PLANとVM step数（経路100行と100,000行で同等）はtests/history_window.rsで検査する。read laneで実行し、writer laneを使わない（`PureRead`）。

## 操作追跡・context・削除影響の採用済み拡張

現行操作数は37。`thread.delete_preview` は既存ThreadDeleteArgsを用いる読み取り専用操作で、CLIは `thread delete-preview --thread ID [--descendants]`。同snapshotの阻害Run・直接参照・対象件数を返し、実削除の再判定は維持する。`reclaimable_bytes` はnullと理由を返し、GC到達性や物理容量を推定しない。[全体設計](observability-and-deletion.md)、[削除影響](deletion-impact.md)を参照。

Thread archive (#222 stage 1) adds `thread.archive` and `thread.unarchive` (both `ThreadArchiveArgs {thread_ids: 0..=200 IDs, descendants}`; empty means the calling Thread, over 200 is `input_limit`) and the `archived` field of `ThreadListArgs` (`exclude` default, `include`, `only`; omitted on the wire when `exclude`, so existing operation fingerprints are unchanged). `ThreadSummary` and `ThreadDetails` carry an optional `archived_at`. Results: `{archived|unarchived, already, not_found, descendants}`. Details: [thread organization](thread-organization.md).

Re-parenting (#222 stage 2) adds the optional `parent_id` to `ThreadSetArgs` (a Thread ID moves the Thread under that live Thread, the empty string detaches it; omitted on the wire when absent, so existing operation fingerprints are unchanged). A successful move adds `parent_change {previous_parent_id, live_run_id}` to the `ThreadDetails` result and reports the moved Thread, the old parent and the new parent in the changed set (`Control::changed`, so `events.wait` clients refresh all three). Setting the current parent again is a no-op that publishes nothing. Errors: a self-parent or a new parent inside the Thread's own subtree is `invalid_state`; an unknown, deleted or missing parent or Thread is `thread_not_found`; a new parent with more than 1,024 ancestors is `input_limit`.

Thread tags (#222 stage 3) add `thread.tag` (`ThreadTagArgs {thread_ids: 0..=200 IDs (empty means the calling Thread), add: 0..=64 tags, remove: 0..=64 tags}`; at least one tag, a tag in both lists is `invalid_argument`) and `thread.tags` (`ThreadTagsArgs {limit 1..=200, cursor}`, a page of distinct tag names in byte order, names only). `ThreadListArgs` gains `tags` (0..=64, AND; omitted on the wire when empty) and `cwd` (the saved cwd compared after the same lexical cleanup as saved cwds; a relative path is `invalid_argument`; omitted when absent), so existing operation fingerprints are unchanged. `ThreadSummary` and `ThreadDetails` gain `tags` (sorted, omitted when empty). A tag is trimmed, one line, 1..=128 Unicode scalar values, no control characters; case matters. A Thread carries at most 64 tags and a call that would exceed that is `input_limit` and changes nothing. `thread.tag` result: `{changed, unchanged, not_found, add, remove}` (`add`/`remove` are the normalized request); `changed_threads` is the changed Threads only, a replay with the same operation ID publishes nothing, `updated_at` is untouched. `thread.cwds` (`ThreadCwdsArgs {limit 1..=200, cursor}`) returns distinct saved cwds of non-deleted Threads (archived included) as strings in byte order, no counts. A list cursor is bound to a digest of the sorted tag set and the cwd (and to the archived mode), so it cannot move between filters (`cursor_expired`). Details: [thread organization](thread-organization.md).

RunDetails/TurnDetails/MessageDetails/HistoryBody require context. HistorySnippet requires provenance, context, and selection; HistoryBody also requires provenance. ThreadDetails may omit context for a fork. These records are not defaulted to empty values to accept older owners. Current ShellOutput.decode_errors, history execution_count/executions_truncated, and StatusSnapshot.receipt_budget are also required; payload_chars remains nullable for reclaimed bodies and an empty executions array may be omitted. 保存された時刻・所有・状態と構造化理由だけを返し、検索NodeProvenanceは拡大しない。lifetime_msの閉区間と未知値省略は[実行情報](execution-context.md)に従う。

operation.getは既存state/outcomeへinstance_id/created_at/current_instance/result_uncertain/replay_policy/targets/downstreamを追加する。compactの受付receiptは不変とし、後続結果はdownstreamへ分離する。attachment.addの保存済み同ID照合は現在のファイル/Threadのpreflightに先行する。認証・構文・要求fingerprintは維持する。全mutationの境界は[operation観測](operation-observability.md)を参照。

### Exact Thread-set deletion (#373)

`thread.delete_set_preview` accepts 1 to 256 distinct `thread_ids`, each at
most 256 UTF-8 bytes. It rejects unknown/deleted targets and binds the sorted
set to `preview_marker`. The preview includes live/stopping Runs and active
scheduled executions, with at most 50 entries of each kind per Thread.
`thread.delete_set` requires the same IDs and marker. Live/stopping Runs block
the whole set. Otherwise the owner disables the selected Threads' schedules,
requests stops and waits, then rechecks the marker and Runs before deleting
the exact set atomically. Success returns `{ "accepted": true }`; unlisted
descendants are not deleted. [CLI bindings](../guides/cli-reference.md#delete-an-exact-thread-set) pass the literal IDs and owner marker without changing the IPC contract. Neither operation has a model-tool binding.

The v16 additions for [artifacts, retained history export/Thread import, and
Thread-owned services](protocol-versions/16.md) retain their individual cursor
and ownership contracts.
Artifact operations handle metadata only; Core does not relay artifact content.
`artifact.list` without `thread_id` lists the owner's artifacts, optionally
filtered by the latest URI scheme. It includes archived Threads but not
deleted artifacts, orders by newest creation time with ties by artifact ID,
and has its own scope- and scheme-bound cursor. Rows include `thread_id` but
not Thread titles or state. Thread-scoped lists retain their update order and
existing title and scheme behavior. See [Thread artifacts](thread-artifacts.md)
and the [owner-wide protocol change note](protocol-versions/72.md).

## Composing object reads (#488)

Watch reads each object's facts from its owner and joins them by exact IDs.
`thread.list` no longer accepts `include_detail` or returns `ThreadListDetail`.
The independent reads are not a single snapshot and do not create stored copies.
Running uses the same exact-ID composition for wait targets.
The artifact entry describes a separate cutover.

| Consumer | Object reads |
| --- | --- |
| `artifact.list` owner-wide Thread titles | Resolve distinct `thread_id`s with `thread.list(thread_ids)`, up to 200 per batch without a discovery cursor. |
| Watch parent | Take `parent_thread_id` from the child and read exact Thread summaries with `include_availability`. Deleted and missing remain distinct; deleted titles are not returned. |
| Watch active Shell | Use `shell.list(active_run_ids)` for the first active Shell in each Run. The owner returns bounded command, state, start and last-output facts, and explicitly lists Runs over budget in `limited_run_ids` without guessing a Shell. `shell.list(execution_ids)` separately selects known executions; discovery omits both selectors. |
| Watch pending deliveries | Use `message.pending(thread_ids)` for counts and completeness, not message previews or reply duties. An unavailable count is not zero. |
| Watch recovery and answer | Take the latest Turn identity from Thread activity and use `turn.list(turn_ids)` for recovery and `end_message_node_id`. Request a bounded `history.read(node_ids, excerpt_chars)` for those answers, preserving availability and truncation. |
| Running wait targets | `ShellWait` no longer exposes `target_thread_id`. Running resolves `RunEnded` and `TurnCompleted` through `run.list(run_ids)` and `turn.list(turn_ids)`, then batches Thread titles. `ThreadSettled` uses the first Thread named by the condition. Shell conditions resolve through `shell.list(execution_ids)`, which also returns the most recent saved output timestamp for shown executions. |

Calls per refresh for one page or visible row set, **when each nonempty
exact-ID batch fits in one request** (skip empty batches):

- **Client app pages (#176):** one scheme `artifact.list` page, then one exact Thread
  batch. Keep artifact order and continuation, even when a title is missing.
  The TUI has no Apps title consumer to change.
- **TUI Watch:** one exact `thread.list` for the detail rows and activity IDs,
  then up to four independent batches (parents, Shells by Run, pending counts,
  Turns), then one History batch for the returned answer IDs: at most six
  calls for detail refresh. Existing discovery pages or a separate row-only
  refresh are additional and unchanged. Refused enrichment is distinct from an
  omitted result and does not discard the base rows or successful independent
  reads.
- **TUI Running:** one `shell.list` page, at most one exact Shell batch for
  shown executions and shell-condition targets, at most one Run and one Turn
  batch for wait targets, then at most one exact Thread batch for labels: at
  most five calls. Refused batches leave the base rows and independent targets
  intact; a refused or omitted target is not actionable.

Deduplicate IDs, bound both request cardinality and response bytes, and use
indexed exact lookups. If a derived batch exceeds its reader's request bound,
split it into bounded chunks for that reader and count each chunk after the
first as one additional call. Read all chunks; do not cap the base page or drop
enrichment to stay within the single-request counts. Replies are independent
observations, not one shared snapshot; keep selection and freshness fences,
and reject late replies for old selections.
Missing, deleted, limited, or refused enrichment must not discard valid base
rows or masquerade as an empty result. This plan does not decide whether to
retain `ShellWait` itself or change other projections under audit in #488.

## Named service endpoints

Authenticated local clients call `service.endpoint` by exact `service_id` or
by explicit `thread_id` and `name`. The caller’s own Thread does not restrict
local reads. A client that hosts app pages separately scopes their name lookups
to their owning Thread. This read returns `{port, token}` only for the current
running execution; do not persist or
log it. The endpoint is not included in `service.list` or `service.get` and does
not create an operation receipt. See [#462](protocol-versions/49.md) for
arguments and typed refusals.

## Originの認証と保存境界（P3/W6）

`Origin` はIPCの認証用wire型であり、tokenは本体の発行記録と全IDを照合する。保存・表示には別の借用型 `OriginIdentity` の5識別子だけを使い、receiptのorigin/senderとruntime intentにtokenを保存しない。request fingerprintは従来どおり検証済みOrigin全体のhashであり、異なる資格情報による同operation IDの再送を同一視しない。識別子だけのidentityを認証入力として受理しない。型・worker・表・依存の追加はこの借用projection型1件だけで、認証と保存の混同を型で防ぐためである。

この機構は同ユーザー内の誤識別防止であり、同権限の任意shellを隔離するsandboxではない。tokenを自動ログ・通常モデル入力・保存provenanceへ複写しないが、shellが環境変数を明示出力すればその出力は原文rawとして保存され、tool結果にも含まれ得る。任意出力を書き換える機密フィルタや完全な漏洩防止は保証しない。利用者は秘密を出力しない責任を持つ。資格情報の正規置場は実行環境と発行mapであり、保存originに資格情報を入れてよい理由にはならない。

## 送信前の拒否と送信後の不確実性（P5）

要求全体をJSON化しenvelopeを含む8MiB上限を検査してから、requestのprefixを書き始める。
この検査で拒否した場合は要求未送信であり、`request_may_have_been_applied=false` と
使用予定のoperation IDを示す。本文を減らす等の修正後に再実行でき、存在しないreceiptを照会するよう促さない。
requestの書込み開始後にI/O失敗、途中切断、または不正な応答が起きた場合は、部分送信/適用の可能性を
否定せず、同じoperation IDの照会を案内する。対象を変えない観測はreceiptを持たないため、同じcommand/filterでfreshな再照会へ案内する。semantic検索は再びquery embedding費用が生じ得る。waitは待機状態を保存するためreceiptを維持する。
サーバ側でoperation IDを確定できない不正frame/JSONは接続を閉じ、架空IDの応答を作らない。

For a complete request with a usable operation ID, the connection task owns the final frame. Owner-side failures carry `details.stage` and `details.reason`; a clean peer EOF before the final frame cancels observation without replying, while an extra byte or read error produces a typed failure. After writing the final frame, keep the stream open until peer EOF, including during owner shutdown; flushing alone does not prove delivery. A fatal listener error stops accepting and reports the failure without itself dropping accepted connections. Already accepted mutations remain owned by Control. On owner shutdown, stop accepting, drain Control, then cut off final delivery. Control owns the result, including interrupted observations; the transport does not race it against stop. At cutoff, poll only a pending final write once. If it completes, wait for peer EOF as usual; otherwise abandon it without writing a second frame. Completed delivery is never cut off and there is no timer. Headless enters ordered shutdown on a fatal listener failure; TUI reports degraded IPC and remains interactive until Quit.

frame長が適正なJSON requestをdecode後に検証で拒否した場合は、ID長超過を除き、元IDのerror応答を返して閉じる。
未知のcommand、未知のtop-level/args項目、型違い・必須欠落（例: 新しいclientが古いownerへ送る追加項目 `human`）も、上限内の非空 `operation_id` を持つ適正なJSONなら同様に元IDの `invalid_argument` を返して閉じる（#244 A1）。`message` は未知のcommand/項目名（制御文字を `?` に置換し64文字まで）を示し、値は含めない。`details` は `reason`（`unknown_command` / `unknown_field` / `unknown_request_field` / `invalid_shape`）、該当する `command` と `name`、`request_may_have_been_applied=false` を持つ。decodeは副作用・dispatch・admission・receipt作成より前に完結し、拒否時は何も実行しない。応答を受けたclientは不確実な変更として扱わず、receiptの照会も案内しない。`operation_id` を取り出せないframeは従来どおり応答なしで閉じる。requestは厳格（`deny_unknown_fields`）のままで、変わるのは失敗の返し方だけであり、PROTOCOL_VERSIONは変えない。
wire版・8MiB上限・既存error codeは変更しない。


## owner操作ID未発行のローカルエラー（P4）

原CLI契約どおり、handshake前のローカル検証/接続失敗は、operation IDを持つ場合だけ表示する。
不在時に空文字や仮のowner IDを生成しない。ローカルerror JSONから `operation_id` を省略し、
ownerからのResponse型はID長超過の型付き拒否を除き、非空ID必須とする。明示 `--operation-id` または通信失敗の
`details.operation_id` が既知の場合は従来どおり表示し、再照会可能な実IDを保持する。


## CLI構文エラーの回復情報（P9）

clap解析エラーは固定invalid_argumentを保ち、parserのerror kind、既知引数名、commandのusageを
ローカルerrorへ含める。parserの完全な表示文は不正値/長い本文/資格情報を含み得るためそのまま複製しない。
引数名はCLI定義に存在するlong/short名との一致だけを返し、未知subcommand/引数や入力値を捏造して
正当な引数として表示しない。usageとerror kindで原因区分と有効な構文へ到達できるようにする。
value parserがusageを持たない場合は静的なroot command usageへfallbackし、個別commandのhelpへ案内する。
owner接続前の失敗なのでreceiptは作らず、P4の未発行operation ID省略を維持する。
### IPC受付の有限性と障害（P1）

listenerと接続taskは既存IPC task内で管理し、同時に保持する接続taskを32件までとする。
完了taskの回収をacceptより優先し、満杯時は追加acceptを停止する。OS backlog内の接続は
枠が空くまでhandshakeを待つため、CLI側の接続/handshake期限で失敗する場合がある。
枠を超えるtaskや無制限の待ちqueueを追加しない。既にControlへ渡したmutationの所有は
IPC接続へ移さず、観測切断・受付停止でも受付済み処理は継続する。

Interrupted/接続途中の切断・一時的resource不足（EMFILE/ENFILE等）は50msから1秒までの
有限backoff後に同じlistenerで再試行する。backoff中も停止できる。恒久的なaccept障害では
listenerを閉じ、接続の観測を解除してtaskを回収し、自instanceのendpoint metadataとsocketを
清掃してから一度だけ失敗状態をwatchへ公開する。TUI frontendはその通知を一般statusに
表示し、CLI受付の復旧には本体再起動が必要だと示す。Run/Turnの状態や保存済み操作結果を
変更しない。新しいコアworker/event/schemaは追加しない。

Windowsのpipe接続後に次のpipe instance作成が一時失敗した場合、接続済みpipeを保持して
backoff後に作成だけを再試行する。接続前にclientが消えたpipeはdisconnectして再利用する。
共有受付ループの障害注入は実fd上限を下げずに行う。Windows実機の動作確認とは区別する。

### 要求frameの読取り期限とbuffer（P6）

Helloの既存5秒期限に加え、Welcome後の要求frame全体にも別の5秒期限を設ける。
prefixの途中・payloadの途中・未送信のいずれも同じ期限を消費し、partial到着で延長しない。
期限切れはrequestをdispatchせず接続を閉じ、bufferと接続枠を解放する。待機操作の処理時間や
受付済みmutationの完了待ちはこの読取り期限に含めない。

frameの8MiB上限を先に検証し、payloadはTokioの長さ制限付きreaderで実受信に応じて蓄積する。
広告された長さだけで8MiBを先にzero-fillしない。宣言byte数に満たないEOFはJSON解析前に
拒否し、次frameのbyteを取り込まない。上限変更や公開timeout設定は追加しない。

<a id="ipc-admission"></a>

### IPC接続と受付済みworkの資源所有（P1/P6）

接続枠と処理枠を分ける（#352）。待機（`wait` / `events.wait`）32、通常work 24、停止操作
（RunStop/ShellStop/OwnerShutdown）2、Status観測2、メモリ観測1の独立した有限permitを持つ。
待機は終了まで待機枠だけを使い、他の処理枠を借りない。接続上限は処理枠合計61 + handshake/拒否応答用8 = 69。live agent handler slotの分はこれに加える（[#738](#handler-admission-738)）。
待機32件が保持されていても、他の処理29件と一時接続8件が入る。slow frameの5秒期限は変えず、
分類前の接続による意図的な占有を防ぐ仕組みではない。

<a id="handler-admission-738"></a>

**agent handlerの受付（#738）。** handlerが送る要求（`HandlerKey`を持つ全command:
`agent.turn.wait` / `append` / `finish` / `start`、`agent.background.report`、
`agent.check.finish`、`agent.process.issue` / `retire`）は上の共有分類に入らない。
そのhandler slot自身のpermit 4つでだけ受け付ける。識別後のhandler要求は、clientの要求が
分類を埋めても拒否されない。model Threadのdriverがprocess内でnodeを確定するのと同じ扱いである。
4の内訳はpull 1、書込みlane 1、実行中attemptの観測1、handlerが閉じた直後の観測1である。
attempt指定の観測はreceipt不要の観測なので、peer切断で`disconnected`が取消され、Controlは
その観測を捨ててpermitを返す（attempt未指定のpullはreceiptの規則どおり切断で取消さない）。
閉じた観測は、Coreが切断を見て捨てるまでの短い間だけ数えられる。steerのたびに観測を
閉じて開き直すhandlerも、自分の4枠を使い切らない（Services v0.11.0のrelay:
pull・writes・attemptごとのobserverがそれぞれ直列）。
slotはhandler子processの起動前にtokenを登録する。登録はhandlerのexit watcherが持ち、
子processのcompletionが確定した時点で外す。slotの再利用・削除・接続変更を待たない。
session報告前に落ちたhandlerや、終わった接続確認のhandlerも、接続と予約を残さない。
登録されていないtokenは、Controlと同じ`invalid_state`「Agent handler is not current」で
受付時に拒否する。slotの4枠が満杯なら共通の容量拒否を返す（`retry_after_ms`付き）。
これはそのhandler自身の超過であり、他のhandlerやclientの枠は減らない。
接続上限とshell起動のdescriptor予約は、子processが生きているslotごとに4ずつ増える
（69 + 4 × live slot数）。live slot数の上限は別に設けない。slotはagent接続のThreadごとに1つ、
接続確認ごとに1つである。終了したhandlerの残り接続は、閉じるまで一時的に接続上限を超えて
数えられることがある。その間のacceptは拒否ではなく、接続が閉じるまで待つ。
accept・backlog・handshakeと要求frameの読取りは、要求を読んで識別するまで共有のままで、
未識別の接続を別に数えない（leader判断、REVISE-1）。優先度・待ち行列・handler側の
再試行は追加しない。
`status.ipc_admission.max_connections`は現在の接続上限を返し、子processが生きている
handler slotごとの4接続を含む。`status.ipc_admission.handler`は`limit`（slotあたり4）と全slot合計の`refused`を返す（#742）。

接続上限（69 + 4 × live slot数）の受信payload合計は最大 (69 + 4n) × 8 MiB
（handler slotがなければ552 MiB）。Vec容量・JSON展開・返信・結果・cache/queueを
含むプロセス総メモリの上限ではない。prefixだけの接続にはこの全量を確保しない。
Unix ownerは `ShellSupervisor` 構築時に1回（`std::sync::Once`）、soft `RLIMIT_NOFILE` をhard limitの範囲で1,024に設定する（#450）。
継承値が大きい場合も1,024へ下げ、hard limitは変更しない。shellはこのsoft値を継承し、必要なら
自分でhard limitまで上げられる。hardが1,024未満なら、その値が開始受付の上限になる。
接続69とlistener 1、SQLite（writerと2 inspection）に最大9、owner lockとlogに各1を見込み、
ほかにshellごとに定常時最大5 fdと起動時の付加分が必要なため、soft 256を前提にしない。
Unix shellの起動受付は、生存中の開放fd数・起動1回の追加分・現在の接続上限
（69 + 4 × live handler slot数）分の予約がsoft値に
収まる場合だけ許可する（[shell設計](shell.md#descriptor-headroom-at-shell-start-450)）。
shell以外の負荷に対して受付を保証するものではない。
owner全体の通常 `status` は `ipc_admission` に接続上限 `max_connections` と各分類の `limit` /
`refused` を返す。`refused` はowner起動以降のpermit拒否の累計で、handshake失敗や受付後の
拒否は数えない。永続化・拒否ごとのlog・頻度制御は行わない。
CLIの `wait` だけは、未適用と明示されたadmission拒否を同じ操作IDで再試行する。接続を閉じ、
50 msから倍増し最大1秒を待つ。待機の期限に達したら通常のtimeoutを返し、未観測の条件は
空のsnapshotとなる。受付後の待機には残り時間を渡す。結果は `admission_wait_ms` と
`admission_refusals` を含む。他のエラーや `events.wait` は自動再試行しない。

要求の構文/instance検証後に対応permitをtry取得し、満杯ならControlへ渡さず `invalid_state` と
`request_may_have_been_applied=false` を返す。待機queueや満杯待ちtaskを追加せず、同じIDでの
後の再試行を案内する。待機枠の拒否は応答を書いたらpeerのEOFを待たず接続を閉じる。正当なhandshake応答の版不一致と無応答timeoutを区別し、後者は要求未送信の
I/Oエラーとする。受信済みrequestの未知操作や版互換そのものは別の契約である。

取得したpermitは`Invocation`内部fieldへ所有を移し、`Control::serve`の評価・副作用反映の終了まで
保持する。観測切断で早期返却したり受付済みmutationを取消したりしない。従来の「切断して再接続で
未完workを無制限spawn」回帰を維持する。transport上の停止/観測枠はreceipt予算や認証を迂回せず、
操作自体の容量拒否は別に返す。UI直接操作やmodel/shell自体をこのIPC予算に含めない。

内部の5 semaphore所有・分類だけを既存IPC moduleへ集約し、新worker/queue/core event/永続型を
加えない。各分類の許可済work、接続、受信frameを別に数え、満杯の通常work下で停止/Statusが進むことと、
待機32件の保持中に通常workと停止が進むこと、切断済mutationが処理完了まで枠を保持することを検証する。

### Unix socketの専用namespaceと残存物（Issue #2）

ソケットの配置先はownerが決める。使えるXDG_RUNTIME_DIRを最優先とし、macOSでは次にOSの `confstr(_CS_DARWIN_USER_TEMP_DIR)` から得たユーザー専用一時領域、最後にcanonical `/tmp`の順で、ランダム名の0700 directoryを原子的に作る。Linux等ではXDGの次がcanonical `/tmp`となる。macOSのユーザー一時領域も実効uid所有0700・canonical祖先の保護と103byte socket境界を満たす場合だけ使い、環境変数TMPDIRを配置の根拠にしない。候補への作成が失敗すれば次の安全な候補へ進み、再起動時の既知locator清掃も同じ許可base集合を使う。baseの所有・権限・sticky・symlinkを検証し、不適切/長すぎる環境候補は使用しない。data-dirの権限や祖先をソケット配置の成立条件にせず、固定uid/data-dir hash、`/run/user`候補探索、data-dir下の`.ipc`は使わない。ソケットのUTF-8 pathは103bytes以下とする。新しい表・worker・設定は追加しない。

`endpoint.json`の既存addressが配置の正本であり、ランダム名は認証nonceではない。人のCLIはmetadataを読み、モデルのshellには `SHELLBOY_SOCKET` で実際のpathと既存のinstance ID/data-dirを渡す。CLIは環境data-dirと対象が一致し、有効なsocket/instanceがある場合に限りmetadataを読まずに接続する。明示的に別data-dirを選んだ場合は通常のmetadataへ戻す。環境経由の失敗から別endpointへ自動fallbackせず、既存instance handshakeを維持する。ownerからControlへはpublish済みendpointのメモリ上のsnapshotを共有し、tool起動のためのfile読込み・DB状態・workerは増やさない。

Unix接続の両側で、hello/request送信前にTokioのpeer_cred（Linux SO_PEERCRED、macOS getpeereid）からpeer uidを得て実効uidと照合する。未検証接続は拒否し、サーバーはその接続だけを破棄して受付を続ける。配置先の秘匿性やorigin tokenの代用とは扱わず、Windows named pipeの既存経路は変更しない。

owner lock取得後に前回endpoint metadataの既知pathだけを確認し、許可したbase・正しい専用名・実効uid所有0700・symlinkでないdirectory・既知socketだけの内容・socket所有uidを検証する。250msの接続probeが拒否/対象消失の場合だけstaleとし、directoryのdevice/inodeとsocketのdevice/inode/ctimeが変わっていないことを再確認してsocketと空directoryを削除する。生存/判定不能、未知形式や別の場所を指すmetadata、他者のfileは保持し、任意走査・recursive deleteはしない。新規directoryのmkdir前に予定pathを既存endpoint.jsonへ原子的に公開する。locatorだけ、空directory、bind済みsocketの各段階の異常終了後も、次回起動で安全に検証・回収できる。正常終了・公開失敗の清掃も自身のidentityに限定する。旧固定名領域の自動移行清掃は行わない。

会話保存先はソケットと独立に、Unixで新規作成時0700とする。既存保存先も自分のdirectoryであることを確認し0700へ限定するが、symlinkや他uid所有へchmodしない。作成・検証は起動のfile workerで行い、UI threadへI/Oを持ち込まない。OS一時領域自体へ書けない等の残る失敗では、利用者へ次の操作を示し、詳しい理由は詳細情報へ保持する。XDG_RUNTIME_DIRを優先する。

Unixのdata-dir末端はsymlinkを拒否し、実ディレクトリを明示するよう案内する。祖先のsymlinkを一律禁止する契約ではない。起動中のprobe失敗・生存socket・probe timeout・namespace lease・bind失敗は既存`io_failed`のまま、人向け原因と次操作、detailsの`component=local_ipc`・`phase=startup`・`reason`・低層`cause`を返す。生存/判定不能socketは保全する。稼働後listener失敗の「受付済みreceiptを確認する」案内を起動時には流用しない。wire型・状態・永続記録は増やさない。

Linuxでは新規live namespace directory自身を`O_DIRECTORY|O_NOFOLLOW`で開き、作成したdevice/inode・
実効uid所有0700を照合して、既存fs2のnonblocking exclusive BSD flockを取得する。directory FDは
既存のSocketFile/EndpointFilesがlistener終了と自身の清掃まで1本保持し、最後の正規所有者のDropで
明示unlockする。stale候補のcapture/probeはlockを取得せず、生存socketへの二重bind拒否を維持する。
取得失敗時はbindせず、同じdirectory identityの空領域と自身のendpoint metadataだけを清掃して理由を返す。
新しいlockfile・table・event・worker・queue・依存は追加しない。

この保護は[systemd-tmpfilesのage掃除](https://www.freedesktop.org/software/systemd/man/latest/tmpfiles.d.html)
がBSD flock済みdirectoryと配下をskipする仕様に対するもの。macOSの標準清掃全般、Linuxの最終logout/
user-runtime-dir unit停止、reboot/unmount、管理者や利用者の明示削除、非協調cleanerまで防ぐ保証はない。
XDGはセッション寿命を持ち、Shellboyはlinger設定を変更しない。消失後の自動再bind/環境endpoint差替えや
mutation再送は行わず、保存済みoperationを確認してownerを通常終了/再起動する。


PR1-12ではUnix socketの型・field・清掃をUnix cfgへ揃え、Windows named pipeにはmetadata清掃だけを残す。
未生成型をOption field/cleanup経由で使うだけではRustのdead_code警告は必ずしも発生しないため、
元指摘のWindows Clippy失敗は確認済みとは扱わない。偽のSocketFileやallow(dead_code)を足さず、
OSごとの所有対象を型の構成で明確にする。Windowsの実機受入はcross checkとは別に残す。

### 同じwire版の旧ownerと未知操作（PR1-10）

Historical protocol-2 behavior (superseded by Issue #244 A2): protocol-2 request/response envelopes rejected all other versions; current required fields were not made optional for older owners. That version-mismatch diagnostic and receipt guidance remain. Protocol 3 added capabilities, protocol 4 added the strict `events.wait` result, and protocol 5 changes human-reply count and oldest-time semantics and replaces the snapshot cursor with an incompatible live cursor; the additive exactness flag alone is tolerated by open result records. For external clients, `docs/reference/protocol.schema.json` is generated from the wire types and the exact drift test keeps it synchronized. Other results still represented by `serde_json::Value` remain opaque. Unknown request arguments remain typed `invalid_argument` errors before dispatch. Any incompatible strict result shape requires a new `PROTOCOL_VERSION`, exact handshake match, regenerated schema, and explicit migration note; no silent downgrade is supported. Capabilities do not make older strict typed result decoders tolerate new fields.


## R3-3 / R3-4: Command分類・語彙・既定値の正本

Commandのwire名とdispatch routeはprotocolの網羅matchを正本とする。route、runtime actionをshutdownでdropできるか、取消後も許可するcleanup、C5 capture前に完了すべきcontext mutationは別の意味であり、独立した網羅matchに既存集合を移す。共通metadata registryやschema DSLへ統合しない。人間向け日本語title、入力前のTUIフォーム名、IPC通常24/停止2/Status2枠、shell所有者の認可targetはそれぞれ層の責務を保持する。元レビュー時点のfrontend英語36名は既に日本語表示となっているため、protocol名への置換で表示を退行させない。

read-onlyは対象の状態を変更しない観測であり、Issue #3対応ではreceipt不要とする。API利用や一時pin/identity検証の有無は別概念である。Waitはorigin Turnのwaiting/runningとshell release outcomeを記録するためread-only=falseのままreceiptを維持する。IndexStatusは有限の保存情報readで、取消集合の変更は行わない。

AttachmentKind/IndexScope/StorageCategory/HistoryRelationの語彙をprotocolへ揃え、CLIには薄いclap ValueEnum adapterを残す。protocolへclap deriveを入れない。storageのwire managed_imagesとCLI managed-imagesは層固有の表記として維持する。検索10/最大50、一覧50/最大200、wait30000ms、本文64KiB、UTF-8の同義既定値をprotocol定数へ揃える。TUIの一覧20件は管理フォームで最初に詳細を読める小さなpageを選ぶ意図的差分として名前付き定数で維持し、status/relationsの50件やraw表示用16KiBを同値と誤認して置換しない。

R3-3とIssue #3の挙動採否: IndexStatusの取消集合への追加はしない。Waitのcleanup/Turn状態保存も既存所有経路で完了する。送信後に観測の返信が失われた場合はread_only=trueと同じcommand/filterでのfresh再照会を案内し、観測結果のreceipt照会へ誘導しない。変更とWaitは元ID/要求/callerによるreplay又は期限切れを照合し、未実行と決め付けない。認可、送信前拒否、受付上限、frame上限を維持する。

## R3-5: 検証責務と公開境界

Commandの非自明な検証をargs型へ移し、単純なtarget参照とvariantに依存するindex対象必須判定はCommandに残す。Requestのstrictなtop-level field集合を両parse入口で共有し、args/origin/WaitConditionの未知field拒否も維持する。RFC3339 parserは共有するが、要求のinvalid_argumentと保存時刻不整合のinvalid_state、既存message、呼出元ごとの検証順序を混ぜない。

原レビューの単位統一は採用しない。Statusのnative stateは32件・各64 UTF-8 byte、検索kindは採用済みsearch契約の32件・各64 Unicode scalarである。前者を拡張／後者を制限するのは別の公開契約変更であり、同じ64という理由でまとめない。共有helperへ機械的に押し込まず両境界を明記して保持する。添付path等の本文単位やframe8MiBも代用しない。

HistoryListのsinceは原契約のoffset付きRFC3339をprotocolの事前検証でも確認する（純移動後の独立挙動変更）。同時に不正なnative statusがある場合は、従来history readerと同じstatus→sinceのfirst errorを保つ。既存thread/limit/cursor/run/空文字検証の順序は変えない。readerの直接呼出しでも検証を保ち、保存済みnode時刻の破損とユーザー入力不正を区別する。副作用受付やDB読取前に無効な時刻要求を拒否できるようにし、valid要求のJSON・receipt・結果上限を変えない。

## 索引の候補preview（G3）

`index.preview` / `shellboy index preview` は既存IndexArgsとFeePreviewを公開する追加のread-only操作。An omitted scope/Thread/source previews global retry: held recovery work that may resume after clearing a pause, or previously authorized failed work when not paused; explicit selections retain source preview semantics. A space alone restricts retry preview rather than authorizing backfill/rebuild.既存runtime routeへ通し、ファイル読取りを含むためshutdown取消可、changes_context=falseとする。既存一時pinは維持し、receiptを作らず、embedding API/job投入/candidate作成/過去分許可は行わない。previewは同IDでも最新候補を再観測する。確認tokenや長期snapshotを発行せず、backfill/rebuildの公開構文と非対話受付を維持する。

## 観測の再照会と結果失効（Issue #3）

get/list/search/preview/statusはreceiptを作らず、同IDでも再観測する。変更操作とwaitは保存済み要求照合を維持する。現instanceの終端結果は24時間経過後の保守又は圧迫時に結果本文を縮退できるが、pending/未反映参照を保護しID/hash等は保持する。同ID再送はoperation_expiredで、変更を再実行しない。別内容はoperation_conflict。operation.get/statusのresult_expiredとreplay_policyで区別し、読取り自身の照会IDは受付記録の対象ではない。既存error code・wire版・frame上限は維持する。詳細は [operation設計](operation-observability.md) を正本とする。


`context.edit`は`thread_id`（省略可能）、`action`（spill/summary/omit/trim/restore）、`from_node_id` / `to_node_id`（モード別）を持つ。受付結果は既存compact同様のqueuedと`context_edit`引数を含み、receiptを上書きせず後続結果をdownstreamで返す。Thread詳細には`context_usage`を追加する。停止中など推定の非storageエラーは`available:false`/errorとして表現し、Thread照会自体を失敗させない。詳細は[圧縮設計](compaction.md)。

### Thread list activity (Issue #44)

`thread list` preserves `state` (latest Turn/native fallback) and separately
returns snake_case `activity`, using the same saved-fact classifier as the
conversation footer. In particular, `state: "completed"` can coexist with
`activity: "background"` or `"continuing"` while the latest Run remains live.
`background` requires an active shell owned by the Run; `continuing` does
not assert such work. Exit markers and Revisit are independent of activity.

`thread.list {thread_ids}` (#371) accepts up to 200 distinct nonempty IDs.
It returns ordinary `ThreadSummary` items for the exact set in unspecified
order, including archived Threads, omitting unknown/deleted IDs. An empty set
returns no items. There is no continuation; `limit` is validated but does not
truncate this result. Do not combine it with a cursor, nondefault order or
list filters.

Native clients can opt into `include_availability: true` (#488) with 1–200
exact IDs (each at most 256 bytes), without `root` or `state`. The same read
includes `availability` in request order, one `{thread_id, availability}`
entry per ID: `available` (including archived), `deleted` (retained tombstone)
or `missing` (no record). Deleted and missing IDs still have no summary or
title in `items`. Omit the option to keep the ordinary exact list shape.

The optional `state` filter (#378) matches the row's `state`, not `activity`:
`idle`, `live`, `stopping`, `preparing`, `running`, `waiting`, `recovery_wait`,
`completed`, `stopped`, or `failed`. It works with either order, excludes
`awaiting`, and binds the cursor to the state. Pre-v19 state-filter cursors expire.

`thread.list` accepts `root` to scope discovery to saved descendants
of that Thread. Exact `thread_ids` intersect that same scope. Deleted bridges
are traversed but not returned; the root itself is not a descendant. A rooted
response carries `root_count` and `root_count_exact` for the bounded lineage,
not the number of results that match the other filters. Missing roots produce
`target_unavailable`. Continue with the same effective root and projection.

`thread.list` accepts `roots: true` (#732) to list only the rows that head their subtree inside the request's `archived` selection. It is refused with `parent`, `count_only` and `thread_ids`, and a cursor is bound to it ([protocol 133](protocol-versions/133.md)).

`include_descendant_count` adds `descendants: {total, by_state, capped, cycle}`
from one bounded lineage observation. `by_state` uses the `thread.list` state
selectors; a Thread can count both in an exact state and in a work group.
Absent keys mean zero. `capped` means the counts are lower bounds.
`include_activity` adds `activity_detail` from the same observation as
`thread.get` and a `latest_completion` Run ID and end timestamp when present.
`read_sequence` orders owner observations within the selected instance; it is
not a database revision, cursor, or write precondition.

`thread.list` defaults to creation order, newest first, and seeks by
`created_at DESC` (nulls last), then Thread ID descending. Activity does not
move rows in this order. Explicit `order: updated` remains available outside
Awaiting lists. A cursor from the former implicit updated order expires if
resumed in creation order; restart without it. Both orders seek within the
archive partition; updated order can also
seek within a cwd partition. Creation-order selection applies archive, cwd,
root, tags, state, and named-reply membership in one indexed query before
applying the candidate limit. Text search then checks up to 200 selected
candidates plus one lookahead using the same display title as the list. `next_cursor` resumes after the last examined key, even
when the page is empty. A cursor means unexamined candidates remain, not that
another match is known. Continue with the same effective filters and order.
Tags use indexed membership probes. Summary and excerpt reads follow admission;
the untitled fallback is not newly bounded.
All list shapes, including exact IDs and awaiting lists, inspect the latest
32 selected nodes for excerpt prose. `ThreadSummary.excerpt_complete` is
omitted when true. `false` means no prose was found and older nodes remain;
this is a node bound, not a byte bound.

`awaiting_replies_count_exact` describes the total, and `awaiting_thread_count_exact`
describes the Thread-directed count (including `awaiting_thread_replies`).
Each count is exact through 16. A saturated count is 17, with the corresponding
flag false (a lower bound); an omitted flag means exact.

### Cross-Thread human waiting list

`thread.list` accepts `awaiting: NAME` alongside `query`, `tags`, `cwd`,
and other discovery filters, except `state`. It does not accept `thread_ids`.
`awaiting` always uses creation order, even when `order` is omitted or `updated`.
For example: `shellboy thread list --awaiting human --tag x`.
`human` is one possible recipient name, not a wildcard. This returns a keyset
page of Threads with pending replies directed to that exact name. Items carry
`awaiting_named_count` and `awaiting_named_count_exact`: through 16 the count is
exact and the bool is omitted/default true; 17 with false means 17 or more.
`awaiting_named_oldest_at` is the minimum `created_at` only when all pending
receipts were observed (at most 16); it is null/absent when the bounded 17-row
sample proves an overflow. Legacy receipts are preserved. Thread-directed
reply duties do not qualify. The cursor binds the recipient name, all other
filters, and the live creation keyset. Older Awaiting cursors expire; restart
without one. This is not a snapshot: refresh the first page to see changes
above the cursor; matches below the cursor can appear on later pages. Each
candidate uses `receipt_named_reply_pending` to test membership in SQL; only
admitted IDs are hydrated and receive a bounded count for that recipient.

### Observing long-running shells (Issue #45)

`shell get --execution ID` and shell entries in `status` expose saved
`started_at`, nullable `last_output_at` (latest retained output sequence),
and `elapsed_ms`. While starting/running/stopping, elapsed_ms is calculated
at read time from the saved start and wall clock, not a process-liveness
check or monotonic measurement. For terminal shells it is the saved completion
duration, if known. No output or reclaimed output gives last_output_at: null.
Status timing does not affect activity_at, sorting, cursor or fingerprint.
The fingerprint describes the normalized query and durable rows on the returned
page, not unreturned work. Default `status` scans pending keys using partial
indexes; `--all` and terminal-state filters still scan matching keys. This is
live pagination: keep the filters when following `next_cursor`, even for an
empty page. For a Thread-scoped continuation without a Run or `ended_after`
filter, the Status owner bounds the activity-key prefix examined in one
request. It preserves the initial source watermark and resumes past the last
key consumed, not necessarily the last displayed row. A short or empty page
with `next_cursor` can mean the work budget was reached, not that another
matching row has been proved. Follow that cursor with the same filters;
only its absence ends the list. The first page is unchanged.
Pre-v19 `status` cursors expire.


## Index operation additions (#42/#43/#55)

`index.probe` is a cancellable runtime mutation with ordinary operation receipts.
Its optional `dimensions` is an integer in 1..8192. It sends exactly one fixed
input and records success or failure; it does not enqueue indexing or retry
with another dimension. `index.rebuild` accepts the same optional field; all
other IndexArgs commands reject it. There is no dimension configuration default.

Index status exposes saved `paused_at`/`pause_id`, up to 200 `spaces` with
`spaces_total`/`spaces_truncated`, and the newest 32 `probes`. Each space carries
its connection/model, observed `dimension`, optional `requested_dimensions`,
segment count, state/selection, `vector_payload_bytes` and, for an int8 space,
`int8_scale`. Payload bytes mean vector values only (4 bytes per element for float32,
1 for int8), not database/WAL or reclaimable storage. Missing historical
pause time remains unknown. Probe observations are per endpoint/model/request
mode, not a provider capability catalogue. See [index operations](index-operations.md).

## Index shrink and remove (#253)

`index.shrink` is a cancellable runtime command with ordinary operation receipts and optional
`dry_run`, `cancel` and `revert` booleans (`cancel` excludes the others). It never sends an embedding
request and never deletes a space. `index.remove` takes `space_id` and optional `dry_run` and deletes
one inactive space. Index status adds an optional `shrink` (source_space, target_space, phase,
source_segments, target_segments, started_at, error), an optional `retained_vector_payload_bytes`,
and per space an optional `int8_scale` and `retained_remove_with`; `vector_payload_bytes` follows
the element size. At that time the change was additive and left protocol version unchanged; protocol 3 was introduced later by Issue #244 A2; protocol 6 was introduced after #288; protocol 7 was introduced by #340; protocol 8 is current after #337. See
[search and relations](search-and-relations.md#int8-conversion-253).

## Instruction references (#51)

`thread.size` takes one required exact `thread_id`. A completed read returns
`{status:"measured", thread_id, measured_at, history, raw, managed}`. Each category
has `own_bytes` and `shared_bytes`, based on whether another live Thread also
references the data. `measured_at` is the owner time at the start of the read
snapshot, not a revision or a preview marker. Sizes are logical and are not a
prediction of disk savings. To stop your own in-flight `thread.size`, close its
request connection. The complete request is dispatched before Core observes peer
EOF; that EOF cancels this request's observation even if it has not registered
for `operation.cancel` yet. If Core observes EOF before inspection admission,
no measurement read starts; otherwise Core interrupts an active measurement.
Closing is not a settlement receipt: the client receives no cancellation reply
on that connection and the measurement may already have finished. An independent
caller with the exact operation ID can still use `operation.cancel` for an
already registered measurement; if the measurement is cancelled while its
connection remains open, its result is `{status:"cancelled", thread_id}` with no
byte counts. This connection-scoped cancellation does not undo accepted
mutations. No all-Thread variant, cache, background measurement or attempt to
keep results current after writes.

thread.create/set/fork accept optional `agents`; thread.get returns required
`agents_path`. At the time of this change, protocol 2 was retained for this pre-1.0 additive change; protocol 3 was introduced later by Issue #244 A2; protocol 6 was introduced after #288; protocol 7 was introduced by #340; protocol 8 is current after #337.
See [the reference contract](agents-reference.md) for validation, relative paths,
atomic mutation and context_changed/agents_reference delivery.


## Pending Input Operations (#52)

Adopt [pending messages](pending-messages.md). `message.send` accepts optional
`now: bool` (default false); its typed MessageAccepted result reports `now` as
the explicit foreground-release choice. Normal input queues at the next request
boundary. Neither mode cancels response generation.

`message.cancel` is a receipt-backed database mutation with `message_ids`, a fixed
list of1..128 distinct nonempty IDs. Its `items` retain each ID and typed outcome
(`cancelled`, `already_cancelled`, `already_admitted`, `already_answered`,
`reply_cancelled`, `not_found`, `forbidden`, `unavailable`),
with optional thread_id/archive_draft_id. Per-ID domain failures permit partial
success; a storage failure rolls back the transaction. Any model or human caller can cancel queued input in the target Thread. Admission/path facts
are checked in that transaction. Replay returns the original saved result.
Internal receipt metadata is projected by its saved assignment fields, without
relaxing public DTO unknown-field rejection or losing the immutable assignment.

Human Turn interruption is deliberately an in-process TUI operation, not a new
model wire command. Exact Turn targeting, durable intent, Run-stop priority and
model notification follow the adopted design; existing lifecycle enums remain.

### Failure-driven context editing (#50)

`compact --maximal` selects ContextEdit action maximal with no from/to nodes;
`/compact-max` is its TUI counterpart. It calls no summary API and does not
resume a Run. Edit results replace token estimates with before_characters,
after_characters and changed_suffix_characters (replay JSON Unicode scalars).
No target_tokens field remains. `thread.get.context_usage` uses bounded display
readback: up to 33 recent Turns, 201 replacement candidates and 201 output
candidates for the selected attempt. Incomplete evidence is explicit; an unknown
`next_request_pending` is not false. `thread.get` does not include whole-Thread
`usage_totals`; use `usage.get` for the exact aggregate. The #346 wire change is
qualified with the Protocol 9 IPC client pairing, after Protocols 7 and 8. A
client view that shows the exact aggregate pulls `usage.get` when shown and
displays unknown until that read succeeds. Conversation and sidebar reads do not fetch exact totals.

## Exact named recipient (#514)

`message.get` and `message get --message ID` return `named_recipient` when
that message was admitted as a named ask. See the [exact message contract](reply-expected-messages.md#message-get) and
the [pending protocol allocation](protocol-versions/71.md).

`message.get` と `message get --message ID` は、指定メッセージが名前宛ての
依頼として受理された場合に `named_recipient` を返します。

## Message sender inspection (#59)

`message.get.sender` and user-node `NodeProvenance.sender` expose saved sender
facts through `receipt.message_node_id`, not the receiving Run's starter.
Sender kind is `model` (verified Origin identity, five credential-free IDs),
`external_cli` (new message.send without Origin), `human` (in-process draft/edit
submission), or `unknown` (no sufficient saved evidence). Legacy bare complete
OriginIdentity JSON remains factual model provenance; legacy null/empty or
incomplete evidence stays unknown. This is a read-only provenance projection,
not an old Core request-format compatibility path or identity reconstruction.
Sender IDs do not require the originating Thread to still exist.

`message.send` also accepts optional `human` (boolean, default false, omitted when false): `shellboy chat`
sets it when stdin is a terminal so the sender is recorded as `human`, as for a TUI submission. It is an
unverified client claim, never authority, and is ignored when a model Origin is present (kind `model`).

`message.send` accepts optional `sender_label` (`--sender-label`): at most 64
Unicode scalar values, no control characters or Unicode line/paragraph separators.
On `message.ask` and every `message.reply` arm (text, accept, and decline),
explicit `sender_label: null` is equivalent to omitting it. By contrast, a present
`answer_schema` or `answer` must be an object and rejects `null`.
Empty labels are allowed. Labels are self-asserted display metadata, never
identity, authorization, ownership, stop, retry or cancellation authority. Store
kind/label alongside existing top-level identity fields in `receipt.sender_json`;
keep the top-level `thread_id` used by queued-message cancellation unchanged.
No schema/table/migration is added. Input cannot select a sender kind or IDs;
Control derives them from the authenticated Origin or the trusted internal send
entry point. Cross-data-dir CLI still strips Origin, retaining only the label.
Admission appends the received body, not a sender or reply notice. Replay and
request inspection derive at most one developer preamble immediately before the
body from the canonical admission receipt for that body and its creation Thread.
It includes sender kind, the saved model Thread ID, a non-human sender's unverified
label, and the exact reply command or original reply-to ID as applicable. It does
not consult mutable duty state or expose human-only duties. Neither the derived
preamble nor a substitute notice is stored. Legacy admission nodes retain their
raw data and ordinals; replay and normal TUI skip them, and item projection
returns them as `model_context` with no items.

TUI sender display is confined to F6 message details (including the original
page), fetched on demand through existing bounded original reads. It labels a
self-asserted label `名乗り：…`, separate from verified sender kind/IDs. Unknown
sender facts carry a human-readable missing-evidence explanation in F6, including
old records, without changing the wire `unknown` kind. Conversation band styling,
indexing and refresh scheduling are not redesigned here. Unknown evidence never
becomes a claimed human or external CLI merely from message role or absent Origin.

The existing conversation source classifier recognizes newly recorded `human`
receipts as its established Human category, without adding a new badge or
reading labels. Its historical null/Human display convention remains unchanged
by scope; it is not evidence of verified sender identity. Sender inspection in
CLI/F6 reports such legacy null receipts as unknown. No renderer/layout or
index-refresh change is part of this preservation adjustment.


Decision D-006 (#68) explicitly preserves the conversation's historical null/Human
band convention to avoid changing all old inputs' appearance. New external_cli
objects fall into the existing generic input category instead, so the claim that
all conversation rendering is unchanged would be inaccurate. CLI provenance and
F6 remain evidence-based unknown for old null receipts; the human band is not a
sender fact. This follow-up changes documentation and F6 explanation only, not
source classification, bands or #41 rendering.


## End-message read projection (#65)

history.read accepts optional end_message_only (false by default; omitted from
ordinary serialized requests). It applies only to assistant_response originals,
selects the last assistant message with phase final_answer or the last unphased
assistant message, and excludes reasoning/commentary. Its history.read.end_message
cursor scope is distinct from the unchanged ordinary history.read scope; node,
revision and UTF-8 cursor binding still apply. Missing final messages are explicit
unavailability, not fabricated answers. No provider/API execution format or
stored payload changes. The exec client uses this projection for local Schema
validation rather than parsing reasoning as an answer.

## History-index policy visibility (#71)

#254: `IndexArgs.kinds` (optional repeatable words: the six node kinds or `all`) adds
kinds to `indexing.auto_kinds` for that command's Thread/all selection;
`FeePreview` gains `excluded_sources` (approximate: sources of other kinds in the selection, deduplicated across selected Threads), `kinds` and `indexed_outside_selection` (kind -> sources the active space holds that a `--scope all` rebuild would drop; that rebuild is refused without `--kind`); `IndexStatus` gains
`auto_kinds`; history `scope_status` gains `auto_kinds` and
`kinds_not_auto_indexed`. These are additive fields without serde defaults on
responses (owner and client are the same build). `index retry` rejects `kinds`.

HistorySearch now returns `{items, auto_history, degraded, scope_status}` instead
of a bare hit array. Disabled automatic ingestion is an explicit partial-coverage
warning, not a claim of measured missing counts. Existing IndexHit provenance and
span semantics remain unchanged. IndexStatus emits the actual auto_history bool. The #71 review explicitly adopts
serde defaults for its additive auto_history (false when absent) and
held_auto_history (0 when absent) projection fields. This narrow decoding rule
does not change the configuration default (true), permit unknown request fields,
or add Core data/schema compatibility paths. held_auto_history counts pending
automatic entries excluded from pending while auto_history is false.

## Owner paths in status (#603)

The unscoped external activity `status` includes the running owner's resolved
absolute `data_dir` and selected absolute `config_path`. It reads startup facts
without opening those paths. Thread-/Run-scoped and memory replies are unchanged.

## Owner memory observation (#80)

StatusArgs.memory defaults false. True selects an owner-wide runtime read-only
observation (no immutable receipt), exclusive with activity scope/time/state/page
filters. It uses existing UI event/update delivery for a request-completion reply,
not a new work queue. Native collection shares existing control-file admission and
does not touch the DB worker. Other status queries keep their existing projection
route. Cancellation discards the reply; native file tasks retain their existing
permit until real exit. No persistent schema or local protocol version changes.

## Thread observation extension (#74)

See [Thread observations](thread-observation.md). WaitArgs adds optional after;
WaitCondition adds thread_settled with explicit Thread IDs and settled-state
filters. Existing any-condition results keep their shape, with a Thread cursor
and snapshot.changes/more when these conditions are present. ThreadSummary and
ThreadDetails add last_end_message/last_input optional saved-fact objects. They do not
change lifecycle, authorization, MessageSender identity or model-facing tools.
At the time this historical section was written, Schema16 contained only derived indexes and protocol version remained 2; Issue #244 A2 later advanced the wire handshake to protocol 3; #275 later advanced it to protocol 4.

## Terminal-free startup rows (#5 stage 2)

`serve` is a local process adapter, not a new IPC operation. After taking the
owner lock and allocating the instance ID, it flushes one stdout JSON row with
`protocol_version`, `event: "starting"`, `instance_id`, and absolute UTF-8
`data_dir`, before writing the first `startup-progress.json` record (#556).
Lock refusal emits no starting row. If the resolved path is not UTF-8 or the
starting row cannot be written and flushed, startup fails before beginning the
session or publishing progress. This row identifies the attempt, not
readiness: its `instance_id` matches the progress record and later `ready` row.
The readiness row
has protocol_version, event/state `ready`, absolute UTF-8 data_dir and instance_id;
it is not an operation Response and does not issue an operation receipt or use
an inherited Origin. It is flushed only after IPC binding and dispatcher startup.
Startup failure is one stderr JSON object with protocol_version, ok=false and
error; there is no `ready` row on startup failure. Failure to write readiness closes
the prepared session before reporting failure. Existing IPC commands, version,
validation and authorization remain unchanged in this startup-only stage.

## Explicit owner shutdown

owner.shutdown takes instance_id and requires a durable operation receipt. Only
serve owners accept it; local IPC/OS access remains the authority, not a human
label. It does not change conversation context. Result state=accepted with
shutdown_complete=false acknowledges committed acceptance at that instance,
not successful process termination. The session final stdout row event=stopped
reports state=stopped/failed and ok after cleanup. Startup cancellation instead
reports state=cancelled without a ready row. All rows carry protocol_version;
normal ready/stopped rows identify the session; cancellation before readiness
may carry null data_dir and instance_id.
No final row is guaranteed after force-kill or a closed output receiver. CLI
shutdown requires explicit data-dir, reads that endpoint rather than inherited
owner variables, and pins the request to its instance. Old saved acceptance
remains inspectable but does not authorize stopping a restarted owner.

Run get optionally includes `waiting_reason` for a protected in-flight context
edit on its exact live Run/active Turn. Fields identify kind, primary operation,
action, accepted_at and operation_count; no completion time or OS state is
inferred. Empty/terminal/ordinary background runs omit it. Same saved projection
feeds the TUI, without a new Run/Turn state or protocol-version change (#102).

## Grouped saved usage (#101)

`usage.get` optionally accepts `group_by` (`hour`, `day`, `thread`, `model`, `shell-exit`), `timezone` (`local`, `UTC`, fixed signed HH:MM), `limit` (1..168), and
`cursor`.
Timezone/limit/cursor require grouping; existing scope exclusivity still applies.
Grouped unscoped reads span non-deleted Threads, not an implicitly selected Thread.
Model groups use saved `model_attempt.model_id`; they retain the same bounded
period seek and omit summary-compaction queries because records have no model
attribution. Summary fields are explicit null/unknown with
`coverage.summary=not_attributed_by_model`, never assigned to a guessed model.
For `shell-exit`, terminal records group by owning Thread and persisted exit code; null codes are unknown. Ownership follows `owner_run_id` to `run.thread_id`.
The default last24h/max31day saved-start period, 10,000+1 candidate scan bound,
frame-sized grouping by default except for `shell-exit`, group/scan cursor,
window-local statistics, unknown coverage and max-attempt
references are defined in [usage aggregates](usage-aggregates.md#bounded-grouped-cli-readback-101).
The response exposes `items`, `more`, `next_cursor`, `requested_period`,
`scanned_candidates`, `matched_attempts`, `scan_truncated`, `scope_complete`,
`statistics_scope`, coverage and observed `elapsed_ms`. Only `shell-exit`
reports `excluded_time_count` and `outside_period_count`. See the
[grouped usage wire change](protocol-versions/65.md#grouped-usage-seeks-the-requested-period)
for cursor expiry and removed fields. No receipt or new lifecycle state is created. Existing ungrouped response shape is unchanged.

## Optional Deletion Target Marker (#122)

`thread.delete` accepts the optional `args.preview_marker` additively under the
contract introduced in protocol 5; older protocol-2/3 notes about the original change
are historical, not the current wire version. The marker contains
`thread_count` (1..257) and `ids_hash` (64 lowercase SHA-256 hex characters).
Old requests omitting it, or using null, retain unguarded current behavior;
serialization of None omits the field. Preview responses include the marker or
null plus `preview_marker_unavailable_reason: "input_limit"` for incomplete
bounded target selection. A marked execution recomputes the bounded selection
inside its write transaction and returns typed `preview_stale` before deletion
when identities differ or cannot be enumerated completely. Re-preview and obtain
new human confirmation; never automatically retry the mutation. See
[deletion-impact](deletion-impact.md) for canonical hash encoding and bounds.
The marker is not a permission token, Run-state snapshot or GC byte estimate.

## Single-attempt usage facts (#142 part 1)

Protocol remains v2. `usage.get` adds optional `attempt_id`; this selector is
exclusive with Thread/Run/Turn, children, time window, grouping, timezone,
limit and cursor. It returns one attempt's IDs/state, bounded standard `usage`
scalars and `prompt_cache_diagnostics` (provider object or JSON null). Missing
attempts return `target_unavailable`; aggregate requests/output stay unchanged.
See [cache diagnostics](cache-diagnostics.md) for bounds and ownership.

### Namespace Failure Copy (#152, Next Release)

Application-generated Unix namespace-creation failure text and its recovery hint
are English before any interactive locale is available. Keep `io_failed`, the
`local_ipc` component, the original reason, and all existing directory/lease/
permission/path guards unchanged. Source details are not translated. This copy
change is for the release after 0.6.0, not the 0.6.0 integration batch.

## Model recovery next actions (#400)

A saved model failure is an `ApiError`: `model_auth` covers missing local credentials
or a structured 401/403, `model_request_rejected` covers other structured 4xx except 408, 429, and
recognized usage or context limits,
and `model_request_failed` covers other failures. No provider prose is interpreted.
`message` retains the failure evidence; `hint` is Shellboy's next action. Typed
transport diagnostics supply the same cause-specific hint to recovery and
`connection.test` (catalog GET and opt-in POST). Existing reset and filter
handling is unchanged.

Turn items in `status` and retained status observation can include the saved
`message` and `hint` from the same record the TUI reads, at most 512 characters
per field. They do not include the error's `details`. `reason` selects the saved
`kind`, then `code`, then `reason` (e.g. `previous_instance_interrupted`). Missing
text is omitted. Observation remains read-only; the text does not imply a retry.

### Configured connection names (#504)

Connection names in `[connections]` are limited to 256 UTF-8 bytes, excluding
TOML quoting and JSON escaping. This is the existing connection identifier
limit used by credential operations. Loading an oversized name fails with
`config_invalid`; `config.set` rejects it with `config_invalid` and
`details.written: false`. Neither path truncates or renames a connection.
This is a bound on configured names, not a rewrite of historical records.

### Delivery, credential, startup, and storage actions (#400)

`message.send` and `message.get` can include a `hint` for held input, derived
from the existing receipt reason. Acceptance still does not establish delivery.
`config.set` includes a `hint` when its result requires an owner restart;
credential rejection uses the existing error `hint` without exposing values.
Terminal startup errors can include `details.startup_stage` and a next action;
this phase is descriptive, not persistent owner state.

Skipped instruction warnings carry `path`, `reason`, and a reason-specific
`hint` in Thread and Run/status readback. `storage.status.advisories` is omitted
when healthy. Each entry has a typed `reason` and a `hint` independently for
logical usage or volume free space. `disk_free_unknown` does not imply a hold.

## Content-filter recovery facts (#159)

`turn get` and `run get` keep the existing `recovery_hint` JSON string. For an
incomplete conversation attempt its saved ApiError details additionally contain
`content_filter`: `reason`, `reason_recorded`, bounded `facts` (each has `path`,
`value`, `recorded`), `limited`, and stable `next_actions`. `recorded=false` is
unknown evidence, not a provider-returned false/null; `recorded=true,value=null`
is a returned JSON null. Provider path components are JSON-pointer escaped, not
renamed or translated. `limited=true` explicitly marks omitted/truncated facts;
original saved response/audit data is not changed. The response/protocol version,
Turn/Run state, saved IDs, retry admission and explicit resume semantics do not
change. Human UI projections translate only generated labels and guidance; copied
hint bytes and raw detail JSON remain canonical, not translated prose.

## Unix Namespace Diagnostics And Last-Resort Data Directory (#163)

After the existing XDG, OS user temporary and system temporary bases are
exhausted, the owner may use a fresh random `sb-<uid>-<random>` namespace
directly under its data directory. This avoids creating a persistent shared
`ipc` directory. The data-directory base must pass the same absolute-path,
owned-0700, canonical ancestor and socket UTF-8/103-byte checks as a private
runtime base; OwnerLock validation alone is not sufficient. Existing ordering,
locator-before-mkdir, eight attempts per distinct base, socket ownership,
identity-aware cleanup, Linux lease and live-socket preservation remain.
Restart cleanup recognizes only the exact current data-directory base under the
same validation, not an arbitrary locator path. Windows named pipes are unchanged.

If all bases fail, startup returns bounded aggregates of candidate type, fixed
reason code, optional numeric OS errno and count; paths, generated names, raw
OS error text and environment contents are omitted. Hint text prioritizes
permission/sandbox denial and path length, otherwise advises checking the
specific summarized conditions and using a short private XDG_RUNTIME_DIR.
All startup-generated text is English. No setting, transport or endpoint JSON
schema changes. Actual lower-level syscall failures remain distinct from a
candidate rejected before mkdir; aggregation must not grant deletion authority.

## Explicit Replies (#194 Step 2)

The adopted [reply design](reply-expected-messages.md) adds `message.ask` (replacing the original `expect_reply` field on `message.send`),
`message.reply` (`message_id`, text, optional sender label),
`reply_received` to wait conditions, and `reply_cancelled` to cancel outcomes.
`message.get` removes `answer_node_id` in favor of optional `expect_reply`,
`reply`, and `reply_to`. `thread.get` exposes `pending_replies` `{owed_by, asked_by}` counts (`{count, exact}`, exact through 16); `message.list` pages the duties. `message.recipients` takes `limit` (1–200, default 50) and an optional live `cursor`, and pages `{name, pending: {count, exact}}` in name order for named recipients only; `count` is exact through 16 and a lower bound of 17 beyond that.

A named Inbox can opt in to committed request facts. On any unfiltered awaiting
page for an exact `to` name, including a continuation using `next_cursor`,
`message.list` accepts `include_change_cursor: true`. The resulting
`change_cursor` fences the rows read by that request at their committed cut.
The seek cursor remains a live position, not a snapshot or a fence for
previously accepted rows. Named rows on every page include
`thread_id` and `order_key` (the existing creation timestamp and receipt tie breaker).

Pass that event cursor and the same exact `named_request_recipient` on
`events.wait`. A `named_request_changes` offer contains at most 64 facts
for that recipient from a single committed unit. The `pending` disposition
carries the same canonical row as the fenced page; the `replied`, `ignored`,
`cancelled`, and `recipient_deleted` dispositions carry only the key and
state. No answer or cancellation actor is included. An absent extension is
not a membership change. A `gap: true` extension (without facts), or an
expired event cursor, requires one new fenced first page and retires the old
continuation. A reader can subscribe after a page but cannot recover missed
fact bodies from the clock: it repairs instead. If recipient-index eviction
puts a named Inbox behind its coverage watermark, only this named observation
reports a gap; the ordinary event cursor stays valid. A missing recipient at
or above the watermark has no missed mark. Quiet timeouts do not invalidate
the named Inbox.

### Join a named page on a shared EventsWait (#652)

With the `events.named_request_fence` capability, a complete named reply also
carries `named_request_unit_cursor`, an opaque token for that one committed
unit in the exact recipient and owner epoch. It is absent on a gap. It is not
an ordinary cursor and cannot resume a wait. An older request may have been
armed before a new first or continuation page returned its `change_cursor`; its reply can
cross that page fence without explicitly stopping there.

Keep at most that one named reply while joining the page on the next
request on the same wait lane. Pass the ordinary reply's `change_cursor` and
exact `named_request_recipient` as usual, plus `named_request_fence` with the
page's `page_cursor` and, if present, the held `unit_cursor`. Only one
of each token is allowed, each at most 1,024 bytes. A wrong epoch, invalid
unit scope or impossible unit bound cannot prove the join.

The observation returns `named_request_fence` on its next ordinary reply,
even without a mutation. `position` (`before`, `at`, `after`) compares the
page fence to the **request's** ordinary cursor, not the reply endpoint.
`coverage` classifies the named interval from the page through that request
cursor:

- `covered`: the interval is empty or the owner proves no named change; no
  held unit should be applied.
- `apply_unit`: exactly one covered unit follows the page and matches the
  supplied token. Apply the previously held complete unit, not a replay.
- `gap`: coverage is incomplete. Use the existing bounded first-page repair.
- `not_reached`: the page is ahead of the request cursor. Advance ordinary
  coverage as usual before retrying the comparison.

A normal named extension in this same reply covers the new request interval
only. Ordinary page limits, marks and continuation are unchanged; joining
never rewinds that cursor. The owner uses the existing bounded recipient
marks and eviction watermark only; it does not record a client checkpoint,
load SQLite, fetch older bodies, or start a second wait. An ordinary resync
is not a successful join. The frame maximum and named fact limits are
unchanged.

Reply eligibility, authority, body creation, delivery, and terminal-state CAS
commit atomically. Operation replay returns the saved result, not a second
reply. The receiving Thread's model, or a caller without an Origin, may reply after application.

## Change hints `events.wait` (#243 stage B)

Adopted from [events-and-external-protocol](events-and-external-protocol.md). `events.wait`
is a read-only runtime-route long-poll: no receipt, no `app_meta` row, no DB access, no
wait graph or Turn `waiting` state. Args: `after` (optional opaque cursor), `thread_ids`
(0..64 non-empty IDs, 0 = all), `timeout_ms` (default 30000, 0 allowed). Result:
`status` (`baseline | changed | timeout | resync_required`), `cursor`, `changes`
(`{thread_id, seq}`, ascending by seq, at most 64) and `more`.

The cursor is base64url JSON `{v:1, instance_id, seq}`. A cursor from another owner instance
or with `seq` below the clock's eviction floor returns `resync_required` with a current
cursor. A malformed cursor within the size bound, or one ahead of the clock for this
instance, returns `cursor_expired`; omit the cursor for a fresh baseline. A token over
1024 bytes returns `invalid_argument`. Without `after` the call returns `baseline`
immediately. When `more` is
true `cursor` is the last returned seq; otherwise it is the clock head read in the same lock.

The clock lives in `Control` (`src/control/change_clock.rs`): one sequence number per
`Control::changed` call, latest sequence kept per Thread, at most 4096 Threads (oldest
evicted, raising the floor). Memory only; it dies with `Control`, has no task or queue, and
the owner keeps nothing per client. The call holds one [wait permit](#ipc-admission),
returns on a matching change, timeout, caller disconnect or owner shutdown, and is
cancellable by the shared runtime-observation wrapper. Models may call it.

### Canonical Thread summary after-images (#638)

Owners advertising `events.thread_summary` can include `changes[].summary`.
It is a complete `ThreadSummary` for that `thread_id`, in the canonical exact-ID
`thread.list` projection (default archive mode, no root/state restriction or
activity/descendant enrichment). When absent, the entry remains a hint; absence
is **not** evidence of deletion. Receipt mutations publish on the serialized DB
writer after commit, before another write can overtake projection. The clock
keeps one mark per key, so a newer hint replaces any older image. Other publishers
stay hint-only. No DB reads run in `events.wait` or under the clock lock.

`ThreadSummary.detail_revision` is a saved, per-Thread monotonic revision for
Thread-only settings: working folder (cwd), connection, model, effort, agents path, and the five
compaction/output overrides (`auto_compact_at`, `auto_compact_target_percent`,
`summary_max_chars`, `max_tokens`, `spill`). It advances on actual changes to
those saved settings, not on summary-only edits or no-op writes. The exact-ID
list and its after-image carry the same revision. It is not a revision of the
whole `thread.get` reply: derived fields follow their own facts. In particular,
`config_changed` still requires refreshing details that use effective defaults;
instructions, usage, compaction, and activity retain their existing reads.

The clock first selects at most one ordered page of a committed writer unit's
changed keys demanded by current waiters. The writer projects only those keys. Images are handed off only to requests already waiting at the unit's
change-clock position; they are never retained on a mark or replayed to a future
wait. Each handoff fits the existing page limit and each encoded image is at most
4 KiB. A missed handoff, older cursor, or projection failure leaves the ordinary ordered hint. Count-only child totals, enriched
descendants, History and file contents continue to use their own reads.

The canonical exact-ID `thread.list` can return `change_cursor`, an opaque fence
from the **same** change clock for its SQLite snapshot. An unfenced read (including
a clock advance while pinning the snapshot) cannot establish coverage. Subscribe
with that cursor and the same Thread scope. Do not use `read_sequence` as an
event cursor. For covered, already-loaded keys, replace the row from the image
without re-reading it. Apply only in the current owner/epoch/scope, drain `more`,
and do not let an older read overwrite a newer accepted image. Sequence holes are
normal because the clock coalesces and filters. A resync, reconnect without proven
continuity, scope change or missing baseline requires requalifying bounded reads;
no image proves membership of a filtered/sorted page or an unloaded row. Keep the
last accepted same-scope display while requalifying. Numeric child totals remain
hints; they would need a fence and budget for their own shape before being pushed.

### Owner-wide Active membership (#646)

`thread.active` takes empty args. `coverage: complete` returns canonical
summary rows and an instance-qualified `change_cursor`, including an empty
array for a proven empty set. `coverage: incomplete` returns neither a cursor
nor a partial set. Archive is not an exclusion. A Thread is a member when its
canonical activity is neither idle, stopped nor completed, or its pending
named-human duty count is positive.

The read takes one snapshot on the serialized owner writer, outside the change
clock lock. The canonical saved-summary source owns eligibility. Discovery uses
that same eligibility before the 200-member limit plus one overflow probe, then
projects the admitted IDs as one bounded batch. Superseded failed Runs do not count toward that limit. Discovery
gets one existing SQLite progress interval (1,024 steps) per possible result
including the probe, capped at the existing bounded storage job budget
(131,072 steps). Exhaustion, member overflow, or a row over the 4 KiB image bound
returns incomplete. No membership table or additional index is stored.

Resume the existing owner-wide `events.wait` from the fence. Each offered
summary has a Core-computed `active` boolean in the same JSON row. Upsert by key
when true and remove when false. A false row does not mean the Thread was
deleted.

An `EventChange.thread_facts_seq` is the position of the latest ordinary saved
Thread change in the reply's cursor interval for that Thread. It is absent if
the entry carries only a hold release and placement hints. The ordinary key
can coexist with `pending_hold` in one entry, including when a later release
coalesces an earlier ordinary change. The existing `seq` and placement hints
retain their original ordering and consumers. A scoped hold cohort is offered
on the same wait and never implies an ordinary facts read by itself.

An `active_unchanged: true` entry is a classified notice with no
unseen membership-relevant mark for that key. A preserving notice that
coalesces an unseen relevant mark carries only the proved `active` boolean,
if available; otherwise it leaves a gap. A full summary is only attached to
its own committed sequence. If a page boundary would pass a superseded
membership mark before its preserving notice can be delivered, the clock
returns resync rather than advancing an apparently covered page.
An unknown mark without an image, a missed offer, or a resync requires a new
bounded baseline. Unrelated output and live text do not disqualify an armed
summary offer. The clock selects each armed reader's next page from the keyed
audience; its cap is per page. Offers share rows by key and are pruned against
the delivered page. Final bulk shutdown repair invalidates coverage at commit.
No old state is captured and no membership edge is replayed.

### Saved Outputs after-images (#698)

`outputs.window` reads an ordered prefix of each saved list and an event
cursor at one writer-selected cut. The row limit is `DEFAULT_LIST_LIMIT`.
Artifacts have bounded fields; `artifacts_truncated` marks a row limit.
The shared content budget is `MAX_FRAME_BYTES` less the computed worst-case
empty Outputs success envelope, including the bounded (1,024-byte) `operation_id`
and Thread ID, the event cursor, both list continuation tokens, and the longest
compatible marker. Artifact rows are
charged first; attachments use the remainder. Unlike History pagination,
Outputs needs the same prefix at a saved cut regardless of the operation ID so
Wait can repair the same boundary without a second cursor or a per-reader cache.
`attachment_window` is `complete`, `row_limit`, `byte_limit`, or
`first_row_too_large`. The last case reports that the first attachment cannot
fit and returns no attachment rows; it does not skip ahead or truncate paths.
A truncated nonempty section returns `artifact_next_cursor` or
`attachment_next_cursor`, exactly as the corresponding unfiltered Thread list
would continue after that row. With `first_row_too_large`, omit
`attachment_next_cursor`: a person can request `attachment.list` from the start
because there are no shown attachment rows to reread. `attachment_next_cursor`
uses the attachment order watermark from the same saved cut as its rows.
Like `attachment.list`, history changes do not expire it. Complete sections omit
their token. These are explicit list continuations, not event cursors, and
change events do not update them.

`events.wait` with `outputs_thread_ids` requests saved coverage for exact
Threads. Apply artifact entries by key, then order by descending update time
and ID and trim to the row limit. An entering boundary row is included.
When present, `artifacts_truncated` updates the artifact window marker.
For attachments, apply changes by key: insert or replace an upsert marked
`in_prefix: true`; discard that key from the displayed prefix for an upsert
marked `in_prefix: false` or a tombstone. An out-of-prefix upsert is still a
saved after-image, not a deletion. Order by selection order then ID, trim to
`attachment_prefix_len`, and update the `attachment_window` marker. The owner
carries unchanged rows proved to have entered, so the client need not
recompute encoded sizes or fetch other rows. The projector uses the committed
cut, the affected ordering keys, the lower bound from removed paths, and the
bounded artifact byte range. If it cannot prove an unchanged row was already
shown or supply a proven entrant, it reports scoped loss; writers do not
capture earlier prefixes. Attachment removals are true selection tombstones. Deselection is represented by the saved row with
`selected: false`, not by a tombstone. A row displaced by the prefix boundary
is not deleted. Live path checks remain in the enriched detail read.

The owner records explicit transaction-local effects, including rewind and
managed-file retention. Retention resolves affected keys for armed exact-Thread
readers only, seeking changed paths through the attachment reference index.
Only matching selection keys count toward the existing
`MAX_EVENT_CHANGES`. If the unit or encoded frame budget cannot prove and carry
every required row, the owner reports Outputs coverage loss for that scope;
it never labels a partial delta complete. Loss, a gap, and reconnect each require
one bounded window read. Keep the last shown content until that read commits.
Covered changes require no list read. There is no replay cache or separate clock.

### Selected History after-images (#642 slice 1)

The Studio follow-tail path uses the same ordered `events.wait` publication as
Thread summaries. With capability `events.history_image`, `history_thread_ids`
opts an existing wait into images for up to the existing Thread-filter bound
of exact Threads. An explicit change filter must include every History key.
A qualifying wait can receive one canonical `HistorySnippet` in `changes[].history`
for a proved single-node append after the writer commits. Replacement, path
rewrite, tombstones and finalization are hints in this slice. The image carries the base/result selected-path revisions, the
resulting total, the selected ordinal and node ID, and the predecessor for an
append. A changed key without a complete offer does not remove a node; it
requires requalifying the affected selected window. A newer unproved change
cannot preserve an older offer across coalescing.

A scoped wait may set `history_display: true` to request the selected display
profile instead of the excerpt-and-items profile. It carries the same row
identity and placement plus one complete bounded `history.read(display)` extent.
The owner projects and admits each demanded profile once; a subscriber receives
only its own profile. The default excerpt-and-items image is unchanged.

For requested History keys, `changes[].history_revision` is the selected-path
revision published with the keyed change, including path rewrites without a live
reply. An unchanged revision is not a History gap. An advanced revision without
a qualifying image, or `history_coverage_lost: true` when the committed revision
could not be proved, requires one new selected baseline. If the ordered page
would pass a requested History fact before its keyed notice, it reports
`resync_required` instead. Resuming from an accepted fence does not repeat
that loss. Preview, activity and pending facts remain independent.
A display-enabled `conversation.observe` admits whole rows against the encoded
response limit. `display_coverage: "frame_limited"` denotes a shorter contiguous
cut (the largest fitting suffix for a tail read), with the same selected path
revision, total, tail identity and change fence. `"complete"` covers the complete
requested range, not the entire conversation.

An unanchored tail window (`ordinal` and `node_id` omitted) with `items: true`,
`include_placement: true`, and `excerpt_chars: 4096` returns a `change_cursor`
paired with its database snapshot. The image uses the same item and excerpt
projection for one row. Other reads keep their requested projection and do not
return the fence. Only a qualified same-owner, same-scope tail may apply the
image. An armed wait's coverage is checked against the selected Thread's last
change, not against unrelated sequence advances. The owner admits the key to
the next deliverable page using ordered marks before loading or encoding its
History body. A requested cursor cannot enter this audience before owner-clock
validation. Only the original audience can receive the offer. An
adopted live reply settles in the same clock cut as its append; for a wait that
includes text, the delivered append page also covers that attempt disposition.
Closing the producer stops new input; the terminal cut removes the published
reasoning activity.

Core captures the provider's typed source-item identity and order when it admits
public reply text. Use the Anthropic content-block index, the OpenAI Responses
item ID and content-part index, or the Chat Completions choice and its text/tool-call boundaries. An
adapter without explicit item IDs derives item identity from its block or
tool-call boundaries, not from a comparison of the entire terminal output.
These identities are internal to Core and do not change the wire format. The
single live reply row streams only proved parts of the leading public item of
its attempt. Unqualified text appears only at terminal adoption. The retained
prefix spends the writer source budget, not the rolling delivery-ring budget.
Later items from that attempt wait for terminal adoption. A new attempt after
a tool result reserves a fresh reply ID and streams its own leading item
normally.

The terminal writer reconciles each published part independently. The committed successor
of a published item keeps its reserved row ID and may extend the visible text
in place (for example, `A` becomes `AB`), but must not retract or duplicate it.
Text after a tool belongs to a different item and is appended in provider order
as its own row. Unrelated terminal output is left intact. On failure,
interruption, or cancellation, the writer saves the text already published as
commentary under the same ID before retiring the reply. The selected tail only
grows during settlement; deliberate History removal is separate.

The provider output ledger (`output_item`) keeps every terminal item exactly as
the provider returned it, at its provider ordinal; adoption never prunes it.
One projection classifies each matched published part as represented (the
reserved row already shows it), compatible remainder (the terminal text extends
the painted prefix; the rest follows in provider order), or incompatible
terminal content (the terminal text does not start with the painted prefix; the
painted row stays unchanged and the whole terminal part is saved as the
following row). Adopted `assistant_response` rows carry `canonical_output:true`:
their payload is the History display projection only, and model replay reads
the ledger items each row owns, in ordinal order, so every provider item is
replayed once and no display text is replayed as an extra part.
Initial
selection, reconnect, scope change, oversize and unproved continuity use the
existing bounded read. The source and encoded row admission derive from the
existing History item-source limit and space left after the native event frame
reservation. Do not project or retain
History bodies for unscoped waits, replay bodies, or widen independent hints.

Group counts stay a Studio projection: apply the canonical row's kind and tool
associations against the accepted group baseline, using the same deduplication
as the bounded read. Do not infer a group from a Core Turn ID or replace a
known count with unknown during requalification. The wire pairing includes
TUI, but slice 1 does not opt TUI into the capability or change its reads
(#645). Pending hold facts are separate (#643).

Protocol 7 adds required `config_changed: bool` to the strict `EventsWaitResult`.
`ChangeClock` retains only the newest global config change sequence, separately
from its bounded per-Thread entries. Every caller compares that entry with its own
cursor; no waiter consumes it. It ignores the Thread filter, has no Thread ID, and
can yield `status: changed` with an empty `changes` array. Baseline and resync return
false; a cursor after the mark does not see it. `config.set` records it after any
successful file write, including a restart-required write, and `credentials.set` that
newly stores a key for a connection that had none and a `credentials.clear` that removed a
stored key record it at the stored change (only a stored key's presence is reported by
`config.get`, so replacing or re-setting a key does not mark); refused and no-op writes do not. Readers use `config.get` to reread both on-disk and loaded values. The marker
contains no config values or diff and adds no event path, persistence, cache, or poller. Successful layer writes publish the same hint after commit, including enable/disable and Thread-scoped writes; readers refresh the layer view they display. There is no scope field, so clients must not infer the affected Thread from the hint.

Successful `layer.add`, `layer.update`, and `layer.remove` return `outcome` as
`changed` or `unchanged`. An update without a source that leaves values the same,
or a removal that names no registration and finds no layer, is `unchanged` and
emits no hint. Replacing the source always changes the registration, even if its
text or path matches. Refused writes still return an error. `layer.update` and
`layer.remove` accept an optional `registration_id` as the registration the
client last read. When present, the saved layer must still carry it, for a
toggle, a source edit and a removal alike; otherwise nothing is written and the
request fails with `operation_conflict`, `details.reason`
`expected_registration_changed`, `request_may_have_been_applied: false`, and
`details.current` when the layer still exists. A missing layer also fails this
way. Without it there is no check: source replacement is last-writer-wins, and
enable and disable set the value. The Thread AGENTS.md and launch layers have no
registration, so naming one for them is `invalid_argument`, and so is naming one
on `layer.add`. Only a committed `changed` result emits `config_changed`.

`index_changed` and `retention_changed` (#311) are required marks of the same kind,
also retained as the newest sequence only. The index service records `index_changed`
after any committed change to saved index state, including the profile pause
(`index.status`). GC records `retention_changed` after a committed tombstone of a saved
source, a raw-output deletion or a new raw retention generation, and a managed-file
deletion (availability of saved data). Neither carries a value, and both ignore the
Thread filter; readers reread `index.status` (with `inventory: false` when they need only the pause, #743: that read counts no jobs or chunks of the indexed history and leaves the inventory fields absent) or the affected saved reads. Change
entries also cover owner work state: every owner notification that concerns one
Thread (a pending receipt, a finished compaction queue, a running foreground shell)
goes through `Control::changed`. A runtime receipt announces its reservation and its
settlement through the Thread their saved target belongs to (a shell's or Turn's
Thread, the deleted Threads, a schedule's Thread, a wait's caller); the three marks are
recorded only by the writer that makes the change, never by a receipt.
Owner stop reaches clients as the typed disconnect.

`include_output` (CLI `--output`) adds `output`: up to 64 `{thread_id, execution_id,
output_at, seq}` entries in seq order, each the latest committed output batch of one shell
execution after the cursor, filtered by `thread_ids`. `output_at` is that batch's saved
receive time, the value `shell.get` reports as `last_output_at` (RFC 3339). It is written after each output commit
(`driver/shell_output.rs`) and never carries output bytes; read them with `shell.read`
or `wait` `shell_output`. Entries share the clock: at most 4096 executions are kept,
evicting the oldest raises the same floor (`resync_required`), and a page that stops at
64 entries sets `more` with `cursor` at its last entry. Absent unless asked; baseline and
resync return an empty list.

The cursor moves past changes to Threads excluded by `thread_ids`; a client that adds a Thread to the
filter reads it once. A pending call at owner shutdown or caller disconnect ends with an error
(`read_only`, not applied); after an owner restart the next call returns `resync_required`.

## Reading and changing the configuration file: `config.get`, `config.set` (#266)

Both are `CommandRoute::Runtime`. `config.get` is a read with no receipt. `config.set` is a mutation:
`reserve_runtime` saves the intent first, the same ID and arguments return the saved outcome without
touching the file, the same ID with other arguments is `operation_conflict`. It is not cancellable: a
started write finishes and is reported. There is no authority check (#256). Neither is in the TUI catalogue
(`OperationId::for_command` returns `None`, like `events.wait`), since a form would not be generated.

```jsonc
// config.get: args {}
{
  "config_path": "/home/me/.config/shellboy/config.toml",
  "loaded": {                       // what this owner parsed at startup
    "present": true,
    "content_hash": "<sha256 of the bytes it parsed>",
    "values": {"default_model": "model-a",
               "connections": {"proxy": {"base_url": "https://proxy.example/v1",
                                         "api_key_env": "PROXY_KEY",
                                         "headers": {"X-Org": "[redacted]"},
                                         "extra_body": {"metadata": "[redacted]"} /* every field */ }},
               "shell": {"env": {"MY_VAR": "[redacted]"} /* ... */} /* every section, defaults filled */},
    "redacted_fields": ["connections.proxy.extra_body.metadata", "connections.proxy.headers.X-Org", "shell.env.MY_VAR"],
    "credential_env_set": {"PROXY_KEY": true}   // in the owner's environment; never the value
  },
  "file": {                         // the file now
    "present": true,
    "content_hash": "<sha256 of the bytes; of no bytes when absent>",   // pass as expected_hash
    "valid": true,
    "error": null,                  // the validation message when valid is false; values are then null
    "values": { /* same shape */ },
    "redacted_fields": [ /* ... */ ]
  },
  "differs": true,                  // file bytes differ from what was loaded, comments included
  "differing_fields": ["shell.env.MY_VAR"],  // effective pending values; null when the file is invalid
  "restart": {"all_fields_require_restart": false}
}

// config.set: args. field is a TOML dotted key; a missing or null value removes the key.
{"expected_hash": "<file.content_hash>",
 "changes": [{"field": "default_model", "value": "model-b"},
             {"field": "connections.\"my.proxy\".request_timeout_ms", "value": 90000},
             {"field": "shell.env.MY_VAR", "value": "x"},
             {"field": "ui.bell"}]}

// config.set: result
{"config_path": "...", "written": true,
 "previous_hash": "...", "content_hash": "...",    // the new hash, usable for the next change
 "restart_required": true, "applied_to_running_owner": true, // mixed edit: live default + restart-only shell
 "changed_by": null,                               // Origin identity of a model shell; null for a terminal
 "changes": [
   {"field": "default_model", "previous": "model-a", "value": "model-b",
    "sensitive": false, "restart_required": false, "applied_to_running_owner": true},
   {"field": "shell.env.MY_VAR", "sensitive": true, "restart_required": true,
    "applied_to_running_owner": false}
 ]}
```

`changes` lists effective values that differ, not the request: removing a key shows the default that now
applies, adding a connection lists its fields, and a sensitive entry has no `previous` or `value`.

Errors: `invalid_argument` for a malformed or refused change (`details.change_index`; `details.reason =
"credential_value_refused"` for a credential in a name field, `"redacted_placeholder_refused"` for a value
containing `[redacted`), `config_invalid` when the whole result fails
`Config::parse`, a [precondition conflict](#preconditions-for-observed-state) for a stale hash,
`io_failed` or `input_limit` otherwise. An interrupted Windows replace that couldn't be finished is
`io_failed` with `details.reason = "replace_interrupted"` and `details.recovery_file`; when it could be finished,
the result gains a `warning`. Errors returned for a failed Windows `ReplaceFileW` also include
`details.win32_error` (numeric) and, when recognized, `details.win32_error_name`. Non-precondition errors carry `details.written = false` when nothing was written,
and none quotes a value from the file or the request. Bounds: 64 changes, 512-byte field, 128 KiB value
(request validation), 1 MiB file before and after the change, 512 KiB result (checked before the replace, so a saved outcome never hides
a finished write).

The design is in [config.md](config.md#reading-and-changing-through-the-owner-266).
## Preconditions for observed state

When acting on a value you read, pass the operation's optional `expected_<fact>`
field (`--expected-<fact>` where exposed by the CLI). A changed fact returns
`operation_conflict` with `details.reason = "expected_<fact>_changed"`,
`details.request_may_have_been_applied = false`, and `details.current` when
readable (`null` if the readable fact is absent). Reread and review the new
state. Use a new operation ID only for a newly intended action; do not replay
the action automatically.

| Operation | Precondition | Read it from |
| --- | --- | --- |
| `config.set` | `expected_hash` (`--expected-hash`) | `config.get` → `file.content_hash` |
| Named `connection.test`, `credentials.clear` | `expected_hash` | `config.get` → `file.content_hash` |
| `run.stop` by Thread, `run.retry` | `expected_turn` | The selected Run's current Turn ID and generation |
| `draft.save`, `draft.submit` | `expected_thread_revision` | Selected history or `message.get` source `selection_revision` |
| `draft.save`, edited `draft.submit` | `expected_source_message` | The original user message ID returned by `message.get` on the selected path |
| `shell.read` | `expected_owner` | The shell's Run and Thread IDs |



## Live text on `events.wait` (#243 E3)

`include_text` (default false) adds non-reasoning `live_text` answer deltas to the result: one entry per attempt in the filter
that holds text, sorted by Thread ID, `{thread_id, attempt_id, gap, deltas:[{offset, reasoning, text}]}`.
Absent unless asked. `status` gains `text`, returned when text is new and no change is; `baseline` and
`resync_required` carry everything retained. `offset` counts Unicode scalar values already streamed by
that attempt, including reasoning and refusal in the model stream; `live_text` omits reasoning deltas. The offset
restarts with each attempt, and a retry has a new `attempt_id`. `gap:true` means text after the caller's position was lost. A Thread missing from
`live_text` holds no text, which does not tell whether its reply was saved; while 16 others hold text it enters later with `gap:true`. Start with a baseline.
A looping client can get "work capacity is busy" at once when all [wait permits](#ipc-admission) are in use; nothing was applied, so poll again with the same cursor. The text is never saved, not a position in saved output and not part of any
receipt; retained text is limited to 64 KiB per attempt, counting 40 bytes per delta, and 16 attempts, and all of it
fits one frame. Those limits are not a memory bound; the measured heap is in the validation record. Client rule
and state record: [events-and-external-protocol](events-and-external-protocol.md) 2.5.

## Owner-assigned conversation rows (#622)

On reply admission, Core reserves an answer `reply_id` and `position` (selected
`revision` and zero-based `ordinal`). `events.wait` with text enabled can
publish this declaration before the first delta. Deltas carry the same ID;
`attempt_id` still identifies the exact attempt and its text offsets. The ID
becomes the saved `assistant_response` node ID, with no persisted draft body.
A keyed `attempt_end` announces either `adopted` after History commit or
`not_adopted`; stop Writing on adoption even if the saved body is not hydrated.
A retry has a fresh ID. Forks copy only saved nodes, not live permits.

A live-text item reports `receive_age_ms` only after the owner observes a
provider receipt, including response headers or keepalives. A declaration alone
is not receipt evidence. Sampling this age does not advance the cursor or
complete a wait.

An event position names its selected cut, not a permanent ordinal. A revision
change can supersede the position even if the ordinal stays the same (for
example, when an attachment selection changes). On a
page older than a placement rewrite, `position_superseded: true` retains
the reply ID and omits the stale position. Use the
current owner-qualified `history.window` placement for a selected cut.
Success-only attachment notices reserve their preceding ordinals and appear only
with successful adoption. An unconsumed send belongs in the Outbox, not the
transcript. See [the wire change](protocol-versions/109.md).

Owners advertise `history.window.placement` for this extension. An owner
without that capability continues to serve ordinary `history.window` reads.
`history.window` with `include_placement: true` adds `placement` to the same
selected cut as `items: true`. It carries the owner `instance_id`, a read
sequence, and the optional live reply ID and
position at this window's revision. The live fact does not carry text and may
refer to a position outside the returned slice. Ordinary rows retain their
provenance. To settle an Outbox independently of paging, include up to
8 `outstanding_operation_ids` with placement opt-in. `outstanding_inputs`
returns the exact operation ID and selected `{node_id, ordinal}` or a null
position (not consumed on this selected path). It includes no bodies outside
the slice. A longer list receives `input_limit`. The ordinary limits for History paging, typed bodies and
`include_observation` still apply. Without opt-in the field is omitted;
`conversation.observe` keeps its existing contract and 50-row limit. Its
optional `display` request returns the display extent for each row in order
(the anchored row uses `display.anchor_offset` when present; other rows use
end-relative positioning). These are the same typed extents used by
`history.read(display)`. The observation includes the selected tail identity
and `window.change_cursor` from the observation cut even when the viewport is
off-tail. Only an accepted cut starts the scoped wait. A matching display
append and terminal disposition can update that cut without another read;
a lost offer or failed continuity check requires another bounded observation.

With the placement opt-in, `terminal_reply_id` requests the disposition of one
exact reply key. `placement.terminal` reports `saved` with the current selected
position (or null if no longer selected), or `not_kept` from the same committed
terminal publication as `events.wait`. If neither durable selected membership
nor a retained terminal fact is available, the field is omitted; absence is
not retirement.

## Live reasoning activity on `events.wait` (#275)

With `include_reasoning_activity` (`shellboy events wait --reasoning-activity`), `reasoning_activity` reports the active model request attempts for the selected Threads, including attempts that have not emitted text yet. Each entry is `{thread_id, attempt_id, elapsed_ms, received_bytes?}`. Presence means the request attempt has started; elapsed time is monotonic time since the local streaming attempt began, not a claim about provider-side scheduling. `received_bytes` is omitted until a reasoning delta is observed, then reports cumulative UTF-8 bytes received in reasoning deltas (not tokens); providers that supply no reasoning text or token count remain unknown. Reasoning content is never included in this field. An attempt retry gets a new ID; a finished attempt disappears. Activity uses the existing 16-attempt in-memory bound and is removed on stream completion/cancellation; it adds no persistence, queue, or worker. Timeout responses include the latest elapsed observation, so clients can use their own monotonic clock between polls. The additive field is covered by the `events.reasoning_activity` protocol capability; clients must check `Welcome.capabilities` before relying on it.

## Calls external agents run now, on `events.wait` (#820)

With `include_calls` (`shellboy events wait --calls`), `open_calls` lists the calls external agents run now for the selected Threads: `{thread_id, attempt_id, calls: [{id, name, display?, received_at}], omitted?}`. `id` is Core's own and only tells two calls apart. `received_at` is Core's clock when it received the call, before open text is closed. `display` comes from the function that labels saved calls. Native calls are not listed; they are saved when they start.

This adds no new reader: a client of the owner's socket can already read every Thread's history and its running shells. But with `include_calls` a call's label, which can hold part of its command, can be seen before the call is saved, and also when that save then fails.

A present list is complete for the asked Threads at `change_cursor`. It is absent on a page with `more: true`: the client keeps the list it has. Waits return it on every other status, so a client that connects or must resync has the full list at once.

| Event | The list |
| --- | --- |
| A call is accepted | It enters before the append is answered. Open text closes first. |
| Its result is accepted, also while open text delays the save | It leaves. |
| The attempt ends in any way, or its lane is abandoned | The attempt's calls leave; a late end never touches a newer attempt's calls. |
| The Thread is deleted | Its entry leaves in the same publication as the deletion. |
| The owner restarts | A new instance, empty. |

A change of the list wakes only waits that asked for it and whose filter covers the Thread, and answers them with `status: "text"` unless a Thread change takes precedence. The last call leaving returns an empty list. The list is the present state, and it can arrive without a difference for the asked Threads: a wait whose cursor is older than the end of another Thread's lane returns at once. Replace the list you show either way. The change marks neither the Thread nor its history as changed: a saved call appears through the usual Thread change, and the two are not tied together.

State record. Owner: the change clock, in memory under its lock, one entry per Thread, filled by the lane that runs the Turn through a token of its attempt. No worker, queue, table or timer. The lane's 1 MiB open-step limit bounds the calls of one Thread. An entry goes with its lane; the clock keeps one sequence for all removed entries, that of the latest change among them. The two encoded fields together take at most 64 KiB. In a reply that carries the list, its bytes come out of the space of the history image: an image that no longer fits is left out like one that is too large, and the change is still reported. The list is never cut for an image, and replies without the list admit the images they always did. Threads and calls are listed oldest first within it. `omitted` counts the calls of a listed Thread that did not fit, and `open_calls_incomplete` says that a whole Thread did not fit, so its absence does not mean that nothing runs. A name is cut to 256 bytes.

## Stored keys and connection test: `credentials.set`, `credentials.clear`, `connection.test` (#269)

All three are `CommandRoute::Runtime`, outside the TUI catalogue (`OperationId::for_command` returns `None`), and
require a running owner; there is no standalone path. `credentials.set` and `credentials.clear` are mutations like
`config.set`: `reserve_runtime` saves the intent, the same ID and arguments return the saved outcome without touching the
file, other arguments are `operation_conflict`, and a started write is not cancelled. `connection.test` is a read: no
receipt, cancelled when the caller disconnects. None of these operations returns the secret value.
The stored-key mutations return `CredentialsSetResult` and `CredentialsClearResult`, respectively. Design:
[config](config.md#stored-api-keys-and-connection-test-269).

```jsonc
// credentials.set: args. value is write-only; 1..4096 bytes, printable ASCII only
// (no spaces, line breaks or invisible characters). connection must be in the configuration file (or loaded by this owner).
{"connection": "proxy", "value": "<key>"}
// result
{"connection": "proxy", "stored": true,
 "replaced": false,                  // an entry existed before
 "key_source": "stored",             // "env" when the variable also has a value: the variable wins
 "credentials_path": "/home/me/.config/shellboy/credentials.toml",
 "permissions_tightened": false,     // Unix: the file was group/world accessible and is now 0600; always false elsewhere
 "changed_by": null,                 // Origin identity of a model shell; null for a terminal
 "warning": "..."}                   // only for an interrupted Windows replace that was finished

// credentials.clear: args
{"connection": "proxy"}
// result. Idempotent: no entry, or no file, is cleared:false and writes nothing. The connection need not exist.
{"connection": "proxy", "cleared": true, "key_source": "none",   // "env" if the variable has a value
 "credentials_path": "...", "changed_by": null}

// connection.test: args. Exactly one of connection (saved) and base_url (candidate).
{"connection": "proxy"}
{"base_url": "https://api.example/v1",
 "api": "responses",                 // optional: responses (default), chat_completions, anthropic_messages
 "api_key": "<key>",                 // optional, write-only; or
 "api_key_env": "EXAMPLE_API_KEY",   // optional, a variable name in the owner's environment (not both)
 "api_key_header": "x-api-key",      // optional
 "ssl_verify": false}                // optional, default true
// result
{"request": "GET model catalog only",
 "connection": "proxy",              // null for a candidate
 "candidate": false,
 "api": "responses",
 "sent": true,                       // a request was attempted; false when none was (credential_missing, invalid_configuration, a URL that fails validation).
                                     // Not delivery: a refused connection is sent:true with http_status:null
 "ok": true,                         // a catalog came back; not a statement that the key is valid
 "http_status": 200,                 // null only when no HTTP response arrived; a 200 that is not a catalog keeps it (failure: response)
 "failure": null,                    // auth | url | rate_limited | server | http_status | timeout | unreachable |
                                     // credential_missing | invalid_configuration | response
 "models": ["model-a", "model-b"],   // sorted; the whole catalogue (the client bounds it at 2 MiB, 10,000 ids)
 "model_count": 2,
 "credential": {"source": "stored",  // env | stored | inline | none
                "api_key_env": "EXAMPLE_API_KEY",   // null if unset; a credential-looking name is refused, so it is never echoed
                "env_set": true,                    // presence in the owner's environment; null without api_key_env
                "credentials_file_error": null}}    // why credentials.toml could not be read, without content

// config.get additions
{"loaded": {"credential_source": {"proxy": "stored"} /* env | stored | none, per connection */, ...},
 "file":   {"credential_source": {"proxy": "stored"} /* null when the file is invalid */, ...},
 "credentials_file": {"path": "...", "present": true, "valid": true, "error": null, "warning": null}}
```

`config.get.credentials_file.warning` (v22, #388) is a nullable advisory string.
On Unix it describes unexpected ownership or permissions broader than `0600`
on the opened file. It does not expose keys, change permissions, or refuse use.
It is `null` when there is no warning. The independent `error` field describes
read/parse failure, not the advisory.

`connection.test.post_model` (v21, #386) is optional for either a saved
connection or candidate. It must be a nonblank model ID of at most 256 UTF-8
bytes with no control characters. Omit it for the catalog GET only. Once the
catalog client is constructed, specifying it adds a `conversation` subresult
with one potentially paid synthetic POST on a separate fresh client, with no
retry driver. A catalog request failure does not alone suppress the probe;
an invalid catalog URL or failed catalog client setup returns before it. All
top-level fields including `request` and `ok` still describe only the GET.

`conversation` has `sent`, `ok`, nullable `http_status` and nullable `failure`.
`http_observation` may be null on an attempted path, and is absent on the early
probe rejection paths. The usual failure classes apply, with an additional
`probe_body_too_large` before sending when the configured extra body after
removing the output limit exceeds 4096 serialized bytes. The request uses the
normal conversation encoding, fixed text `Reply OK.`, and a 32-token output cap.

A classified transport failure adds `transport_cause` and a `hint` to the
failing GET or POST subresult. `transport_cause.kind` is `dns`,
`connection_refused`, `connection_reset`, `unreachable`, `tls_unknown_issuer`,
`tls_name_mismatch`, `tls_expired`, `tls`, `proxy_connect`, or `unknown`. Only a
`proxy_connect` cause can carry `status`, omitted when unavailable (currently
only 407 is preserved by the connector). Saved model attempt errors and Run
recovery details may carry the same bounded cause, not the dependency error
chain. A VPN/network hint is advice, not a detected VPN failure.

`http_observation` reports `phase` (`before_body_source`,
`upload_source_incomplete`, `awaiting_headers_delivery_unknown`, `body_receive`),
`request_body_bytes`, `body_source_bytes_consumed`, nullable `header_elapsed_ms`,
`pool_generation`, and `connection_reuse` (`fresh_pool`, `unknown`). Source
consumption is not proof of peer delivery; `fresh_pool` is the first request
issued from that pool, not a socket observation. For which HTTP failure data
is sanitized and which conversation data remains intact, see
[Failure evidence privacy](model-http.md#failure-evidence-privacy) (#388).

Replay limit of `credentials.set`: its saved request fingerprint uses a digest of the key salted with a value that
lives only as long as the owner process. Within one owner run the same ID and key replay the saved result and another key
is `operation_conflict`. After an owner restart the same ID can no longer be matched (the stored digest cannot be
recomputed), so a retry gets `operation_conflict` even with the same key; the error's hint says to check
`config.get` `credential_source` and repeat with a new operation ID. This is a deliberate cost of never storing a hash
an offline guess could confirm.

Errors: `invalid_argument` for a bad value or connection, an unknown connection (`details.field = "connection"`), a
connection that defines its own `Authorization` header, both or neither of `connection` and `base_url`, both `api_key`
and `api_key_env`, or a credential-looking `api_key_env`/`api_key_header` (`details.reason =
"credential_value_refused"`); `input_limit` for a key over 4096 bytes or a result over the bound; `config_invalid` when
`credentials.toml` is invalid (unchanged, `details.credentials_path`); `io_failed` otherwise. `details.written = false`
when nothing was written. A refused value is never echoed. Rejected unknown argument names as for every command. No
protocol version change: the commands are additive, as `config.get` was.

### Live connection application (#269 stage C)

For an owner-routed `config.set`, each `changes` entry now contains `applied_to_running_owner`. Ordinary
`connections.*`, `default_connection` and `default_model` changes report it as true and `restart_required` as false.
Changes to the running embedding connection and other settings report false/true. The top-level flags are ORs of
entry flags (a mixed edit can set both; no effective changes sets neither). Removing the running default or embedding
connection is rejected with `config_invalid` and `details.written: false` before any write. An already-started request
retains its original connection; next-request lookup of a removed Thread connection uses existing recovery.

`config.get.restart.all_fields_require_restart` changes to false. `loaded.values` and `differing_fields` account for
live connection/default adoption. `loaded.content_hash` and `differs` remain startup-byte facts, not a restart gate.
Consumers must use the per-change flags/differing fields rather than infer restart from `differs`.

Stage C review clarification: `applied_to_running_owner` means adopted by the owner registry. New Runs use that
registry, while an already-active Run pins its start-time generation across tool continuations, admission refresh,
automatic summaries and retries. It does not mean an active Run switches provider mid-conversation. Credential
lookup remains next-request. The response shape and restart flag classification are unchanged by this clarification.

## #267: removal decision and deferred reclamation

`index.remove` without `dry_run` commits a durable removal decision and returns `removed: true`,
`reclaim_pending: true`, and `state: "removing"`. This does not assert that bytes have already been freed.
`vector_payload_bytes_freed` and `unfinished_jobs_deleted` are zero at this boundary; their previewed quantities are
returned as `vector_payload_bytes_pending` and `unfinished_jobs_pending`. Dry-run retains its projected counts and
never changes state. Removal remains irreversible and does not delete conversation history.

The owner rechecks active/running/conversion/rebuild protection in the short transaction that marks removal. Once
committed, the space cannot be selected, retried or reused by normal index operations. It is no longer a protected
candidate: later metadata changes cannot make reclamation unsafe or revive it. Repeated removal while pending is
idempotent. Once fully reclaimed, the ordinary unknown-space response applies.

Existing maintenance and `storage.collect` reclaim at most the declared row budget per unit: chunk/vector/preview,
then job/input, group pointers and orphan vector rows. Each successful unit commits independently; a failed unit
rolls back only itself. Empty vec-table DROP and fixed per-space metadata removal finish reclamation. Remaining rows
and the durable state are the restart cursor; no new worker, queue or epoch table is required. Database file size
still requires explicit `storage vacuum` to shrink; logical usage decreases as chunks are reclaimed.

#267 review clarification: exact counts are requested only by `dry_run`. Actual removal returns
`counts_exact: false`, `segments: null`, `vector_payload_bytes_pending: null` and
`unfinished_jobs_pending: null`. Actual freed/deleted counts remain zero. A null quantity is unknown, not zero.
Dry-run returns `counts_exact: true` and exact numeric projections, and can take time proportional to index size.
The actual decision never calls these COUNT queries, even before its short write transaction.

## Global instructions and capture inspection

`layer` commands manage global instructions and apply to fresh Turns. A
legacy `extra_instructions` list is copied at startup; a matching user-owned
global file registration keeps its identity and takes its first legacy position. `config.set` refuses the old key.
`config.get` and owner-wide `status` report `extra_instructions_move` while
the key remains. Do not treat a move notice as evidence that a file is readable. Fresh Turns
insert launch instructions after the moved prefix and before other global
layers. [Capture and list stages](https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/src/control/layers.rs#L101-L132)

An unreadable or invalid common file is skipped. Every Run item in Status
reports the saved `instruction_warning_count`, including zero. `thread.get`
reports `instruction_warnings: [{path,reason,hint}]` for the latest Run when
nonempty. Warnings contain no captured content. `reason` is one of
`not_found`, `permission_denied`, `io_failed`, `not_regular_file`, `input_limit`,
or `invalid_utf8`. The legacy move keeps its eight-file bound; launch
instructions are separate owner-memory declarations with per-file validation.
[Launch input validation](https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/src/app/launch.rs#L10-L36)

`thread.get` optionally returns `instruction_sources: {extra: [{path,hash,bytes}],snapshot:"latest_prepared_turn"}`
after preparing common instructions. It omits bodies and is historical, not live file/config state. `thread request`
also returns `instruction_sources` with extra metadata, `agents_path` and `local_present`, alongside the usual
per-request item hashes/character counts. Request body output intentionally includes saved text. Saved source order
matches the captured instruction order.

#270 review correction: raw user AGENTS JSON is always literal text. Bundle representation uses a writer-owned
persisted digest-kind namespace; no JSON field in a user file activates source decoding. `instruction_sources` omits
raw snapshots even when they contain an `extra` JSON field. Repair/remove broken common-file registrations through
the model-independent config CLI. The next new Turn observes the repair.

## Current automatic compaction (#341)

`thread.get` returns required `summarizing: bool`. It is true only when the
current live Run and its preparing or running Turn have the same bounded,
validated automatic-compaction witness used by the TUI activity snapshot.
Otherwise it is false. `last_compaction` is retained history, not current
activity. A client rereads `thread.get` after existing Thread change hints and
uses only `summarizing` for the current indicator. This is not a progress estimate
and adds no list field, event or polling path.

## Last reported selection (#763)

`thread.get` (both forms) returns `last_reported_selection` beside `agent_context`,
from the same read: the `reported_selection` (`model`, `model_name`, `effort`) of the
Thread's newest ended conversation attempt (completed, failed, incomplete or
cancelled). It is absent when that attempt reported none; an older report is never
shown behind it. A running attempt has not reported yet and does not count, and
summary attempts do not count. A saved report that does not decode fails the read.
Every commit that ends a conversation attempt is an ordinary Thread change, so a
client rereads `thread.get` after the existing Thread change hints. It adds no
event field, execution-image field or saved state.

## Bounded history window and body reads (#381)

`history.window` selects metadata before materializing a payload. Both modes admit at most 1 MiB of stored UTF-8 source JSON per node; the excerpt-only mode never reads it when `excerpt_chars` is zero. `payload_chars` can be null when the source was not loaded. A large source omitted from a non-item excerpt gets a source-budget placeholder rather than looking like an empty body. The item projection retains its existing typed source and response budget states.

`history.window` returns at most eight validated direct execution links per node. `execution_count_exact: true` means all candidates were examined and the count is exact; `false` means `execution_count` is a lower bound (capped at nine), even when it is zero or fewer than eight links are shown. `executions_truncated` is true whenever completeness was not proved. Only an indexed candidate sample is sorted and hydrated. A request link's `request_node_id` may be omitted when the scan cannot prove its uniqueness. The count semantics for `history.list` are unchanged.

`history.read` reads `incomplete_response` and `model_stream_observation` as a byte range of the saved JSON via SQLite incremental I/O. The byte cursor remains bound to node, revision, encoding, and projection, and pages end at UTF-8 character boundaries. Ordinary decoded text (including the end-message projection) and summary parts still rebuild text before slicing: their decoded offsets do not correspond to byte offsets in the canonical JSON, and parts are mutable cache records. There is no new stored projection.


## #274 spill-to-tool provenance

`history.list` and `history.window` retain all existing fields and add `spill_tools` only for spill nodes:

```json
{"spill_tools":{"status":"known","items":[{"call_id":"call-id","execution_id":"execution-id","original_node_id":"source-node-id"}],"truncated":false}}
```

This is immutable saved provenance, not the current execution state. Each spill records at most eight tool-output
sources in replay order; more sources set `truncated:true`. Identifiers are limited to 256 UTF-8 bytes each. `call_id`
is required per item; `execution_id` and `original_node_id` are omitted when absent, never inferred from a global
call-ID match. Non-shell tool results may have only a call ID. Existing `executions`, `execution_count` and their
truncation flag keep their original direct-node meaning and are not silently broadened to replacement sources.

Legacy spills without this captured metadata return `{"status":"unknown","items":[],"truncated":false}`;
unknown is not proof of no tool execution. No history backfill, source-payload traversal or reverse lookup is run.
Use `history relations --relation sources`/`history read` for explicit forensic exploration. Source IDs can outlive
source payload retention; tombstones do not invalidate captured IDs. `excerpt_chars:0` still includes provenance.

Creation reuses the already assembled spill projection and writes a separate bounded `node.spill_tools_json` column
in the same transaction. Migration 36 adds the nullable column and `node_spill_tools(id,spill_tools_json)` covering
index without extracting or backfilling old payload JSON. Legacy columns remain NULL/unknown. Reading forces that
covering index: it accesses neither the node table record nor the payload/JSON functions. At most 16384 metadata
bytes are parsed, independent of spill payload size. No new table, worker or queue is added. A plain indexed node
lookup was insufficient: parsing payload JSON before applying substring limits still scaled with its size.
### #273 branch-relative usage and provenance

`UsageGetArgs.since_node_id` (`--since-node NODE`) is an alternative to `since`; the saved node timestamp is the inclusive period lower bound. JSON compatibility is additive: clients that omit the field retain previous behavior. Before aggregation, the DB worker resolves exactly one non-collected node timestamp through the selected Thread's `(thread_id,node_id)` path uniqueness and rejects a node from another Thread/path. The timestamp becomes the existing inclusive `since` boundary; `until` remains exclusive. The same resolved time is used by grouped and ungrouped usage. When grouping has no explicit Thread, node resolution anchors the grouped scope to that Thread rather than all Threads. No candidate scan, aggregate statement, query count, or page bound is added; only a two-index point lookup is added.

`thread.branch_kind` records `fork` or `rewind` when a branch is created. Pre-migration rows and non-branch roots retain NULL and serialize as `unknown`; no kind is inferred from path shape. Migration 37 adds only this nullable checked field.

## Committed model step start in Thread activity (#653)

`ThreadDetails.activity.current_attempt` is the latest conversation attempt of
that activity Turn's current generation, in committed insertion order rather
than timestamp order. A summary attempt is never selected;
if no conversation attempt has been committed in that generation the field is
omitted. The attempt also keeps its saved state and failure details for readback.

For an in-flight model step on the active Turn of a live Run, the attempt's
`started_at` is the committed model-step start. Use the Run, Turn, attempt ID,
and state from the same activity snapshot. Do not carry the timestamp into a
new Run, Turn, or attempt, or use a terminal attempt to time active work. If the
fact is unavailable, show the confirmed phase without elapsed time.

## Saved assistant response references on status attempts (#279)

Durable `status` attempt WorkItems expose `response_nodes`, an output-item-ordered list of saved `assistant_response` references from the existing `output_item` rows for that exact `attempt_id`. Each entry preserves `ordinal`, nullable provider `item_id`, provider `kind`, nullable `phase`, and the saved `node_id`; repeated items that point at the same node remain repeated entries so item identity/order is not lost. A client may pass `node_id` to `history.window`; it must not use `end_message_node_id` for intermediate attempts. That field remains exclusively the Turn's final answer pointer. For each attempt, the list contains only eligible assistant-response items found within the inspected candidate prefix. It can be empty because no row was saved yet/at all, because saved rows have no assistant-response node, or because all inspected candidates were ineligible. An empty list with `response_nodes_truncated=false` means the full candidate range was inspected and contained no eligible response; an empty list with `response_nodes_truncated=true` means later candidates were not inspected and eligible refs may exist. Failed/retried attempts retain their own refs; retries use different attempt IDs. Live-only observations use an empty list and `response_nodes_truncated=false` because they have no durable output-item ownership.

The query first reads at most 257 rows from the existing `(attempt_id, ordinal)` primary-key range. It examines at most 256 candidate rows, publishes at most 64 eligible output-item refs, and sets `response_nodes_truncated=true` if either limit leaves a row unexamined. Thus truncated means the result is incomplete, not that omitted eligible responses are known to exist. There is no continuation cursor for this nested list; clients must not claim complete coverage, and an empty+truncated list must not be treated as proof no response was saved. No new index/table/migration is added.

This is additive to protocol 5. Before this change `status` result was an opaque JSON value; existing readers were already required to tolerate its fields and additive output. The new fields are not added to `events.wait`, do not change request args, and do not change the meaning of `end_message_node_id`; no version bump is required under the current additive-result rule. Revisit if a supported status client proves strict against unknown response fields.

Visibility lifetime: intermediate `assistant_response` rows are appended to the selected `thread_path` in the same transaction as their `output_item` links, so every published `node_id` is immediately a valid `history.window` anchor. A rewind/fork may later remove a node from that selected path; as with other positional history anchors, `history.window` then returns its normal stale-anchor error. No lookup is performed by body text or timestamp. Response adoption calls `Control::changed(thread_id)` after the commit; it records a durable thread change on the `events.wait` clock before notifying waiters, so the persisted-ref change is observable without polling or guessing.


## Closed Shell Stdin (#282)

Shell stdin is closed by default. `initial_stdin` is delivered before automatic
EOF; set `stdin_open: true` at shell creation for later interactive input.
A new `shell.write` to an already closed stdin and a second or later `shell.eof`
return `invalid_state`, including for a known terminal execution. The error
explains the default and how to start a new interactive shell. An unknown ID
remains `target_unavailable`. Replaying an operation ID preserves its original
receipt, not a second side effect. This intentionally changes the earlier
successful closed-write/EOF behavior without adding a wire alias or version.
Partial writes, timeouts and in-flight failures retain their typed write result;
`shell.stop` remains idempotent. Its `ShellStopResult` is an untagged union: `{ "accepted": true }` when a stop is accepted, or the same `ShellDetails` as `shell.get` when the execution has already finished.

`attachment.remove` returns `AttachmentRemoveResult`, containing `attachment_id` and `removed: true` on success. None of these result declarations changes the existing wire shape or protocol version.

## Foreground intervention (#402)

`shell.background {execution_id}` requests release of the exact running foreground
execution awaited by a live Turn. It returns `{execution_id, requested: true}`
when the live foreground slot accepts the request. The shell remains running;
the driver may record `shell_backgrounded` and cancel remaining calls. The same
owner accepts this exact action across Threads, without a caller-Thread gate.
The acknowledgment is not a saved tool outcome; shell completion or another
release can win the race. Unknown executions return `target_unavailable`
(`details.reason=execution_not_found`); known but ineligible executions return
`invalid_state` (`not_running_foreground` or `not_foreground`).

`turn.interrupt {turn_id}` requests the same exact-Turn fence as Esc without
stopping the Run. Its acknowledgment contains `thread_id`, `run_id`, `turn_id`,
`requested`, `already_requested`, `state=interrupt_requested`, and
`interrupt_requested_at`. Unknown Turns return `target_unavailable`
(`turn_not_found`); finished Turns or stopping Runs return `invalid_state`
(`already_finished` or `run_stopping`). A Turn on a deleted Thread returns
`thread_not_found`. Inspect `turn.get` and saved history
for the resulting state. Both operations use the existing runtime receipts.

## Model Admission Sender Identity (#285)

Replay and request inspection derive one developer preamble immediately before
the received body from its canonical admission receipt (#297; see
[`control/replay/admission.rs`](../../src/control/replay/admission.rs)). The saved
model sender identity appears as `Sender Thread` inside that preamble, separately
from any self-asserted label. The preamble is not stored and is not an event.

Only a nonempty canonical `thread_id` from a saved model sender is eligible;
human, external CLI, unknown and incomplete senders do not get this line. The
Thread ID is a routing fact, not a role or authority guarantee. IDs are opaque,
not UUID-validated or derived from labels or titles. IDs are JSON-string escaped
so control characters cannot add lines. Structured sender DTOs remain the client
interface; clients must not parse the preamble. Current title lookup belongs to
the UI and does not rewrite saved sender facts or labels.

### New-Run request ceiling (#399)

`message.send.max_model_requests` accepts a positive 32-bit integer, with no
implicit limit. The send must create a new Run; an existing live or stopping
Run causes `invalid_state` with detail `model_request_ceiling_requires_new_run`
and `run_id`. No message is queued in that case. For a limited Run, `run.get`
reports `model_requests: {ceiling, used}`. Refusing a further request stops the
Run with `stop_reason: {kind: "model_request_ceiling_reached", requests_used: N}`.
A committed reservation survives interruption and does not prove delivery to
the provider. See [Control](control.md#per-run-model-request-ceiling-399).

## Managed attachment display paths (#574)

Managed `attachment.add`, `attachment.list` and native `draft.image` Commit
results can include `display_path`: ordinary drive-letter spelling for the
owner's Windows verbatim drive path. It is only a label. Continue to use
`path` unchanged for filesystem access and path-only reattachment; a draft names
a managed attachment by its `id` instead (#718).
If `display_path` is absent (including in older saved receipts), display `path`.
External paths, the canonical owner directory, stored joins, and receipts
already on disk are unchanged.

<a id="native-draft-image-upload-311"></a>

## Native draft attachment transfer (#311, #573)

`draft.image` is a native-only command shared by clients; it is not a CLI or
model operation. Every action carries the `instance_id` from Welcome and the
client's `draft_id`. `begin` declares `encoded_bytes` and returns an opaque
`upload_id`. Omit `kind` or use `image` for image uploads and omit `filename`.
For `kind: file`, supply the original `filename` (one UTF-8 leaf of 1–217 bytes;
no path separators, control characters, `:*?"<>|`, or trailing dot or space).
Invalid kind/name combinations are refused at `begin`. `append` carries that ID, the zero-based byte `offset`, and
standard `base64`. Only contiguous, nonempty chunks up to 1 MiB decoded are
accepted. `commit` names the upload ID and returns an attachment `id` and
owner-local `path`. A draft names the committed attachment by that `id` alone
(see [Managed draft attachments by ID](#managed-draft-attachments-by-id-718)). A file result includes `kind: file`; absent `kind` means
`image`, including for an image commit recovered from a receipt. Clients send original bytes,
without needing access to an owner staging directory.

One unfinished transfer per owner is held in memory, bounded by the lesser of
128 MiB and the configured single-attachment limit. After 60 seconds without
an accepted chunk, the owner discards its buffer. Commit requires the declared
length before writing original bytes via the managed attachment service. For
`image`, Core recognizes PNG, JPEG, GIF or WebP by signature; PNG retains
static decode validation and its 128 MiB decoded RGBA limit. File commit does
not sniff; ordinary file preparation and provider delivery still apply.
An uploaded attachment stays pinned for
up to 60 seconds while unbound. Native IPC uses one connection per command, so
closing the commit connection cannot distinguish paste from abandonment. Once
a committed draft row names an attachment, that row owns its pin. An accepted save
releases removed attachments and an accepted submission releases the submitted
revision's pins; refusal does neither. Explicit `release` applies only to an
unbound pin owned by the named draft. Shutdown drops remaining transfers and
pins. No transfer rows or staging files are created.

The four transfer actions are writes, but only commit has a durable operation receipt.
The native `limits` action reads only the loaded `request_bytes` aggregate budget;
it does not read the config file, touch any transfer, or create a receipt.
After uncertain commit delivery, inspect that receipt rather than replaying the
upload. After an uncertain begin or append, a new begin for the same draft
replaces its own unfinished transfer. A different draft cannot replace it.
Release can be repeated for an already released attachment; there is no receipt
for it. An old instance ID cannot modify a transfer on its replacement.

### External CLI attachment send (#586)

`message send --attach-file` and `message send --stdin-json` with attachments
transfer bytes through `draft.image` and then
submits text and managed attachment markers together through `draft.submit`.
An explicit `external_send` on a native submission uses ordinary external CLI
sender-label and send options, not owner provenance. It cannot be combined with
editing or creating a Thread. A rejected or unconfirmed transfer never falls
back to a path reference or a text-only send. The client does not retry after an
unconfirmed submission; the existing operation receipt provides reconciliation.

### Managed draft attachments by ID (#718)

A draft attachment (`draft.save`, `draft.get`, `draft.submit`, and the
`message.get` edit source) has `id`, `kind`, `state`, `position` and an optional
`path`. With `path`, it is a file the client names (CLI, local terminal
`/attach`); Core opens that path as before. Without `path`, `id` names Core's own
managed file: the `draft.image` commit `id`, or the saved managed attachment ID
that an edit source returns. Managed attachments are returned without `path`,
and a client never names Core's managed file by path.

A draft protects its managed file from retention by any form its entry holds:
the upload ID, a client path, or a saved managed attachment ID. Editing an
older request whose attachment selection is no longer active keeps that file
while the draft names it.

On submit, after the operation's replay check, Core resolves each managed ID in
one read: a ready upload not yet bound to a request, a bound upload or saved
managed attachment selected by the target Thread (the submitted or edited
Thread; a new Thread has none). Everything else is refused before any file is
read or any row is written: an ID that is not a managed attachment of this
owner is `invalid_argument`, one that belongs to another Thread is
`invalid_argument`, and a managed file that retention removed is
`target_unavailable`. The request fingerprint records `{"managed": id}` for
such an entry, so a replay with the same IDs replays the saved outcome.

### Draft save and selected view

`draft.save` checks the live Thread and editing draft revision, then commits
the draft and view in one transaction. A history append does not invalidate
a save. A follow-tail view needs no selected node; a named reading anchor
must still occur on the selected path. A displaced anchor returns
`cursor_expired` without changing either row. The client keeps input and uses
the bounded history rebase to display a fresh anchor; it does not replay the
refused write. A save of a revision already consumed by an accepted send
returns `operation_conflict` with reason `draft_revision_submitted`; neither
row changes. The client drops that obsolete autosave without treating it as
a shutdown failure. Newer, unconsumed snapshots still use the normal save
fence. `draft.submit` keeps its separate selected-revision fence.

See [instruction layers](protocol-versions/79.md) for runtime resources and precedence,
and [layer enabled state](protocol-versions/96.md) for snapshot membership.

### Owner regular-file pages (`file.read`)

`file.read` is a receipt-free observation on the existing authenticated owner
command path, including same-owner local IPC. It has no offline/rescue route.
The wire path is an absolute UTF-8 path on the owner. The CLI additionally
accepts a relative path resolved against a live exact Thread's saved cwd, using
`thread.get` and the same selected owner for the subsequent page. This is the
owner's ordinary filesystem authority, not confinement to the Thread's cwd.

Each request launches one short-lived private reader with bounded framed pipes.
Only that child resolves and opens the target; opening and closing a live
SQLite database descriptor in the owner could release the owner's POSIX locks.
The reader does not start an owner, invoke a shell, launch descendants, write,
or persist any transfer state. The request owns the child and cancellation
(disconnect or owner stop) kills and reaps it before releasing request admission. Directory and other non-regular
file targets are refused. No listing, preview, or archive is created.

The result contains `kind`, `identity` (volume/file keys, size, modification
time), `bytes_base64`, and `next_offset` (`null` at EOF). A continuation sends
back the identity as `expected`, with `offset` from the previous page. The
reader checks the opened handle's identity before and after reading and checks
that the path still names that identity. A mismatch returns
`operation_conflict` with reason `file_changed`; discard the partial transfer
and start again. This detects identity changes, not arbitrary changes beneath an
unchanged identity; it is not an immutable snapshot. Page capacity comes from the existing `MAX_FRAME_BYTES` minus the encoded
response envelope, including the returned offset and identity, with room for
base64 expansion. There is no separate total file cap.

### Provider policy stops

A Responses `incomplete_details.reason=content_filter`, Chat Completions
`finish_reason=content_filter`, or Anthropic Messages `stop_reason=refusal`
stops the Turn without an automatic resend or attachment replacement. The saved
Turn/Run recovery reason uses `context.recovery_reason.details.failure_kind =
"provider_policy"`. This is a model failure kind, not an envelope error code or
an output-limit/transport classification.

### Selected Thread execution (#650)

Capability `events.thread_execution` enables an exact opt-in for current Run,
Turn and saved recovery state. Set `thread.get.include_execution` to receive
`{ execution, change_cursor }` from the same owner writer
cut. The image gives `thread_id`, current `run_id` (including a stopping Run),
open `turn_id`, `recovering`, and the saved public `recovery_reason` when
present. Ordinary `thread.get` instead returns `detail_revision` from the same
read snapshot as the returned saved settings. The derived held receipt count
is not execution state. Null IDs in a
successful image mean absence; a missing, deleted or oversized image cannot
establish an idle baseline.

Continue on the same `events.wait` cursor with `execution_thread_id` set to
the selected Thread. An omitted or empty `thread_ids` filter still delivers
ordinary events for all Threads; execution demand does not narrow changes,
live text, or output. A nonempty `thread_ids` filter must include the selected
Thread. `execution_change` is either `current`
with a complete replacement `execution` or a scoped `gap` naming the exact
Thread. A missing extension is not an idle image. Repair a gap, ordinary
resync or owner change with one fresh exact opt-in `thread.get`. The owner
retains bounded marks, not replayable bodies; image bytes are offered to the
already armed reader from the committed writer cut. Limits: one selected
Thread, 8 KiB encoded execution image, 16 KiB reserved in the existing event
frame. Startup reconciles prior work before the new owner serves a baseline.
