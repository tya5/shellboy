# Shellboy Core v0.23.0

Draft: changes since Core v0.22.0, through main commit `aafee59`.

**Pending landing, not included in this source cut:** owner-lifetime `serve --instructions` and
`serve --docs-source` inputs (#551), startup plan facts (#550), and third-party notices in Core release
archives (#557).

## Manage Docs sources and global instructions in the owner (#553)

On startup, each owner copies eligible `[[docs.sources]]` registrations and
`extra_instructions` file paths from its selected `config.toml` into its own
database. Both eligible moves and their receipts commit together; Core does not
rewrite the file. The imported instruction files form the leading global layers
in their original order. If a user-owned global File layer already points at the
same path, it keeps its registration ID and moves into that prefix.

Use `shellboy docs source list`, `get`, `add`, `update`, and `remove` to manage
registered folders through the running owner, and `shellboy layer list --global`
to find imported instruction declarations. Docs reads custom registrations from
the running owner, not TOML. Without the owner, bundled guides still work and
registered folders are unavailable. Edits to retired keys after a successful
move do not affect the registries, and deleting an imported registration does
not cause it to reappear on restart.

## Startup and shell diagnostics

- **Identify a serve startup attempt before Ready (#556).** After acquiring the
  owner lock, `shellboy serve` flushes a stdout JSON `starting` event with
  `protocol_version`, `instance_id`, and the absolute `data_dir` before publishing
  startup progress. Match the instance ID with `startup-progress.json`. Wait for
  the separate `ready` event before sending requests. A competing process that
  cannot acquire the lock does not emit `starting`.
- **Distinguish Windows process-exit failures (#555).** The optional
  `process_exit_failure` field in `shellboy shell get` reports
  `process_wait_error` when a process wait or exit-code read fails, or
  `exit_unconfirmed_after_cancellation` when exit is not observed within the
  existing wait budget after requesting Job termination. Neither an empty Job
  nor drained output establishes an exit code.

## Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has exited,
and back up the entire data directory and any separately located selected
configuration file before the first start of the new Core.

After the first start, check `shellboy config get` or owner-wide `shellboy status`
for `docs_source_move` and `extra_instructions_move`. For each key, the notice
`moved_remove_from_config` means the move succeeded: remove that old key from
`config.toml` by hand. Once moved, neither key is read as live configuration.
`changed_after_move` means later TOML edits were ignored; restarting will not
apply them. Use `docs source` or `layer` to change the registrations instead.
For a `not_applied_*` notice, keep the affected key, correct the input or
resolve the reported Docs name/path conflict or size limit, and restart to retry
that move. A refusal in one move does not block the other. See the
[Configuration guide](guides/configuration.md#docs-source-registrations).

To downgrade, stop the new owner and restore the pre-upgrade data and
configuration backups. Do not open the upgraded directory with the older Core.

IPC protocol version: **82**. Owner database schema version: **86**.
`0085_docs_registry.sql` adds the Docs registry and its move receipt;
`0086_instructions_move.sql` adds the moved-layer prefix marker and instruction
move receipt.

## Verification

[Hosted CI](https://github.com/tya5/shellboy/actions/runs/47055497687) passed at
`aafee59` on Linux, Windows, and both macOS shards. This verifies the source cut,
not release archives, an installed upgrade or downgrade, or the pending items.

## 日本語

ドラフト: Core v0.22.0 以降、main のコミット `aafee59` までの変更です。

**未マージ（pending landing、このソースには未収録）:** owner の稼働中だけ有効な起動時入力
`serve --instructions` と `serve --docs-source`（#551）、起動予定の情報（#550）、
Core の配布アーカイブへのサードパーティー通知の同梱（#557）。

### Docs ソースとグローバル指示を owner で管理する（#553）

起動時に各 owner は、選択した `config.toml` の `[[docs.sources]]` の登録と
`extra_instructions` のファイルパスを、移行条件を満たすものについて自身の DB にコピーします。
移行可能な両方のデータと移行済みの記録は同じトランザクションで保存され、Core は設定ファイルを
書き換えません。取り込んだ指示ファイルは元の順序のままグローバルレイヤーの先頭に並びます。
同じパスを指すユーザー所有のグローバル File レイヤーがあれば、登録 ID を変えずにその並びへ移します。

フォルダーの登録は、実行中の owner に対する `shellboy docs source list`、`get`、`add`、
`update`、`remove` で管理します。取り込んだ指示は `shellboy layer list --global` で確認できます。
Docs が独自の登録を読む先は実行中の owner であり、TOML ではありません。owner が停止中でも
同梱ガイドは利用できますが、登録フォルダーは利用できません。移行後に旧キーを編集しても登録には
反映されず、削除した登録が再起動で復活することもありません。

### 起動とシェルの診断

- **Ready より前に `serve` の起動試行を識別する（#556）。** `shellboy serve` は owner ロックを
  取得した後、起動進捗を記録する前に、`protocol_version`、`instance_id`、絶対パスの `data_dir` を
  含む JSON の `starting` イベントを標準出力へ書き出してフラッシュします。`startup-progress.json`
  とは `instance_id` で照合してください。要求を送るのは別の `ready` イベントを受け取った後です。
  ロックを取得できなかった競合プロセスは `starting` を出力しません。
- **Windows でプロセスの終了を確認できなかった理由を区別する（#555）。** `shellboy shell get` の
  任意フィールド `process_exit_failure` は、終了待機または終了コードの取得に失敗した場合は
  `process_wait_error`、Job の終了を要求した後に既存の待機時間内で終了を確認できなかった場合は
  `exit_unconfirmed_after_cancellation` を返します。Job が空でも、出力を読み切っても、
  終了コードを確認できたことにはなりません。

### アップグレード

`shellboy shutdown --data-dir DIR` で旧 owner を停止し、終了を確認してください。新しい Core を
初めて起動する前に、データディレクトリ全体と、別の場所にある場合は選択した設定ファイルも
バックアップしてください。

初回起動後、`shellboy config get` または owner 全体の `shellboy status` で `docs_source_move` と
`extra_instructions_move` を確認します。`moved_remove_from_config` が表示されたキーは移行済みです。
そのキーを `config.toml` から手動で削除してください。移行済みのキーは実行時設定として読み込まれません。
`changed_after_move` は、移行後の TOML の編集が無視されたことを示します。再起動しても反映されません。
登録を変更するには `docs source` または `layer` を使ってください。`not_applied_*` が表示された場合は、
対象のキーを残し、不正な入力や、報告された Docs の名前とパスの競合または容量超過を解消してから
再起動して移行をやり直してください。一方の移行が保留されても他方は妨げられません。詳しくは
[設定ガイド](guides/configuration.md#docs-source-registrations)を参照してください。

旧版へ戻す場合は、新しい owner を停止して、アップグレード前のデータと設定のバックアップを
復元してください。アップグレード済みのディレクトリを旧版で開かないでください。

IPC プロトコルバージョンは **82**、owner DB のスキーマバージョンは **86** です。
`0085_docs_registry.sql` は Docs の登録と移行済みの記録を追加し、`0086_instructions_move.sql` は
移行したレイヤーを先頭に置くための印と指示の移行済み記録を追加します。

### 検証

`aafee59` は [ホスト CI](https://github.com/tya5/shellboy/actions/runs/47055497687)（Linux、Windows、
macOS の両シャード）を通過しました。確認したのはこのソースの基準点です。配布アーカイブ、実機での
アップグレードや旧版への復元、未マージの項目は検証していません。
