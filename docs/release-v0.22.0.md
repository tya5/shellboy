# Shellboy Core v0.22.0 (draft)

This draft covers changes since v0.21.0 and the branch changes listed under Pending landing. It is not a release announcement.

## Manage instruction layers (#531)

Use `shellboy layer add`, `list`, `get`, `update`, and `remove` to manage dynamic instruction declarations in SQLite, either with `--global` or `--thread THREAD_ID`. A declaration can reference an absolute file or contain inline text. List and get show declarations and source observations; list is paginated. Global and exact-Thread declarations are ordered by numeric order, ID, then owner. Removing a Thread also removes its declarations.

A newly prepared Turn captures instructions in this order: Core preamble, configured `extra_instructions` files, dynamic global layers, project `AGENTS.md`, then exact-Thread layers. Project instructions therefore take precedence over component notes. A prepared Turn keeps its captured instruction head across retries and continuations. `extra_instructions` remains a configuration list managed with `config set`; it is not a layer command target. Layer commands do not edit `AGENTS.md`.

Unreadable, missing, nonregular, oversized, or invalid-UTF-8 instruction files are skipped. Inspect `instruction_warnings` in `status` or `thread get`, use `layer list` for declarations and observations, and use `thread get` or `thread request` for captured metadata and request evidence. Do not put secrets in instructions sent to the provider.

## Landed guides and internal changes

