# Shellboy Core v0.25.0

Changes since Core v0.24.0, through main commit [`5692d5a`][source].

## Enable or disable instruction layers without deleting them (#597, #599)

Use `layer update SCOPE --id LAYER --enabled false` to disable a layer, or
`--enabled true` to enable it again. This works for global and Thread-specific
layers, including a Thread's cwd `AGENTS.md`. Disabled layers stay listed and
readable but are left out of new Turn preparation. `layer list --thread ID`
shows whether each layer was applied to the latest saved Turn, not whether it
would apply today. Clients can refresh when another client commits a layer
change. See the [CLI reference][cli].

## Free storage without deleting the Thread (#598, #601)

Run `thread prune --thread ID --dry-run` to preview which originals can be
released after compaction. Review the preview, export or extract anything you
need, and confirm with `thread prune --thread ID --confirm MARKER` from an
external owner client. If the preview is stale, run it again before confirming.

Prune keeps the Thread, summaries, current path, and paid vectors. Released
originals can no longer be read or restored. Confirmed pruning schedules normal
history cleanup, making database space available for reuse; returning that space
to the OS requires a separate offline vacuum. The guides explain how to compare
cleanup options, preview the impact, and get approval before removing data.

## Find the running owner's data and configuration (#603)

Unscoped `status` from an external client now reports the absolute `data_dir`
and `config_path` resolved by the running owner, regardless of the client's own
working directory. The selected configuration file need not exist yet.

## A clearer terminal Welcome screen (#604, #605, #606)

- The Welcome banner shows the product version reported by `shellboy --version`.
- Terminals measured to support narrow box-drawing glyphs use them for borders
  and markers again. Wide or unmeasured terminals keep the ASCII fallback.
- Supported terminals display the new six-row shaded wordmark. The ASCII
  fallback is five rows.

## Measure a Thread before cleaning up (#602)

Run `thread size --thread ID` to measure saved history, raw output, and managed
attachments for one exact Thread. It reports own and shared logical bytes
separately. This on-demand read does not estimate how much disk space deletion
would free.

## Shared Thread export encoder (#610)

The CLI and remote clients share a streaming encoder for retained Thread
history in JSONL. CLI exports still publish atomically, and import is unchanged.
Export reads live history, not a snapshot or a full backup.

## Find the working directory of a saved answer (#611)

History reads can now include the effective working directory recorded for an
adopted answer's request. This helps clients resolve relative paths after the
Thread's working directory changes. Older answers and other nodes omit it.
Core does not track shell `cd` or resolve the links itself.

## Other changes

