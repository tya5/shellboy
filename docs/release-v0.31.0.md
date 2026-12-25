# Shellboy Core v0.31.0

Changes since the v0.30.1 tag. This is a feature release: agent Threads stop less often, and the contracts a client or an agent handler relies on change (see "Contracts that change").

## 日本語

### 気づく変更

- v0.24.0 から v0.30.1 までのインストーラー（`install.sh`、`install.ps1`）は「Archive binary version does not match the requested version.」で止まり、何もインストールしません。v0.31.0 のインストーラーは動作し、`SHELLBOY_VERSION` でそれらのバージョンを指定した場合も動作します。
- 外部エージェントのスレッドが、エージェント自身のプランや利用上限で止まったとき、エージェントが解除時刻を報告するたびに、その時刻の後に、Core が 1 回だけ自動で続きを実行します。以前は復旧待ちのまま、`run retry` を待っていました。既存の設定 `recovery.auto_retry_usage_limit`（既定は有効）が、モデル接続のプロバイダー応答に加えてエージェントの上限にも効きます。手動のままにするには、`[recovery]` で `false` にして Core を再起動します。解除時刻が過ぎるときに Core が止まっていても、待ちは保存されたまま残り、次に Core が起動したときに（設定が有効なら）1 回だけ再開します。モデル接続と同じです。解除時刻が報告されていない、または失敗の保存時にすでに過ぎている場合は、自動では再開しません。メッセージがそのことを説明し、過ぎている場合はすぐに再試行できると伝えます。解除時刻に Core が再試行するときは、同じエージェントセッションを続ける場合も、`run retry` と同じように、ターンのメッセージをもう一度送ります。
- 利用上限の解除を待つランがあるときに Core を再起動しても、そのランに「停止した」という誤った記録は渡らず、メッセージは受け付け済みのままです。
- TUI のヘッダー（タイトル、コンテキスト量、activity、送信済みの表示）が、リリースビルドで最初の読み取りのまま更新されなくなる不具合を直しました。今は変化に追従します。TUI が履歴の選択を取りこぼして古い表示のままになることがあった点も直し、受け入れられるまで読み直します。
- 外部エージェントのスレッドで、`thread get` にエージェント自身が報告したコンテキスト量 `agent_context`（`used`、`size`）が出ます。エージェント接続では、エージェント自身がコンテキストを管理するため、Core の要約設定は効きません。`thread set` は `auto_compact_at`、`auto_compact_target_percent`、`summary_max_chars` を（解除も）`invalid_argument` で拒否し（以前は受け付けても効きませんでした）、`thread get` と `thread set` の結果から `effective_auto_compact_at`、`effective_auto_compact_target_percent`、`effective_summary_max_chars` が消えます。保存済みの値は残り、直接のモデル接続へ戻すと再び使われます。
- エージェントが自分のモデルに付けた名前が見えます。`model list` の `names`（エージェントが名前を付けたモデルがあるときだけ、そのモデルについて）と、`status` のモデルの横の名前です。エージェントがモデルや effort の選択を拒否したとき、失敗理由 `selection_refused` は、エージェントが選択肢を示したときだけ、その選択肢 `accepted` を持ちます。`turn get` と `run get` は全件を返し、Turn のメッセージは収まる分だけを挙げて残りの数を示します。
- Anthropic Messages の「prompt is too long」（400、コードなし）を、コンテキスト上限として扱います。以前は入力の自動縮小が動かず、復旧待ちになりました。今は、コード付きの拒否と同じく、入力を縮小して再試行できます。縮小を使い切ったときに、activity が「入力が大きすぎる」の段階を失う問題も直しました。復旧のヒントは「No further automatic input reduction is available.」で始まります。この修正の前に保存された復旧待ちは、種類のない表示になります。
- エージェント接続のスレッドをモデル接続へ移すと、エージェントが過去のターンで行ったツール呼び出しは、モデルへ、呼び出し 1 つにつき固定の `external_tool` の呼び出しと結果の対で再送されます（名前と引数は保存どおり）。以前はエージェント自身のツール名のままでした。このバージョンで保存されたステップの spill した結果には、読み戻しのコマンド `output_read` が付きます。該当するスレッドでは、再送されるバイト列が変わります。
- エージェントの 1 つのターンの、2 つのステップの間で、要約の範囲や Fork を選ぶと、「ツールのグループを分ける」として拒否されました。今は、2 つのステップが同じターンに属するというだけでは拒否されません。呼び出しとその結果の間を切る選択は、これまでどおり拒否されます。
- `thread list --roots` は、親がない、または親が削除済みか選択（`--archived`）の外にあるスレッドだけを、ほかの一覧と同じようにページ分け（`next_cursor`）して返します。`--parent`、`--count-only` とは併用できません。
- `status` の `ipc_admission.handler`（`limit` と `refused`）で、ハンドラーの接続上限による拒否の数が分かります。
- ハンドラーのプロセスがターンの途中で終了したとき、復旧理由 `details.agent_stop` に、最後の stderr（末尾 4096 バイトまで、切れていれば `stderr_truncated`）が `stderr_tail` として付きます。信頼できない出力として扱ってください。
- エージェントのツール呼び出しは、ほかの呼び出しの終了を待たずに保存されます。ターンが途中で終わっても、受け取った結果は残り、結果のない呼び出しは中断として記録されます。
- Core の停止によって、ランを継続させていたバックグラウンド処理が終わった場合、そのランは完了ではなく、Core の停止で止まったと記録されます。
- 索引された履歴が長くても、TUI がヘッダーの読み取りで遅くならなくなりました。その読み取りが履歴全体を数えなくなったためです。`index status` コマンドは、従来どおり全件の数を報告します。保存済みの要約が増えても、インデックスの状態を読むたびにメタデータの表全体を調べることはなくなりました。
- 配布アーカイブの第三者通知は、ライセンス種別の要約表と種別ごとの章になり、パッケージ一覧 `THIRD-PARTY-PACKAGES.csv` が加わります。
- ガイドを更新しました。エージェント接続とモデル接続の切り替え、`thread set --agent-session-reset`、エージェント接続での要約設定の扱い、拒否された選択の `accepted` の読み方です。

