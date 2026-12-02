# Shellboy Core v0.22.0 (draft)

This draft covers changes on `main` since v0.21.0. It is not a release announcement: no version bump or release tag has been made.

## Manage instruction layers (#531; IPC 79)

Use `shellboy layer add`, `list`, `get`, `update`, and `remove` to manage dynamic instruction declarations in SQLite, either with `--global` or `--thread THREAD_ID`. A declaration can reference an absolute file or contain inline text. List and get show declarations and source observations; list is paginated. Global and exact-Thread declarations are ordered by numeric order, ID, then owner. Removing a Thread also removes its declarations.

A newly prepared Turn captures instructions in this order: Core preamble, configured `extra_instructions` files, dynamic global layers, project `AGENTS.md`, then exact-Thread layers. Project instructions therefore take precedence over component notes. A prepared Turn keeps its captured instruction head across retries and continuations. `extra_instructions` remains a configuration list managed with `config set`; it is not a layer command target. Layer commands do not edit `AGENTS.md`.

Unreadable, missing, nonregular, oversized, or invalid-UTF-8 instruction files are skipped. Inspect `instruction_warnings` in `status` or `thread get`, use `layer list` for declarations and observations, and use `thread get` or `thread request` for captured metadata and request evidence. Do not put secrets in instructions sent to the provider.

## Shell results, Core/protocol separation, and guides

