# 添付・clipboard・managed画像の境界

マルチモーダル添付、ハッシュ/RAM cache、送信選択、clipboard回収、非同期境界、およびsnapshot/CAS/pin規則を実装する。対象は `src/attachments.rs`、`src/attachments/clipboard.rs`、`tests/attachments.rs`。初期添付仕様は非同梱。

`AttachmentService` は共用DbWorker、固定Config、data-dir、instance ID、有限attachment workerと制御file workerを持つ。UIから直接呼ばず、Control/driverのasync側から使う。通常ファイルの実体をディスクへコピーしない。保存するのは絶対パス、入力種別、選択、元node、送信時hash/属性/状態。

`plan_add` はThread cwdに対して相対パスを解決し、現在の保護対象と追加分の送信可能rawサイズをworkerで確認する。同一パスを複数追加した場合も別要素として合計する。単一上限超過や読取り不能は後の準備で通知して会話継続するため、その実体を合計要求へ含めない。追加保護分だけで要求上限を超える場合は不採用。Control registers with the transaction-local revision after the [registration check](#registration-check-600-776).`list_tx` と `remove_tx` も同じ共通操作へ接続する。removeは選択をexcludedへ変えるだけで外部ファイルを削除しない。`AttachmentService::add` は最終source payloadに宣言済みのIDを登録する補助APIで、本文へ後付けしない。単体transactionを行い、CLI重複受付保証はControlのreceipt層が担う。最終本文のINSERTと登録の順序は[添付provenanceのM12境界](attachment-provenance.md)に従う。

`prepare(thread, cancel, force_reload)` は選択とrevisionをDBでsnapshot化する。Managed files are pinned once per distinct path immediately before file work, in a separate writer transaction that checks the selection revision and the managed row’s ready state. The inspection snapshot does not pin files. Leaseの最後のcloneがDropすると生存登録を外してmaintenanceを起こし、maintenanceが生存leaseを持たないpinを削除する。clipboard保存の呼出し側が去った場合も、writer完了でleaseが終わった後に同じpassが `creating` のままの行を `failed` にする（#450、[GC](gc.md#runtime-pin-release-and-crash-temporaries-450)）。読取りは有限workerの枠を得てから開始し、timeoutは枠待ちを含む。開始済みOS I/Oがtimeout/取消し後も残る場合、実closureがpermitとpinを持ち続ける。timeoutで見かけ上worker数を増やしたり、late結果を送信へ採用したりしない。

The file worker opens each distinct eligible path once and reads within its single-file limit. One observation supplies the current hash, MIME type, and actual byte count. Preparation charges eligible slots from that observed count, then drops the oldest eligible unprotected slots and releases raw buffers that are no longer needed. Omitted slots keep only observation metadata. Base64 and JSON representation costs are separate from the raw-byte budget.

The existing RAM cache reuses an encoding only after the current read verifies its hash; metadata equality is not evidence of identical bytes. `force_reload` bypasses encoding reuse. After the worker returns, preparation encodes admitted bytes that have no reusable encoding, without reopening the file. Missing, unreadable, oversized, or unsupported content cannot use an old encoding. MIME detection preserves the requested image/file kind and does not introduce format conversion or a provider fallback.

同じ要求内の同パスは1回の実体readとArc<Encoded>を共有できるが、API入力要素とraw合計は重複したまま。全Thread共通のbyte LRUはBase64/hash/MIMEの保持bytesを管理する。上限0や単体が予算超過でも有効添付を拒否せず、今回だけ使って解放する。弱参照の観測表により、cacheから外れても送信側がpinしているEncodedの生存量を計上する。JSONの今回必要な組立bufferと保持cacheは別で、RAM全体がcache予算に等しいとは表示しない。

`placements` は元位置の所属情報と送信可能な実体を保持する。状態文は別の有界な末尾通知とし、応答採用時に履歴へ保存する。`notices` は準備結果の診断表示用であり、その一覧をモデルへ直接再送しない。[添付の所属・再送位置](attachment-provenance.md)を参照。

合計が要求上限を超えると、過去の非保護添付をselected_order順に除外候補へする。新規保護分が現在の内容で上限を超えれば全要求を保留する。自動除外はまだDBへ確定せず、`adopt_prepared_tx` をAPI attempt受付transaction内で呼ぶ。ここでThread selection CAS、attempt/Turn generation、live Runを検査し、除外とattachment_send manifestを原子的に記録する。除外があればThread/model_attemptのselection revisionを更新し、新revisionを返す。driverは後続採用CASにこのrevisionを使う。容量が減ってもexcludedを自動復活させない。

正常completedのモデル応答をgeneration照合して採用する同じDB transactionで `mark_success_tx` を呼ぶ。completed/current generationを再検査し、送信監査と保護解除を原子的に確定する。途中切断・取消し・プロバイダー失敗で呼んでも更新しない。`PreparedAttachments` はHTTP attempt終了まで保持する。Drop時にleaseの登録を外してmaintenanceを起こし、生存leaseを持たないpinはmaintenanceが削除する（旧instanceのpinも同じ）。

clipboard画像は明示要求だけで取得する。`ClipboardAdapter` は有限8件queueと専用1 workerでOS APIを扱い、clipboardオブジェクトを保持してX11 ownershipの早期解放を避ける。timeout後も開始済みOS APIが残り得るが増員しない。取得RGBAは寸法/乗算overflow/128 MiB decoded上限を検査する。OS側で画像をdecodeする前のメモリ使用量まではarboard APIから制限できないことを未保証として区別する。

`save_clipboard_pixels` はcreating行＋pinを先に保存し、workerで透過RGBAをPNGへencode、private temp fileへ書きsync、同一data-dir内でrename後にreadyを保存する。失敗/取消しはfailedへ残す。`ManagedFile` 自身がdraft用pinを持つため、frontendは返却値を添付transaction完了か下書き破棄まで保持する。UIへpathだけ渡して返却値を即dropしない。通常ファイルの既存実体をこの機構でコピーしない。PNG用の直接依存はpng 0.18.1を採用し、不要な他codecを製品機能として追加しない。

`collect_managed` はactive selection（別Thread/forkを含む）とruntime pinを同じDB順序で検査してからdeletingを確定する。deleting以降は新しい選択/pinで復活できない。unlinkはworkerへ分け、成功後にdeleted、失敗ならdeletingを保持し再試行する。対象はmanaged_fileだけで、さらにpathがdata-dir/managed/clipboard/<id>.<extension> または <id>--<filename> と一致することを確認する。通常外部ファイルはunlinkしない。managed pathを再添付した参照も同じmanaged lifecycleとして保護する。retentionは承認済みの7日/256 MiBをConfigから使い、protected分が超過しても保護を破らない。論理残量と物理空きの回復を混同しない。

`restart_cleanup` はowner lock取得後・新規受付前だけ呼ぶ。crash時のtemp fileを掃除してdeleting/failedの掃除を再開する（旧instance pinと中断creatingはmaintenanceのPins passが整理する）。temp名は同じmanaged IDだけを削除する。プロセス異常終了を副作用再開へ置換しない。

テキストcopyはOS API成功ならOsCopied、OSC52なら1個のterminal request bytesを返す。UI外で原文を取得し、罫線や描画折返しを混ぜない。OSC52は上限を超えたとき分割上書きせずエラー。autoはSSH環境変数を薄いヒントに使うだけで、設定でOS/OSC52を指定できる。OSC52到達を確認済みコピーと表示しない。clipboardの定期読取りやテキストpasteの横取りは行わない。

ローカル試験は変更/削除/同属性force reload、重複要素、成功hashのみ採用、保護上限/古い順除外/復活禁止、CAS rollback、cache0/LRU/pin観測、実worker timeout継続、PNG alpha、active/fork/read/send pinとGC、deletingからの再選択拒否、restart cleanupと外部非削除、OSC52上限を確認する。実OS clipboardと実proxyのファイル形式受入はこのfixtureで検証済みとはしない。

参照: [arboard 3.7.0 Clipboard API](https://docs.rs/arboard/3.7.0/arboard/struct.Clipboard.html)、[png 0.18.1 Encoder](https://docs.rs/png/0.18.1/png/struct.Encoder.html)。

## 圧縮採用とCLI添付の原文位置

「コンパクションで置換された範囲の添付実体は送信対象から外れる」という採用契約を具体化する。summary/spillの採用transactionで、置換する元nodeに属するactive添付を、そのThreadだけ `excluded / context_replacement` へ遷移する。添付ref・元node・外部ファイルを消さず、保護flagも外す。新しい選択経路を採用する `select_path` がThread selection revisionを一度増やすので、添付除外でCASを自己失敗させない。経路採用に失敗すれば除外と置換nodeも一緒にrollbackする。別forkの選択はその時点の状態を保つ。

CLI追加はshell／外部CLIとも専用の補助nodeを作る。保存済みAssistant call nodeへ参照を直接所属させず、operation IDと追加元を保持し、全tool結果が揃った安全境界で採用する。人間の受付messageとは別のdelivery台帳で受付／保留／反映／取消を追跡する。foreground shellを中断しないquiet wakeを使う。未採用nodeもGC保護し、forkは採用済みの元経路だけを引き継ぐ。

この節は2026-10-25の所属契約是正により旧call node所属案を置き換えた。API配置、更新通知、migration 4の既存参照回復、不明な所属の扱い、採用契約は [添付の所属・再送位置](attachment-provenance.md) を正とする。

## 指定消費と実体送信の別の事実（M9）

新しい添付指定の保護は、その指定のready/unavailable/excludedメタデータを実際にadmitした最初の正常完了要求で解除する。不在・読取り不能・単体上限によるunavailableでも、指定の状態文を消費した正常要求後は過去扱いへ進める。失敗/取消/世代不一致では解除しない。解除対象は同attemptのattachment_sendへ保存された指定に限定する。採用済みの省略スロットは、ファイルが復活しても送信容量に含めない。

この消費は実体を送った事実とは別である。attachment_sendをsentへ進めるのはreadyだった実体だけで、unavailable/excludedは状態を維持し架空のhash/送信成功を保存しない。永続化については下記の固定スロット契約も参照。

## 置換除外の通知と原経路再選択（M10）

context_replacementで元sourceが現在のpath外にある添付は、実体を読まず、path・ID・source・除外理由のtrusted metadataだけを次の通常要求の安全境界へdeveloper通知として置く。既存PreparedPlacementに一時的なpath外通知flagを持たせ、manifestへ実際のAPI座標を記録する。元source本文や架空のsource message、実体hash/sent事実は生成しない。path外へ配置できるのはこのexcluded通知だけで、通常添付のprovenance不一致は従来どおり拒否する。

同Threadの採用済みattemptに既存attachment_send/excludedが保存されていれば通知を消費済みとし、失敗/取消attemptでは再通知する。activeからcontext除外へ遷移する既存規則に従い、先行する別理由のexcludedをactiveへ復活させる操作は追加しない。新たな通知台帳/永続state/workerは不要とする。別forkのselection・送信履歴は混ぜない。

応答採用時に、送った通知を同じ位置の履歴として保存する。

元pathを明示的に再選択した場合は、context除外済みでも元sourceのattachment_ref位置へ実体なしmetadataを展開し、bindを失敗させない。実体を自動復活させず、必要なら従来どおりpathを新IDで再添付する。元source/ref/外部ファイルと共有forkは保持する。compactionがThread selectionを原子的に置換する境界は変更しない。

path外通知は既存一覧既定値と同じ最大50件の候補を一回に準備し、追加developer item全体のserialized UTF-8 JSONを既存本文取得上限64KiB以内にする。これは追加通知の上限であり要求全体の上限ではない。pathはUTF-8境界で最大4KiBへ省略し、省略flag・元pathのUTF-8 byte数/SHA256（ファイルhashではない）・既存attachment list導線を添える。単一の巨大pathでも通知でき、JSON escapingも予算に含める。未通知分はexcludedのまま既存ledgerにadmitせず、成功後の次の自然要求で続きを通知する。失敗時は同じ分を再通知し、自動要求/新queue/公開設定は追加しない。

旧版移行やGCで元nodeが既知のtombstoneになったpath外context除外指定は、通知のために元位置を捏造せず候補から外す。対象はexcluded/context_replacementかつ現在path外で、元nodeが実在しpayloadなしまたはdeleted_reasonありの場合に限定する。ref/selectionと既存取消deliveryは保持する。active/path内の欠落・重複ref、source IDなし、壊れたlive payloadを黙って除外する規則には広げない。

## Selection snapshotとcacheの所有（R2-6/R2-7）

12列の添付selectionはprivate SelectionRowでnamed decodeし、selection revisionのCAS、source/path/順序の検証、managed pin作成をsnapshot_selection_txへ移す。元SQLの列順/走査順/上限/validation順は維持し、呼出し側の同一transactionでsnapshotをcommitしてからfile workerへ進む。snapshotはrevision・Selected集合・pin IDsをまとめた所有結果であり、DBを持つRepositoryは追加しない。Cacheのbase64予算はservice生成時に固定しCacheが所有する。I/O中にcache mutexを保持する時間は増やさず、pin/force reload/LRU/生存object集計の契約を維持する。

## 準備期限とmanaged画像の保存確定（M13）

file_prepare_timeout_msは、DBから選択内容を取得した後、一回のprepare内のfile worker枠待ち＋実体読取りに共有する期限とする。DB取得時間まで含めた要求全体のdeadlineではない。同じpathの重複を一度だけ読む現在の順序を保ち、途中で期限に達すれば残りはunavailableとして同じ要求を継続する。各ファイルで期限を更新して総待機をファイル数倍へ延ばす案は採らない。開始済みI/Oは実終了まで既存permit/pinを持ち、timeoutで追加workerを起こさない。個別の再試行は次の明示要求で行い、準備に新しいtimer/設定/queueを足さない。

Request preparation observes each distinct path in selection order with one deadline-bound file job. It keeps raw bytes only for a possible send and applies the aggregate budget in memory to the observed sizes of those slots. Changed and permanently omitted slots do not reserve space. Only admitted bytes are encoded, without reopening a path or acquiring another worker permit.

managed画像はtemp本文のsync→rename→Unixの両親directoryのsyncを有限file worker内で行い、その成功後にDBのreadyを保存する。親dir同期失敗も既存failed経路へ返す。Windowsのstd rename経路は維持し、Unixのdirectory fsyncと同じ電源断保証は表明しない。実機の電源断耐久性はこの機能試験で検証済みと扱わない。

## Draft image transfer formats (#571)

The native `DraftImage` transfer shares the ordinary attachment image signature
classifier (PNG, JPEG, GIF, WebP). It rejects unknown formats and retains the
existing bounded static PNG validation; recognizing JPEG, GIF or WebP by
signature does not guarantee decodability or provider support. Commit writes
original bytes using the existing creating, pin, durable write, and ready path.
New filenames use `.png`, `.jpg`, `.gif` or `.webp` from the detected format.
The collector requires the exact managed parent and the exact ID plus one of
those extensions. The temporary filename remains `<id>.png.tmp` for all image
formats so the existing crash cleanup recognizes it without a migration or
additional persisted state. Retention limits and protection are format independent.

## Native draft file transfer (#573)

The same upload and managed-file lifecycle also accept `kind: file` and an
original filename. A file is a single UTF-8 leaf (up to 217 bytes; no path
separators, control characters, Windows-invalid characters, trailing dots or
spaces). The existing flat root stores it as `<id>--<filename>`; only the
known managed ID is stripped when building the ordinary provider file part.
The collector verifies the same name rule and exact ID and parent before
unlinking. This keeps physical accounting, crash temporaries, and retention in
the existing store without a migration or a second name record. File uploads
are not sniffed at commit; normal send preparation still decides what can be
sent. Existing `clipboard_days` and `clipboard_bytes` cover all managed files.

## Managed paths as ordinary attachment paths (#79)

Managed clipboard images retain the ordinary absolute `path` field in add/list
results. The source slot exposes that same path; new observed unavailability is
reported separately at the request tail. Managed and external files share preparation, current-byte reads,
attach-time hashes and source-slot placeholders. Do not change
permissions, introduce exports or add a retention pin merely to display a path.
List joins managed lifecycle state through its existing unique path index on
finite presentation admission. After that reader closes, filesystem availability
is observed through the existing control-file admission, outside the DB writer. This is an observation, not a lease or future-read guarantee.
Existing selection/draft/fork/inflight reclamation rules remain unchanged.
F6 path presentation is delegated to the overlapping #41 display work; #79 does
not modify its rendering files in this first version.

Detached context exclusions retain their existing bounded path notices instead
of duplicating an unbounded path in per-request metadata. This preserves notice
budget/progress and original provenance; ordinary selected attachments carry the
full path, and CLI list retains the full stored absolute path.

### #79 reader/file admission review correction

Attachment list returns owned rows from its read-only projection closure and drops
the SQLite connection before starting path observations. Metadata/open probes then
reuse the existing control-file admission owned by InstructionLoader (the same
finite permit/deadline/actual-closure lifetime as AGENTS/cwd reads). No additional
worker, queue, DB connection or cache is created for the file phase.

## Content-based attachment MIME detection (#158)

Request preparation determines MIME from the bytes actually read, never from a
filename extension. Existing PNG, JPEG, GIF, WebP and PDF signatures take
precedence. Other contents are text/plain when they are valid UTF-8 text and
contain no controls other than tab, line endings, form feed and terminal escape;
otherwise they are unknown binary. Terminal escapes allow colored UTF-8 logs.
Recognized signatures and text are independent of extension. A known extension
must not cause invalid UTF-8 or arbitrary binary to be declared text or an image.
This classification does not prove that a provider accepts a recognized format.

Identity is checked first: different bytes are reported as changed, even when
their format is unsupported. For matching bytes in an unsupported format, no binary is sent,
the source slot carries an omission, a suffix notice says the format was not
sent, and the attempt manifest records `unavailable` with the reason. Adoption
consumes the designation without making up a sent fingerprint. An originally unreadable source remains omitted; restoring matching original bytes resumes a previously readable source. The TUI projects a localized warning for unavailable attachments from the
latest observed attempt. This activity lookup scans only a bounded attempt
prefix; if that prefix is full, it warns that the status is not fully verified.
Explicit reload inspects current bytes, not a historical snapshot. The
existing unavailable contract and localization rules
apply to both unsupported and unreadable attachments. No new setting or fallback is introduced.

Explicit removal from a saved Thread excludes the selected attachment by ID,
including while a Turn waits for recovery, without deleting the file or source
node. Selection revision fencing still prevents a stale in-flight preparation
from being adopted. Explicit retry re-prepares the original Turn: the source reference carries no
binary, and a new exclusion notice goes at the tail. File unavailability is an
alternative non-destructive workaround: preparation checks the existing path
and sends a separate unavailable notice without binary. Restoring the path can only make the original hash eligible for sending; reattach under a new ID to send different bytes. Never automatically move a user's
file.


## Bounded list pages (#327)

`attachment.list` returns `Page<AttachmentDetails>` in stable `(selected_order,id)` order. `limit` defaults to 50 and is capped at 200; its opaque cursor binds Thread scope, issue-time attachment order watermark, and last sort key, not the History revision. Registration advances a stored per-Thread high-water mark, so newly registered attachments stay beyond the original watermark even after rewind removes the highest rows. Continuation skips removed rows and reads current details for surviving rows. The query fetches at most `limit + 1` rows to decide whether a next cursor exists. Filesystem metadata/open observations run only for the returned `items`, on the bounded file worker; later pages are observed only when requested. There is no bare-array response path.

## Immutable attachment source hash (#667)

Attachment registration reads the file through the bounded file workers and
records its absolute path and SHA-256 at the original ordered source slot.
An unreadable file has an explicit null hash and its slot carries a placeholder.
The one-time `0094_attachment_source_hash` migration stamps old slots from
an earliest adopted successful send. A historical slot without a recorded
hash can still send readable current bytes, since comparison is impossible.

It sends bytes only when the observation matches the attach-time SHA-256
(or that hash is historically unknown). Mismatch or unreadability substitutes
a spill-style text part at the source slot, never the new file contents.
Restoring the original bytes makes the original attachment eligible again.
A new attachment ID captures a new hash; successful requests never change it.

The cancellable inspection lane resolves membership once per source and decodes
its ordered slots once, then joins by attachment ID in selection order. It does
not inspect send or attempt history. At the file-work boundary the writer
qualifies the selection revision and pins one ready managed resource at a time.
At registration the worker charges the byte count from the same read that
computes the attachment hash. For replay, file observation produces one
disposition per slot from the shared path observation. The request budget can
exclude only eligible slots, and rendering consumes those final dispositions.
Successful adoption acknowledges any detached compaction exclusion notices in
the corresponding selection rows. Those bounded notices still retry on failed
requests.

Spill keeps its existing saved JSON shape (#470). Its conceptual mapping to the
shared fact is `reason: spilled`, `ref: original_node_id`, no recorded
`fingerprint`, and `retained: true` until history prune reclaims the original.
The `read` action is `shellboy history read --node ORIGINAL_NODE_ID`. This is a
documentation mapping, not a change to serialization or a migration.

## Registration check (#600, #776)

`attachment.add` and a `draft.submit` without a caller revision validate the
inputs of their file plan in the owner write transaction: the Thread must still
be live, its cwd unchanged, and each still-protected attachment's identity and
path must have been measured. Protection falling away only reduces the measured
budget. Managed files must still be ready at registration. A changed cwd or
unmeasured protected input refuses without saving the addition or submission;
Core does not retry it.

A Turn's history append, compaction, budget exclusion, or model change does not
by itself invalidate registration. If an idle Thread was rewound or edited in
between, accepted input goes to the new end under the ordinary delivery rules.
Explicit draft revisions, atomic sender/attachment registration, and receipt
replay keep their existing rules.