### 変わる契約

- **ネイティブ IPC は 132 から 136 になります。** 版は完全一致で、版が違う要求は `protocol_mismatch` で拒否されます。古いクライアントは新しいオーナーに、新しいクライアントは古いオーナーにつながりません。オーナー、CLI、エージェントのハンドラー、ネイティブクライアントは一緒に更新してください。
  - 133: `thread.list` に `roots`。
  - 134: `agent.turn.finish` の `failure_reason` に `{"usage_limit":{"resets_at":N}}`（`resets_at` は省略可。エージェントがデータとして報告した値で、メッセージの文からは取りません）。`status.ipc_admission` に `handler`。
  - 135（非互換）: 接続のモデル一覧 `capabilities.models` の各項目は、`{"value":ID,"name":NAME}`（`name` は省略可）です。`selection_refused` は `{"selection_refused":{"field":"model"|"effort","accepted":[…]}}` です（`accepted` は省略可）。文字列だけの項目と、文字列だけの `selection_refused` は拒否されます。`reported_selection` に省略可の `model_name` が加わります。選択肢の文字列は 1〜256 バイト、空白だけは不可、制御文字なしで、一覧は異なる値の 128 件までです。
  - 136: `index.status` に `inventory`（既定は true。false なら全数の数え上げをせず、`done`、`spaces[].segments`、`spaces[].vector_payload_bytes`、`retained_vector_payload_bytes`、`shrink` は 0 ではなく「無し」）。`agent.turn.finish` に `context`（`{used, size}`、省略可。付けなければ、そのセッションで最後に報告された値が残ります）。`thread.get` に `agent_context`（エージェントが報告するまでは出ません）。