- **See a smaller result for ordinary successful Shell calls (#532):** The model-facing result now omits `command`, `cwd`, `thread_id`, `run_id`, `turn_id`, `started_at`, and `elapsed_ms` from an ordinary successful foreground Shell result. The result still includes its execution status, exit outcome, completion/cleanup facts, execution ID, output, and any retained output instructions. This projection does not change saved History or the full facts returned by exact-ID Shell reads such as `shellboy shell get` and `shellboy shell read` (or waits). Use those reads when the omitted launch or timing details are needed.
- **Continue Core's one-binary architecture while separating shared protocol types (#533, work in progress):** Since v0.21.0, shared protocol types and pure helpers have moved into a workspace protocol crate in a sequence of behavior-preserving extraction commits. Core still owns operation dispatch and validation and builds the Shellboy binary; this work does not add a second binary or a new user command.
- **Find task-oriented command guidance (#536):** Existing guides now explain shipped commands through user tasks and link to command-specific reference material. This is documentation; command behavior is unchanged.
- **Keep the input-history admission witness independent (#537):** The recall refusal test now observes admission at the IPC boundary rather than relying on a database-worker barrier to imply frontend queue saturation. This changes test evidence, not runtime behavior. The separate Windows queue-saturation issue remains unresolved and is not claimed as fixed.
- **State ownership inventory (#534):** The commits add an inventory and proposal about where mutable state is stored and when changes take effect. This is design documentation only; the proposed state-policy changes are not implemented.

## Upgrade notes

Back up the full data directory before upgrading. Request shutdown with `shellboy shutdown --data-dir DIR` and confirm the old owner process has exited before replacing it. This draft's source tree reports IPC protocol version 79 and owner database schema version 84. The schema migration `0084_thread_instruction_layers.sql` creates the instruction-layer table, its global and ordering indexes, and logical-history quota accounting triggers. Existing `extra_instructions` remain configuration-backed; the migration does not convert those paths into layer rows. No manual data conversion is specified by this migration. Regenerate protocol types with `shellboy protocol schema` from the Core version in use; protocol 79 is the current compatibility boundary.

## Verification

The release-note facts above were checked against commits on `main` after tag `v0.21.0`, Issues #531 and #533–#537, the protocol 79 design note, the CLI/configuration guides, the protocol version constant, and migration 84. This is source inspection only. No v0.22.0 binary has been built or installed, no release tag exists, and no end-to-end release acceptance or cross-platform runtime behavior has been observed. The existing CI/test commits described above are not a claim that this draft itself has passed a release qualification run.

## 日本語

この草案は、タグ `v0.21.0` 以降の `main` の変更を記載します。リリース告知ではありません。バージョン更新とリリースタグ作成は行っていません。

### Instruction layer を管理する（#531、IPC 79）

`shellboy layer add`、`list`、`get`、`update`、`remove` を使って、SQLite 上の動的な instruction 宣言を管理できます。`--global` または `--thread THREAD_ID` で範囲を選び、絶対パスのファイルまたはインラインテキストを登録します。list と get では宣言とソースの観測情報を確認でき、list はページ単位です。各範囲の宣言は数値の順序、ID、owner の順に並びます。Thread を削除すると、その宣言も削除されます。

新しく準備する Turn では、Core preamble、設定された `extra_instructions` ファイル、動的な global layer、プロジェクトの `AGENTS.md`、対象 Thread 専用の layer の順に instruction を取り込みます。そのため、プロジェクトの instruction は component note より優先されます。準備済みの Turn は retry や continuation でも取り込み済みの instruction head を維持します。`extra_instructions` は引き続き `config set` で管理する設定リストであり、layer コマンドの対象ではありません。layer コマンドは `AGENTS.md` を編集しません。

読み取れない、存在しない、通常ファイルではない、サイズ上限を超える、または UTF-8 として不正な instruction ファイルはスキップされます。`status` または `thread get` の `instruction_warnings` で警告を確認してください。宣言と観測情報には `layer list`、取り込み済み metadata と request evidence には `thread get` または `thread request` を使います。provider に送る instruction に秘密情報を含めないでください。

### Core/protocol の分離とガイド

- **通常の成功した Shell 呼び出しの結果を小さくする（#532）：** モデル向けの通常の成功した foreground Shell 結果から `command`、`cwd`、`thread_id`、`run_id`、`turn_id`、`started_at`、`elapsed_ms` を省くようになりました。実行状態、終了結果、完了・cleanup の事実、実行 ID、出力、および保持される出力読み取り案内は引き続き含まれます。この projection は保存済み History や、`shellboy shell get`、`shellboy shell read`（および wait）による ID 指定の完全な読み取りを変更しません。省略された起動時や時間情報が必要な場合は、これらの読み取りコマンドを使ってください。
- **単一バイナリのまま共有 protocol 型を分離する（#533、作業継続中）：** v0.21.0 以降、動作を変えない段階的な抽出により、共有 protocol 型と純粋な helper を workspace の protocol crate に移しました。operation の dispatch と validation は引き続き Core が所有し、Shellboy バイナリも Core が構成します。第2のバイナリや新しいユーザーコマンドは追加していません。
- **タスク別のコマンド説明を見つける（#536）：** 既存ガイドが、タスクから利用可能なコマンドとリファレンスへのリンクを説明するようになりました。これはドキュメントの変更で、コマンドの動作は変わりません。
- **input-history admission のテスト根拠を独立させる（#537）：** recall 拒否のテストは、database worker の barrier から frontend queue の飽和を推測せず、IPC 境界で admission を確認するようになりました。実行時の動作変更ではありません。別途残っている Windows の queue-saturation 課題を解決したとは主張しません。
- **状態の保存場所に関する inventory（#534）：** 変更可能な状態の保存場所と反映時点に関する inventory と提案が追加されました。設計ドキュメントのみで、提案された状態ポリシーの変更は実装されていません。

### アップグレード

アップグレード前にデータディレクトリ全体をバックアップしてください。`shellboy shutdown --data-dir DIR` で停止を要求し、置き換え前に旧 owner process の終了を確認してください。この草案の source tree は IPC protocol version 79、owner database schema version 84 を示します。schema migration `0084_thread_instruction_layers.sql` は instruction layer table、global と順序用 index、logical-history quota accounting trigger を作成します。既存の `extra_instructions` は設定ファイル管理のままで、この migration はそのパスを layer row に変換しません。この migration が求める手動データ変換はありません。利用する Core version の `shellboy protocol schema` で protocol 型を再生成してください。protocol 79 が現在の互換性境界です。

### 検証

上記のリリースノート記述は、タグ `v0.21.0` 以降に `main` に入った commit、Issue #531 と #533〜#537、protocol 79 の設計記録、CLI/configuration guide、protocol version constant、migration 84 と照合した source inspection に基づきます。これはソース確認のみです。v0.22.0 バイナリは build・install されておらず、リリースタグもありません。エンドツーエンドのリリース受け入れや複数 platform での実行時動作は確認していません。上記の CI/test 関連 commit は、この草案自体がリリース検証を通過したことを意味しません。
