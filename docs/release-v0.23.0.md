# Shellboy Core v0.23.0

Draft: changes since Core v0.22.0. Landed facts are based on main at `95730e57a8`.
**Pending landing:** launch inputs (#551), conditional Docs removal (#553 follow-up),
third-party archive notices (#557), and Turn-start correlation (#559). Their
sections describe the cited source revisions, not shipped or landed features.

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
not cause it to reappear on restart. See the [Docs][docs] and [layer][layers] guides.

**Conditional removal (pending).** Pass the exact `source.path` from
`docs source get` to `shellboy docs source remove --name NAME --expected-path PATH`
(`expected_path` over IPC). The owner compares the stored string without path
resolution in the same transaction as removal. A mismatch returns `changed`
and preserves the registration; omitting the guard removes by name. [Docs guide][guard]

## Owner-lifetime launch inputs (#551, pending)

Repeat `shellboy serve --instructions FILE` with absolute UTF-8 paths, and
`--docs-source NAME=PATH` to declare named folders for this owner process.
The flags are memory-only; change them by restarting with different flags.
Launch instruction files are captured in flag order after the moved legacy
prefix and before other global layers. Owner-wide `status` counts launch
instructions and lists launch Docs folders under `launch_inputs`. Run rows
show `instruction_warning_count`, including zero, rather than warning details.
List the read-only declarations with `layer list` and `docs source list`.
[Launch flags][launch] · [Status and declarations][launch-status] · [Run warnings][warnings]

## Startup and shell diagnostics

- **Identify a serve startup attempt before Ready (#556).** After acquiring the
  owner lock, `shellboy serve` flushes a stdout JSON `starting` event with
  `protocol_version`, `instance_id`, and the absolute `data_dir` before publishing
  startup progress. Match the instance ID with `startup-progress.json`. Wait for
  the separate `ready` event before sending requests. A competing process that
  cannot acquire the lock does not emit `starting`. [Serve readiness][ready]
- **See planned startup work before Ready (#550).** The same version-1
  `startup-progress.json` may include a `plan`: `quick_check_required`,
  `pending_migrations` (numbered migrations), `foreign_keys` (`none`, `scoped`,
  or `full`), and `interrupted_work: true` (recovery is scheduled, not evidence
  of work to settle). Missing facts are unknown; zero pending migrations can
  still mean fresh schema initialization. The plan is not an ETA or proof of
  liveness. [Startup record][plan]
- **Distinguish Windows process-exit failures (#555).** The optional
  `process_exit_failure` field in `shellboy shell get` reports
  `process_wait_error` when a process wait or exit-code read fails, or
  `exit_unconfirmed_after_cancellation` when exit is not observed within the
  existing wait budget after requesting Job termination. Neither an empty Job
  nor drained output establishes an exit code. [Shell diagnostics][shell]

## Correlate Turn starts with a send (#559, pending)

For a Turn started by a client send, use the same opaque `input_operation_id`
in the `turn_started` event change, `events.wait` live text, and the saved
History notification's typed `provenance.notification`. This is not a Run,
Turn, or node ID. A completion-held batch uses its first send in delivery
order; sends joining an existing Turn do not change its trigger. Non-send
starts omit the field, as does a batch whose first send has an oversized
pre-upgrade ID. New IDs longer than 1,024 UTF-8 bytes are refused; existing
receipts remain replayable. [Event contract][event] · [Live projection][live] · [History type][history]

## Third-party notices (#557, pending)

Look for `THIRD-PARTY-NOTICES.html` alongside the binary in each Core release
archive. The release workflow verifies the extracted file matches the generated
notices. [Archive staging][archive] · [Archive check][archive-check]

## Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has exited,
and back up the entire data directory and any separately located selected
configuration file before the first start of the new Core.
[Shutdown and backup][backup] · [Configuration file selection][config-path]

After the first start, check `shellboy config get` or owner-wide `shellboy status`
for `docs_source_move` and `extra_instructions_move`. For each key, the notice
`moved_remove_from_config` means the move succeeded: remove that old key from
`config.toml` by hand. Once moved, neither key is read as live configuration.
`changed_after_move` means later TOML edits were ignored; restarting will not
apply them. Use `docs source` or `layer` to change the registrations instead.
For a `not_applied_*` notice, keep the affected key, correct the input or
resolve the reported Docs name/path conflict or size limit, and restart to retry
that move. A refusal in one move does not block the other.
[Docs notices][docs-move] · [Instruction notices][layers]

To downgrade, stop the new owner and restore the pre-upgrade data and
configuration backups. Do not open the upgraded directory with the older Core. [Restore procedure][backup]

At the cited main cut: IPC protocol version **82**, owner database schema **86**.
[Protocol version][ipc] · [Migration ledger][schema]
`0085_docs_registry.sql` adds the Docs registry and its move receipt;
`0086_instructions_move.sql` adds the moved-layer prefix marker and instruction
move receipt.

## Verification

[Hosted CI](https://github.com/tya5/shellboy/actions/runs/47073414027) passed at
`95730e57a8` on Linux, Windows, and both macOS shards. This verifies the source cut,
not the final source, release archives, installed upgrade or downgrade, or pending items.

## 日本語

ドラフト: Core v0.22.0 以降の変更です。マージ済みの内容は main の `95730e57a8` に基づきます。
**未マージ:** 起動時入力（#551）、Docs 登録の条件付き削除（#553 の追加対応）、配布アーカイブの
サードパーティー通知（#557）、Turn 開始と送信の対応付け（#559）。該当する節はリンク先のソースに
基づくもので、マージや配布の完了を示すものではありません。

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
反映されず、削除した登録が再起動で復活することもありません。[Docs][docs]・[レイヤー][layers]

**条件付き削除（未マージ）。** `docs source get` が返した `source.path` をそのまま
`shellboy docs source remove --name NAME --expected-path PATH` に渡します（IPC では `expected_path`）。
owner はパスを解決せず、保存済みの文字列との比較と削除を同じトランザクションで行います。
不一致時は `changed` を返し、登録を保持します。条件を省略すると名前だけで削除します。[Docs ガイド][guard]

### owner の稼働中だけ有効な起動時入力（#551、未マージ）

`shellboy serve --instructions FILE` には UTF-8 で表現できる絶対パスを渡します。
名前付きフォルダーは `--docs-source NAME=PATH` で指定します。どちらのフラグも繰り返し指定でき、宣言はメモリにのみ
保持されます。変更するにはフラグを変えて再起動します。指示ファイルは移行済みの旧指示の後、他の
グローバルレイヤーの前に、フラグの順で取り込まれます。owner 全体の `status` は `launch_inputs` に
起動時の指示ファイル数と Docs フォルダーの一覧を表示します。Run の行には警告の詳細ではなく、
ゼロを含む `instruction_warning_count` を表示します。読み取り専用の宣言は `layer list` と
`docs source list` で確認できます。[起動フラグ][launch]・[状態と宣言][launch-status]・[Run の警告数][warnings]

### 起動とシェルの診断

- **Ready より前に `serve` の起動試行を識別する（#556）。** `shellboy serve` は owner ロックを
  取得した後、起動進捗を記録する前に、`protocol_version`、`instance_id`、絶対パスの `data_dir` を
  含む JSON の `starting` イベントを標準出力へ書き出してフラッシュします。`startup-progress.json`
  とは `instance_id` で照合してください。要求を送るのは別の `ready` イベントを受け取った後です。
  ロックを取得できなかった競合プロセスは `starting` を出力しません。[受付開始][ready]
- **Ready より前に起動予定を確認する（#550）。** 同じバージョン 1 の `startup-progress.json` に
  `plan` が加わることがあります。`quick_check_required` は簡易検査の要否、`pending_migrations` は
  未適用の番号付きマイグレーション数、`foreign_keys`（`none`、`scoped`、`full`）は外部キー検査の
  範囲です。`interrupted_work: true` は回復処理が予定されていることを示し、対象がある証拠では
  ありません。省略された情報は不明で、未適用件数がゼロでも新規 DB の初期化は行われます。
  所要時間の見積もりでも、プロセスが動作中であることの証明でもありません。[起動記録][plan]
- **Windows でプロセスの終了を確認できなかった理由を区別する（#555）。** `shellboy shell get` の
  任意フィールド `process_exit_failure` は、終了待機または終了コードの取得に失敗した場合は
  `process_wait_error`、Job の終了を要求した後に既存の待機時間内で終了を確認できなかった場合は
  `exit_unconfirmed_after_cancellation` を返します。Job が空でも、出力を読み切っても、
  終了コードを確認できたことにはなりません。[シェルの診断][shell]

### Turn の開始と送信を対応付ける（#559、未マージ）

クライアントの送信で始まった Turn は、`turn_started` イベントの `change`、`events.wait` の
ライブテキスト、保存済み History 通知の型付き `provenance.notification` に同じ不透明な
`input_operation_id` を含みます。Run、Turn、ノードの ID ではありません。完了待ちの送信が
まとめて配信される場合は配信順の先頭を使い、既存の Turn への追加送信では開始時の ID は変わりません。
送信以外で始まった場合と、先頭の完了待ち送信がアップグレード前の上限超過 ID を持つ場合は省略されます。
新しい ID は UTF-8 で 1,024 バイトを超えると拒否されますが、既存の受付結果は再取得できます。
[イベントの仕様][event]・[ライブ情報][live]・[History の型][history]

### サードパーティー通知（#557、未マージ）

各 Core 配布アーカイブでは、実行ファイルと一緒に `THIRD-PARTY-NOTICES.html` を確認できます。
配布ワークフローは展開したファイルが生成した通知と一致することを検証します。
[アーカイブの作成][archive]・[アーカイブの検証][archive-check]

### アップグレード

`shellboy shutdown --data-dir DIR` で旧 owner を停止し、終了を確認してください。新しい Core を
初めて起動する前に、データディレクトリ全体と、別の場所にある場合は選択した設定ファイルも
バックアップしてください。[停止とバックアップ][backup]・[設定ファイルの選択][config-path]

初回起動後、`shellboy config get` または owner 全体の `shellboy status` で `docs_source_move` と
`extra_instructions_move` を確認します。`moved_remove_from_config` が表示されたキーは移行済みです。
そのキーを `config.toml` から手動で削除してください。移行済みのキーは実行時設定として読み込まれません。
`changed_after_move` は、移行後の TOML の編集が無視されたことを示します。再起動しても反映されません。
登録を変更するには `docs source` または `layer` を使ってください。`not_applied_*` が表示された場合は、
対象のキーを残し、不正な入力や、報告された Docs の名前とパスの競合または容量超過を解消してから
再起動して移行をやり直してください。一方の移行が保留されても他方は妨げられません。
[Docs の通知][docs-move]・[指示の通知][layers]

旧版へ戻す場合は、新しい owner を停止して、アップグレード前のデータと設定のバックアップを
復元してください。アップグレード済みのディレクトリを旧版で開かないでください。[復元手順][backup]

上記の main の基準点では、IPC プロトコルは **82**、owner DB のスキーマは **86** です。
[プロトコルバージョン][ipc]・[マイグレーション一覧][schema]
`0085_docs_registry.sql` は Docs の登録と移行済みの記録を追加し、`0086_instructions_move.sql` は
移行したレイヤーを先頭に置くための印と指示の移行済み記録を追加します。

### 検証

`95730e57a8` は [ホスト CI](https://github.com/tya5/shellboy/actions/runs/47073414027)（Linux、Windows、
macOS の両シャード）を通過しました。確認したのはこのソースの基準点です。最終ソース、配布アーカイブ、実機での
アップグレードや旧版への復元、未マージの項目は検証していません。

[docs]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/guides/docs.md#L23-L39
[layers]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/guides/configuration.md#L980-L997
[guard]: https://github.com/tya5/shellboy/blob/65d6489244d0d6fe6733005e94db74dfca98a820/docs/guides/docs.md#L33-L43
[launch]: https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/docs/guides/cli-reference.md#L1333-L1345
[launch-status]: https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/docs/guides/configuration.md#L1059-L1065
[warnings]: https://github.com/tya5/shellboy/blob/c0b388251a2c58095d9312ee1925d99566c65fc6/docs/guides/cli-reference.md#L193-L195
[ready]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/guides/cli-reference.md#L1336-L1345
[plan]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/design/runtime.md#L30-L41
[shell]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/guides/shell.md#L315-L325
[event]: https://github.com/tya5/shellboy/blob/3d4c7f984b6773016b716d2b495d5cf1bd0047e6/docs/design/protocol-versions/next-559.md#L5-L18
[live]: https://github.com/tya5/shellboy/blob/3d4c7f984b6773016b716d2b495d5cf1bd0047e6/src/control/live_admission.rs#L24-L45
[history]: https://github.com/tya5/shellboy/blob/3d4c7f984b6773016b716d2b495d5cf1bd0047e6/crates/shellboy-protocol/src/notification.rs#L6-L11
[archive]: https://github.com/tya5/shellboy/blob/165a8643f920ebe69b5603fe063b32be3df1864d/.github/workflows/release.yml#L187-L207
[archive-check]: https://github.com/tya5/shellboy/blob/165a8643f920ebe69b5603fe063b32be3df1864d/.github/workflows/release.yml#L229-L241
[backup]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/release-v0.22.0.md#L31-L33
[docs-move]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/guides/configuration.md#L1055-L1065
[ipc]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/src/protocol.rs#L66
[schema]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/src/storage.rs#L110-L113
[config-path]: https://github.com/tya5/shellboy/blob/95730e57a8ad8b1cdf5c1e4a1a70f0146b1c3b25/docs/guides/configuration.md#L270