- **CLI 契約は 1 から 2 になります。** `run get` と `turn get` は、拒否された選択について `context.recovery_reason.details.agent_failure_reason` を、このバージョンで保存された拒否についてはオブジェクトで返し（更新前に保存されたターンは、契約 2 でも文字列のままなので、受け取る側は両方を受け付けてください）、`connection test` は `capabilities.models` をオブジェクトの一覧で返します。`shellboy protocol cli-contract` は 2 を出力し、`--require-cli-contract 1` を付けた呼び出しは拒否されます。`thread list --roots` は追加の引数で、契約には影響しません。
- **設定の追加も変更もありません。** `recovery.auto_retry_usage_limit` は既存の項目で、既定の有効のまま、エージェントのスレッドにも効くようになります。
- **移行はありません。** オーナー DB スキーマは **105** のままです。更新前に保存された、文字列だけの `selection_refused` を持つターンは、そのまま読めます。更新前に保存された失敗については、スレッドのアクティビティが、最後の試行のエラーの種類とメッセージを示さなくなることがあります。保存された理由は `turn get` で引き続き読めます。`thread.backend_session` に、エージェントのコンテキスト量が省略可の項目として加わり、古いバイナリは読み飛ばします。
- **エージェントのハンドラーの作者へ:** モデル一覧と `selection_refused` を新しい形で送り、上限の解除時刻を `usage_limit` として報告し、任意で `context` を `agent.turn.finish` に付けてください。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。ネイティブ IPC は **132 から 136**、CLI 契約は **1 から 2** に変わります。オーナー DB スキーマは **105** のままで、移行はありません。オーナーと CLI は一緒に更新し、エージェントのハンドラーとネイティブクライアントは IPC **136** 対応のビルドにそろえてください。ダウングレードには更新前のバックアップを使用してください。

## English

### What you will notice

- The installers of v0.24.0 to v0.30.1 (`install.sh`, `install.ps1`) stop with "Archive binary version does not match the requested version." and install nothing. The installers of v0.31.0 work, also for those versions through `SHELLBOY_VERSION`.
- When an external agent Thread stops because the agent's own plan or usage limit ended the prompt, Core now continues it by itself, once for each reset the agent reports, after that reset. Before, the Thread stayed in recovery until a person ran `run retry`. The existing setting `recovery.auto_retry_usage_limit` (on by default) now covers the agent's limit as well as a model connection's provider answer; to keep recovery manual, set it to `false` under `[recovery]` and restart Core. If the reset passes while Core is stopped, the wait stays saved and the Turn resumes once when Core next starts (with the setting on), as for a model connection. When the agent reported no reset, or the reset had already passed when the failure was saved, nothing is resumed automatically; the message says so, and says a retry can work at once when the reset has passed. When Core retries at the reset, it sends the Turn's message again even if it continues the same agent session, just as with `run retry`.
- When Core restarts while a Run waits for a usage-limit reset, the Run is no longer told that it stopped, and its message stays accepted.
- The TUI header (title, context use, activity and the sent state) no longer stays on its first read in a release build; it follows changes. A TUI that could keep an old view after dropping a History selection now asks again until the selection is accepted.
- `thread get` shows the agent's own context use, `agent_context` (`used`, `size`), for an external agent Thread. On an agent connection the agent manages its own context, so Core's summary settings do not apply: `thread set` refuses `auto_compact_at`, `auto_compact_target_percent` and `summary_max_chars` (a clear included) with `invalid_argument`, where it used to accept them without effect, and `effective_auto_compact_at`, `effective_auto_compact_target_percent` and `effective_summary_max_chars` are absent from `thread get` and from the `thread set` result. The saved values stay and apply again after a change back to a direct model.
- The agent's own names for its models are visible: `model list` has `names` (only when the agent named a model, and then only for the models it named), and `status` shows the name beside the model. When an agent refuses a model or effort selection, the failure reason `selection_refused` carries the options the agent offered, `accepted` (only when the agent offered options). `turn get` and `run get` return all of them; the Turn's message lists as many as fit and says how many more.
- Anthropic Messages' "prompt is too long" refusal (400, no code) is treated as a context limit. Before, no automatic input reduction ran and the Turn went to recovery; now the input can be reduced and the request retried, as for a coded refusal. The "input too large" stage of the activity no longer disappears once reduction is used up, and the recovery hint then starts with "No further automatic input reduction is available." A recovery wait saved before this fix shows no kind.
- When a Thread moves from an agent connection to a model connection, the tool calls the agent made in earlier Turns are replayed to the model as one fixed `external_tool` call and result pair for each call (name and arguments as saved), where they used to keep the agent's own tool names. A spilled result of a step saved by this version carries `output_read`, the command that reads it back. The bytes replayed for such a Thread change.
- A summary range or a Fork chosen between two steps of one agent Turn was refused as splitting a tool group. Such a choice is no longer refused only because the two steps belong to the same Turn; a cut through a call and its own result still is.
- `thread list --roots` lists only the Threads whose parent is absent, deleted, or outside the `--archived` selection, paged like any list (`next_cursor`). It cannot be combined with `--parent` or `--count-only`.
- `status` shows `ipc_admission.handler` (`limit` and `refused`), so a refusal under a handler's own bound can be told from client load.
- When a handler process exits in the middle of a Turn, the recovery reason `details.agent_stop` carries the end of its stderr as `stderr_tail` (up to the last 4096 bytes, with `stderr_truncated` when older output was dropped). Treat it as untrusted output.
- Core saves an agent's finished tool calls without waiting for other calls to finish. If the Turn ends early, the results it received are kept and calls without a result are recorded as interrupted.
- When Core shuts down and ends the background work that kept a Run open, the Run is recorded as stopped by the shutdown, not as completed.
- The TUI no longer slows down from its header read when the indexed history is long, because that read no longer counts the whole history. The `index status` command still reports the full counts. Reading the index status no longer scans the whole metadata table as saved summaries grow.
- The third-party notice in the release archives opens with a license summary and has one section per license kind, and the archives gain the package list `THIRD-PARTY-PACKAGES.csv`.
- The guides are updated: switching a Thread between an agent and a model connection, `thread set --agent-session-reset`, how summary settings behave on an agent connection, and where to read the `accepted` options of a refused selection.