- External CLI attachment sends no longer fail merely because a Run saves a
  result in the same Thread during attachment preparation (#600).
- The terminal UI and guides use Core consistently and explain the difference
  between Core, the running owner, and its clients (#596).
- Release checks validate the full `shellboy --version` string, including the
  native IPC version (#595).

## Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has
exited, and back up the entire data directory and any separately located
configuration before starting the new owner. Update native clients and the
owner together: this source cut uses native IPC **100**, compared with **95** in
Core v0.24.0. The independent CLI contract remains **1**.

The owner database moves from schema **87** to **90** at this source cut.
[Migration 88][migration-88] adds the instruction-layer enabled flags;
[migration 89][migration-89] adds a reverse lookup index used by prune;
[migration 90][migration-90] adds a nullable working directory for saved answers. The
index build may make the first startup take longer on a large database. Do not
open an upgraded data directory with an older Core. To roll back, stop the new
owner and restore the pre-upgrade data and configuration backups before
starting the older build.

## Verification

[Hosted CI run 47640044180][source-ci] passed on `5692d5a` (Ubuntu, Windows,
and both macOS shards). It verifies that source cut, not a v0.25.0 release
candidate or published archives. Installation, upgrade, rollback, and
physical-host checks are recorded separately in the [validation record][acceptance].

---

# Shellboy Core v0.25.0（日本語）

Core v0.24.0 から main のコミット [`5692d5a`][source] までの変更です。

## 指示レイヤーを削除せずに有効・無効を切り替える（#597、#599）

`layer update SCOPE --id LAYER --enabled false` で無効にし、`--enabled true`
で再び有効にできます。グローバルとスレッド固有のレイヤーに加え、スレッドの作業
ディレクトリにある `AGENTS.md` も対象です。無効にしても一覧表示と読み取りは可能
ですが、新しいターンの準備には使われません。`layer list --thread ID` に表示される
適用状況は、現在の設定ではなく、直近の保存済みターンで実際に適用されたかどうかを
示します。別のクライアントがレイヤーの変更を確定すると、クライアントは一覧を更新
できます。詳しくは [CLI リファレンス][cli] を参照してください。

## スレッドを削除せずに保存容量を減らす（#598、#601）

`thread prune --thread ID --dry-run` で、コンパクション後に解放できる原文を確認
できます。必要な内容は先にエクスポートするか抽出し、オーナーに接続する外部
クライアントから `thread prune --thread ID --confirm MARKER` で確定します。
プレビューが古くなった場合は、確定する前に取り直してください。

スレッド、要約、現在の履歴経路、料金を支払って生成したベクトルは保持されます。
解放した原文は読み取り・復元できなくなります。確定後は通常の履歴クリーンアップが
予定され、データベースの空き領域を再利用できます。OS に領域を返すには、オーナーを
停止して別途 vacuum を実行してください。ガイドには、整理方法の比較、影響の事前
確認、データ削除前の承認についての手順を追加しました。

## 稼働中のオーナーが使うデータと設定の場所を確認する（#603）

外部クライアントから対象を限定せずに `status` を実行すると、クライアント側の作業
ディレクトリに関係なく、稼働中のオーナーが解決した `data_dir` と `config_path` の
絶対パスが表示されます。選択された設定ファイルがまだ存在しない場合も表示します。

## ターミナルのウェルカム画面を改善（#604、#605、#606）

- ウェルカム画面に `shellboy --version` と同じ製品バージョンを表示します。
- 罫線文字が 1 セル幅と測定できた端末では、枠線やマーカーに罫線文字を再び使用します。
  幅が広い端末や測定できない端末では、引き続き ASCII で表示します。
- 対応端末では陰影付きの新しい 6 行のワードマークを表示します。ASCII 版は 5 行です。

## 整理の前にスレッドの保存サイズを調べる（#602）

`thread size --thread ID` で、指定したスレッドの保存済み履歴、未加工の出力、管理対象の
添付ファイルを計測できます。スレッド固有の論理サイズと共有分を別々に表示します。
必要なときだけ実行する読み取りで、削除によって解放できるディスク容量の見積もりではありません。

## スレッドのエクスポート用エンコーダーを共通化（#610）

CLI とリモートクライアントは共通のエンコーダーで、保持されているスレッドの履歴を
JSONL としてストリーミング出力できます。CLI は引き続き出力先をアトミックに更新し、
インポートの動作は変わりません。エクスポートは読み取り時点の履歴を順次取得するもので、
スナップショットや完全なバックアップではありません。

## 保存済みの回答の作業ディレクトリを確認する（#611）

履歴の読み取りで、採用された回答のリクエストに記録された作業ディレクトリを取得できます。
スレッドの作業ディレクトリを変更した後でも、クライアントが過去の相対パスを解決する手掛かりに
なります。古い回答やその他のノードにはこの値はありません。Core はシェルの `cd` を追跡せず、
リンクの解決も行いません。

## その他の変更

- 外部 CLI での添付送信は、添付の準備中に同じスレッドでランの結果が保存されただけでは
  失敗しなくなりました（#600）。
- ターミナル UI とガイドの用語を Core に統一し、Core、稼働中のオーナー、クライアント
  の違いを説明しました（#596）。
- リリース時のチェックで、ネイティブ IPC バージョンを含む `shellboy --version` の
  出力全体を検証します（#595）。

## アップグレード

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データ
ディレクトリ全体と、別の場所にある設定ファイルをバックアップしてください。その後、
ネイティブクライアントとオーナーを一緒に更新します。このソース時点のネイティブ IPC
は **100** で、Core v0.24.0 の **95** から変わります。独立した CLI 契約番号は **1** の
ままです。

このソース時点で、オーナーのデータベーススキーマは **87** から **90** に更新されます。
[マイグレーション 88][migration-88] は指示レイヤーの有効フラグを、
[マイグレーション 89][migration-89] は prune が使う逆引きインデックスを、
[マイグレーション 90][migration-90] は保存済みの回答の作業ディレクトリを記録する列を
追加します。
大きなデータベースでは、インデックスの作成により初回の起動に時間がかかることが
あります。更新済みデータディレクトリを旧版の Core で開かないでください。ロール
バックする場合は、新オーナーを停止し、更新前のデータと設定をバックアップから復元
してから旧版を起動してください。

## 検証

コミット `5692d5a` の[ホスト CI 実行 47640044180][source-ci] は、Ubuntu、Windows、
macOS の両シャードで成功しました。検証対象はこのソース時点であり、v0.25.0 の
リリース候補や公開アーカイブではありません。インストール、アップグレード、ロールバック、実機での確認状況は
[検証記録][acceptance] を参照してください。

[source]: https://github.com/tya5/shellboy/commit/5692d5ae9a818d8815693bc82e4f8a23876853d8
[source-ci]: https://github.com/tya5/shellboy/actions/runs/47640044180
[cli]: https://github.com/tya5/shellboy/blob/5692d5ae9a818d8815693bc82e4f8a23876853d8/docs/guides/cli-reference.md
[migration-88]: https://github.com/tya5/shellboy/blob/5692d5ae9a818d8815693bc82e4f8a23876853d8/migrations/0088_layer_enabled.sql
[migration-89]: https://github.com/tya5/shellboy/blob/5692d5ae9a818d8815693bc82e4f8a23876853d8/migrations/0089_thread_replacement_reverse.sql
[migration-90]: https://github.com/tya5/shellboy/blob/5692d5ae9a818d8815693bc82e4f8a23876853d8/migrations/0090_answer_cwd.sql
[acceptance]: validation/acceptance.md#core-v0250-release-readiness