- **Task-oriented command guidance (#536).** The guides explain how to complete common tasks with existing commands. Command behavior is unchanged.
- **Smaller successful Shell results (#532).** Ordinary successful foreground Shell results omit launch and timing metadata from the model-facing projection, not from saved History. The result still includes the execution ID, outcome, completion and cleanup facts, and output. Use `shellboy shell get --execution ID` for launch and timing metadata.
- **Internal boundaries and test coverage (#533, #537).** Shared protocol reads and pure helpers are separated from owner policy. The protocol crate holds portable records such as notifications, execution facts, receipts, and service records; Core still builds one binary and owns schema composition, operation validation, and dispatch. The input-history test observes recall refusal at IPC admission, not by assuming a blocked database worker filled the queue. These changes do not add commands or claim to fix a separate Windows saturation problem.

## Pending landing (draft)

The following items are not on the draft's `main` baseline (`db04d7bc8c`). They describe what the branches implement, not what has shipped. Reconcile landing, version numbers, and verification against the exact release commit at the cut. The broader #543 startup-path work and #533 Step 4b are out of scope.

- **See when settings take effect (#534).** The guides organize settings by who changes them and when the saved value applies: at owner or TUI start, at creation, at the next Run or fresh Turn, or at save. They map where state lives to those application boundaries. The guides themselves do not change command behavior.
- **Exercise terminal behavior through the attached path (#535).** Terminal fixtures use the attached path, and unused embedded launch entry points are removed. Normal Quit behavior is unchanged.
- **Know what a command returns (#539).** The guides explain list scope, continuation, time filters and output framing. For `events wait`, a malformed or ahead cursor returns `cursor_expired`; omit `--change-cursor` for a fresh baseline. A token over 1,024 bytes returns `invalid_argument`. `resync_required` is a successful response with a fresh cursor: reread saved facts and continue with the returned cursor. See the [CLI reference recovery rules](guides/cli-reference.md#change-hints-events-wait-243). `schedule add` and `service add` report `thread_not_found` for a missing parent Thread. `service add` and `service set` report `operation_conflict` for a name already in use on that Thread.
- **Adopt only the hand edits you reviewed (#540).** `shellboy config get` shows redacted saved and effective values, plus pending fields and their application boundaries. Use the reported `file.content_hash` with `shellboy config adopt --expected-hash HASH`. A stale hash is refused. Adoption publishes eligible changes without rewriting TOML; `config set` saves and applies only its own edits. For a pending startup change, follow the receipt hint: reopening the TUI is not the same as restarting the owner.
- **Change a shared connection without changing the running embedding index (#541).** The next conversation Run takes the adopted definition even if embedding uses the same connection name. Embedding keeps its startup definition, index identity, and policy until the owner restarts. `config get` reports the two boundaries separately. Work already in a Run keeps its captured connection generation.
- **Move custom global compaction settings before upgrading (#542).** The former `[compaction]` table is rejected. Move custom `auto_at_tokens` and `summary_max_chars` values to each applicable `[connections.<name>]` table without an existing override, then remove `[compaction]`. With no override, the built-in defaults are 200,000 input tokens and 20,000 summary characters; Thread overrides still take precedence.
- **Check an unclean database before changing it (#543 safety).** On the next start after an unclean stop, Core validates the existing schema and migration ledger, then runs SQLite `quick_check` before changing journal mode, recording migration intent, or applying migrations. Pending foreign-key verification still happens after migration. Offline VACUUM marks the owner dirty before writable open; inherited dirtiness requires a check before checkpoint or rewrite and is not cleared by VACUUM. A dry run leaves the marker unchanged. Startup diagnostics add boot context where available and timings for the existing interrupted-work steps; this update does not change recovery discovery or add a database migration.
- **Handle Windows console events on the normal stop path (#545).** When Windows delivers Ctrl+C, Ctrl+Break, console close, logoff, or shutdown to `shellboy serve`, Core requests graceful stop. A request during startup lets startup finish before closing. Core records a clean stop only after successful close; an OS deadline can still leave an unclean marker.
- **See measured startup work before the endpoint is ready (#548).** The lock holder writes the bounded `startup-progress.json` record with the stage, last measured progress, interruption effect, and comparable prior observations where available, without opening the database to read the record. Branch revision `51afea078d` adds labeled integrity-check estimates only when a prior comparable check exists on the same database. These are estimates, not measured page coverage. Interrupting a check restarts it from the beginning; migrations resume at the first unapplied version. Missing, invalid, or stale observations do not prove a stall.

## Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has exited, and back up the full data directory before starting the new Core. If you need to downgrade after an upgrade, stop the new Core and restore that pre-upgrade backup; do not open the upgraded directory with the older version.

At this draft's `main` baseline, the IPC protocol version is **79** and the owner database schema version is **84**. Migration `0084_thread_instruction_layers.sql` adds the instruction-layer table, indexes, and quota accounting triggers; it leaves existing `extra_instructions` in TOML. On this baseline, the unclean-start `quick_check` runs after migration and pending foreign-key verification; the pending #543 safety change moves that check before persistent changes to an existing unclean database, as described above. Verify final version numbers against the release commit.

## Verification

These notes were checked against landed source and the pending branch commits, not a release binary. On their respective branches, the focused #540 tests observed hash-checked adoption, unchanged TOML, and the instructions on the next Turn; the preceding #541 revision's loopback test observed the adopted conversation endpoint and the original embedding endpoint. The current revision has not been verified by that run. The #543 macOS fixtures exercised process abort and reopen at storage boundaries, not power-loss durability. The #548 fixtures exercise synthetic startup observations. The #545 Windows fixture targets Ctrl+Break and a clean reopen; no completed Windows run of that revision was verified for this draft. Real Ctrl+C, console close, logoff, system shutdown, and OS deadline behavior were not observed. No v0.22.0 package, installed upgrade or downgrade, or all-OS release acceptance was verified.

## 日本語

この草案は v0.21.0 以降の変更と、「取り込み待ち（草案）」に記載したブランチの変更をまとめたものです。リリース告知ではありません。

### Instruction layer を管理する（#531）

`shellboy layer add`、`list`、`get`、`update`、`remove` を使って、SQLite 上の動的な instruction 宣言を管理できます。`--global` または `--thread THREAD_ID` で範囲を選び、絶対パスのファイルまたはインラインテキストを登録します。list と get では宣言とソースの観測情報を確認でき、list はページ単位です。各範囲の宣言は数値の順序、ID、owner の順に並びます。Thread を削除すると、その宣言も削除されます。

新しく準備する Turn では、Core preamble、設定された `extra_instructions` ファイル、動的な global layer、プロジェクトの `AGENTS.md`、対象 Thread 専用の layer の順に instruction を取り込みます。そのため、プロジェクトの instruction は component note より優先されます。準備済みの Turn は retry や continuation でも取り込み済みの instruction head を維持します。`extra_instructions` は引き続き `config set` で管理する設定リストであり、layer コマンドの対象ではありません。layer コマンドは `AGENTS.md` を編集しません。

読み取れない、存在しない、通常ファイルではない、サイズ上限を超える、または UTF-8 として不正な instruction ファイルはスキップされます。`status` または `thread get` の `instruction_warnings` で警告を確認してください。宣言と観測情報には `layer list`、取り込み済み metadata と request evidence には `thread get` または `thread request` を使います。provider に送る instruction に秘密情報を含めないでください。

### 取り込み済みのガイドと内部変更

- **タスク別のコマンド手順（#536）。** 既存コマンドで作業する手順をガイドに追加しました。コマンドの動作は変わりません。
- **成功した Shell の結果を小さくする（#532）。** 通常の前景 Shell が成功したとき、モデル向けの結果から起動時情報と時間情報を省きます。保存済み History は変わりません。実行 ID、終了結果、完了・後処理の情報、出力は引き続き含まれます。起動時情報や時間情報は `shellboy shell get --execution ID` で確認できます。
- **内部の責務分離とテストを改善する（#533、#537）。** 共有の読み取り処理と純粋な処理を owner のポリシーから分離しました。protocol crate は通知、実行情報、操作結果、サービスなどの通信レコードを保持します。Core は引き続き単一バイナリを構成し、スキーマの組み立て、操作の検証、振り分けを担当します。入力履歴のテストは、DB ワーカーの停止からキューの飽和を推測せず、IPC 受付時の拒否を観測します。コマンドの追加はなく、別件の Windows のキュー飽和問題を修正したものではありません。

### 取り込み待ち（草案）

次の項目は、この草案の基準となる `main`（`db04d7bc8c`）にはまだ入っていません。以下は各ブランチの実装内容です。取り込み状況、バージョン番号、検証結果はリリース対象のコミットで再確認します。#543 の追加の起動経路見直しと #533 の Step 4b は対象外です。

- **設定がいつ反映されるかを確認する（#534）。** ガイドは、誰が変更するかと、保存値がいつ反映されるかを整理しました。反映時点は owner または TUI の起動時、作成時、次の Run または新しい Turn、保存時です。状態の保存場所と反映時点の対応表を追加しました。ガイド自体はコマンドの動作を変えません。
- **端末テストを接続済みの経路へ移す（#535）。** テストを移行し、未使用の組み込み起動 API を削除しました。通常の Quit の動作は変わりません。
- **コマンドごとの出力を確認する（#539）。** ガイドで一覧の範囲、続きの取得、時刻フィルター、出力形式を説明しました。`events wait` では、不正なカーソルや owner より先の位置を指すカーソルは `cursor_expired` です。`--change-cursor` を省いて基準を取り直してください。1,024 バイトを超えるカーソルは `invalid_argument` です。`resync_required` は新しいカーソルを返す成功結果です。保存済みの情報を読み直し、返されたカーソルで続けてください。[CLI リファレンスの復旧手順](guides/cli-reference.md#change-hints-events-wait-243)を参照してください。`schedule add` と `service add` は親 Thread が存在しないと `thread_not_found` を返します。`service add` と `service set` は同じ Thread に同名のサービスがあると `operation_conflict` を返します。
- **確認した手編集だけを採用する（#540）。** `shellboy config get` は秘密情報を伏せた保存値と有効値、未反映の項目とその反映時点を表示します。表示された `file.content_hash` を `shellboy config adopt --expected-hash HASH` に渡します。古いハッシュは拒否されます。採用は対象設定を反映しますが、TOML は書き換えません。`config set` が保存・反映するのは明示した変更だけです。起動時設定の変更は結果の案内に従ってください。TUI を開き直すことと owner を再起動することは別です。
- **共有接続を変更しても実行中の埋め込みインデックスは変えない（#541）。** 埋め込みと同じ接続名を使う会話でも、次の Run から採用済みの定義を使います。埋め込みは owner の再起動まで、起動時の定義、インデックスの識別情報、ポリシーを維持します。`config get` ではそれぞれの反映時点を確認できます。進行中の Run は開始時に取り込んだ接続設定を使い続けます。
- **アップグレード前にグローバルの圧縮設定を移す（#542）。** 旧 `[compaction]` テーブルは拒否されます。独自の `auto_at_tokens` と `summary_max_chars` は、上書き設定のない各対象 `[connections.<name>]` に移してから `[compaction]` を削除してください。上書きがなければ組み込みの既定値は入力 200,000 トークン、要約 20,000 文字です。Thread 単位の上書きが引き続き優先されます。
- **正常に停止しなかったデータベースは変更前に検査する（#543、安全対策）。** 異常停止後の次回起動では、既存のスキーマとマイグレーション履歴を検証し、ジャーナルモードの変更、移行予定の記録、マイグレーションの適用より先に SQLite の `quick_check` を実行します。保留中の外部キー検証は移行後に行います。オフライン VACUUM は書き込み用に開く前に異常停止時と同じマーカーを記録します。既存のマーカーが正常停止を示していなければ、チェックポイントや書き換えの前に検査し、VACUUM ではその状態を解除しません。ドライランはマーカーを変更しません。起動診断には取得可能な OS 起動情報と、既存の中断処理の所要時間を追加しました。復旧対象の検索方法は変更せず、マイグレーションも追加しません。
- **Windows のコンソールイベントを通常の停止処理に渡す（#545）。** Windows が `shellboy serve` に Ctrl+C、Ctrl+Break、コンソールの閉鎖、ログオフ、シャットダウンを通知した場合、Core は正常停止を要求します。起動中の要求では起動処理が完了してから閉じます。正常停止を記録するのはクローズ成功後です。OS の制限時間に間に合わなければ、マーカーは正常停止を示さないまま残ることがあります。
- **接続受付前の起動処理を観測する（#548）。** ロックを保持する owner が、起動段階、最後に観測した進捗、中断時の影響、利用可能な過去の比較情報を、サイズ上限のある `startup-progress.json` に書き出します。このファイルの読み取りに DB は不要です。ブランチの `51afea078d` は、同じ DB の比較可能な前回検査がある場合に限り、前回の検査に基づく推定値を記録します。検査済みページ数ではありません。検査を中断すると最初から実行し、マイグレーションは未適用の最初のバージョンから再開します。記録の欠落、不正、古さだけでは停止を判断できません。

### アップグレード

`shellboy shutdown --data-dir DIR` で旧 owner を停止し、終了を確認してからデータディレクトリ全体をバックアップしてください。アップグレード後に旧版へ戻す場合は、新しい Core を停止してアップグレード前のバックアップを復元してください。アップグレード済みのディレクトリを旧版で開かないでください。

この草案が参照する `main` の IPC プロトコルバージョンは **79**、owner DB のスキーマバージョンは **84** です。`0084_thread_instruction_layers.sql` は instruction layer のテーブル、インデックス、クォータ集計用トリガーを追加します。既存の `extra_instructions` は TOML に残ります。この時点の `main` では、異常停止後の `quick_check` は移行と保留中の外部キー検証の後に実行します。取り込み待ちの #543 の安全対策では、既存の異常停止 DB に永続的な変更を加える前に、この検査を実行します。最終的なバージョン番号はリリース対象のコミットで確認してください。

### 検証

記述は取り込み済みのソースと取り込み待ちのブランチのコミットと照合しました。リリースバイナリでの検証ではありません。各ブランチの絞り込んだテストでは、#540 でハッシュ付きの採用、TOML の不変、次の Turn への指示の反映を確認し、#541 では一つ前の改訂で新しい会話用 URL と起動時の埋め込み用 URL の双方へのリクエストを確認しました。現在の改訂での実行は未確認です。#543 の macOS テストは処理の境界でプロセスを中断して再起動しましたが、電源断での耐久性は検証していません。#548 は合成データを使った起動観測のテストです。#545 の Windows テストは Ctrl+Break と正常な再起動を対象にしますが、この改訂の Windows 実行完了は確認していません。実際の Ctrl+C、コンソールの閉鎖、ログオフ、システムのシャットダウン、OS 制限時間の動作は未確認です。v0.22.0 のパッケージ、インストール環境でのアップグレードやダウングレード、全 OS のリリース受け入れは検証していません。