### Contracts that change

- **Native IPC moves from 132 to 136.** The version must match exactly: a request with a different version is refused with `protocol_mismatch`, so an older client cannot reach the new owner and a newer client cannot reach an older owner. Update the owner, the CLI, agent handlers and native clients together.
  - 133: `thread.list` takes `roots`.
  - 134: `agent.turn.finish` accepts the `failure_reason` `{"usage_limit":{"resets_at":N}}` (`resets_at` optional; the reset the agent reported as data, never read from message text). `status.ipc_admission` gains `handler`.
  - 135 (incompatible): each entry of a connection's `capabilities.models` is `{"value":ID,"name":NAME}` (`name` optional), and `selection_refused` is `{"selection_refused":{"field":"model"|"effort","accepted":[…]}}` (`accepted` optional). Plain-string entries and a plain-string `selection_refused` are refused. `reported_selection` gains an optional `model_name`. Option strings are 1 to 256 bytes, not blank, with no control characters, and a list holds at most 128 distinct values.
  - 136: `index.status` takes `inventory` (default true; with false no full count runs, and `done`, `spaces[].segments`, `spaces[].vector_payload_bytes`, `retained_vector_payload_bytes` and `shrink` are absent, never 0). `agent.turn.finish` takes an optional `context` (`{used, size}`); leaving it out keeps the values last reported for that session. `thread.get` returns `agent_context`, which is absent until the agent reports.
- **The CLI contract moves from 1 to 2.** `run get` and `turn get` return `context.recovery_reason.details.agent_failure_reason` as an object, not a string, for a refused selection saved by this version (a Turn saved before the upgrade keeps its string, also under contract 2, so a consumer accepts both), and `connection test` returns `capabilities.models` as a list of objects. `shellboy protocol cli-contract` prints 2, and a call with `--require-cli-contract 1` is refused. `thread list --roots` is an added argument and does not change the contract.
- **No configuration key is added or changed.** The existing `recovery.auto_retry_usage_limit` keeps its default (on) and now also applies to agent Threads.
- **No migration.** The owner DB schema stays at **105**. A Turn saved before the upgrade with a plain-string `selection_refused` is still read. For a failure saved before the upgrade, Thread activity may no longer show the error's kind and message for the last attempt; the saved reason stays readable with `turn get`. `thread.backend_session` gains an optional field for the agent's context use; an older binary reads the record and ignores it.
- **For an agent handler's author:** send the model list and `selection_refused` in the new form, report a usage limit's reset as `usage_limit`, and optionally add `context` to `agent.turn.finish`.

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it exited, and back up the entire data directory and any separately located configuration. Native IPC moves from **132 to 136** and the CLI contract from **1 to 2**. The owner DB schema stays at **105** and there is no migration. Update the owner and CLI together, and use agent handlers and native clients built for IPC **136**. To downgrade, restore the pre-upgrade backup.
