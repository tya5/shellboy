# Shellboy Core v0.28.0

Changes since the [v0.27.0 tag][previous], through Core main [`6baa502`][source].

## 日本語

### 履歴・分岐・作業状況

- `thread branches --revision N --range FIRST:LAST` で、選択中の履歴ページの序数範囲にある分岐マークだけを取得できます。親の削除でマークが変わる子スレッドも、削除と同じ変更通知に含まれます。分岐一覧とインラインマークも同じ保存済みの分岐情報を使います。家系全体や履歴本文の読み直しは不要です。
- すでに表示したストリーミングテキストは、ツール呼び出しに進んだ場合はコメントとして、回答になった場合は回答として履歴に残ります。確定した行は表示中の行と同じ ID を持ちます。TUI では履歴の復旧中も選択中のスレッドの作業状態を更新し、送信前に受理済みの履歴と入力を照合します。
- `status` のシェル作業に、利用できる場合は短い説明とコマンド抜粋が付きます。表示用の値は `shell list` と同じサニタイズ済みの値で、生のコマンドは含みません。作業一覧のページ取得では、必要な行を絞ってから表示情報を取得します。

### CLI と実行時の変更

- `wait --conditions-stdin` は待機条件を UTF-8 の JSON 配列で受け取ります。上限は 4,096 条件・1 MiB です。明示的な `--data-dir` または `--config` でオーナーを選ぶと、そのオーナーの接続先を使います。
- 添付の再利用では保存済みハッシュに対して内容を検証します。変化した添付や取得できない添付は、元の位置に対応する省略として扱い、変更後の内容に差し替えません。
- 接続の使用量制限が回復したか、人間が明示的に再試行して確認できます。モデルからの再試行は引き続き待機期間を守ります。委任エージェントのハンドラーは接続とスレッドの組ごとに分離され、あるスレッドでのハンドラー終了が別のスレッドのターンを停止しなくなります。

- プロバイダーが新しい非テキスト入力を拒否した場合、条件を満たすと、Core は追加分を記録済みのエラーと説明に置き換えます。ポリシーによる拒否は引き続き人の判断を待ちます。
- ストレージ障害で正常に終了できない場合は、最初の停止理由と未完了の終了記録を保持します。診断はデータのコピーで行ってください。

### ネイティブ IPC

共有の `events.wait` で、対象の履歴追加、選択中のスレッドの実行状態、Active 一覧の所属、名前付き受信箱の変更を、対応する範囲で受け取れます。履歴追加イメージなどは上限があり、再送されません。継続性を失った場合は、対象を絞って再取得してください。スレッド一覧のサマリーには保存済み詳細の改訂番号も含まれます。入力の保留は確定済みの状態として扱い、待機や調査の受理境界では型付きのキャンセル結果を保持します。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。ネイティブ IPC は **111 から 123**、オーナー DB スキーマは **92 から 102** に変わります。オーナーと CLI は一緒に更新し、ネイティブクライアントは IPC **123** 対応のビルドにそろえてください。CLI 契約は **1** のままです。新規データベースの初期化と既存データベースの移行には、同じ移行ファイルを使います。ダウングレードには更新前のバックアップを使用してください。

## English

### History, branches, and work status

- `thread branches --revision N --range FIRST:LAST` reads branch marks for one selected History ordinal range. Parent deletion publishes surviving children whose marks changed in the same change batch. The full branch listing and inline markers use the same stored divergence facts. Page marks do not require reading the family or History bodies.
- Streamed text already shown to the person is saved as commentary if the attempt proceeds to a tool call, or as a reply if it completes with an answer. The saved row keeps the live row's identity. The TUI keeps selected work facts current during History recovery and checks the accepted History before sending a draft.
- Shell work in `status` can include a short description and command excerpt. These use the same sanitized display values as `shell list`; raw commands are not returned. Status seeks the page's candidate keys before loading display details.

### CLI and runtime changes

- `wait --conditions-stdin` reads a UTF-8 JSON array of up to 4,096 conditions and 1 MiB. An explicit `--data-dir` or `--config` selects the owner's endpoint instead of inheriting a conflicting route.
- Attachment reuse verifies bytes against saved hashes. Changed or unavailable attachments are reported as omissions at their original positions rather than substituted.
- An explicit human retry can check whether a connection's usage limit has reset early; model-initiated retries still respect the cooldown. Delegated agent handlers are isolated per connection and Thread, so a handler exit in one Thread does not stop another Thread's Turn.

- When a provider rejects newly added non-text input for a documented request-dependent reason, Core can replace that added input with a recorded error and description. Policy refusals still stop for the person.
- If a storage fault prevents a clean shutdown, Core preserves the first stop reason and leaves the owner marked dirty. Diagnose storage on a preserved copy.

### Native IPC

A shared `events.wait` can carry committed History appends, selected-Thread execution facts, Active membership changes, and named Inbox changes in their respective scopes. Images such as History appends are bounded and not replayed; reestablish a scoped baseline when coverage is lost. Thread summaries also carry a revision for saved Thread details. Foreground input holds are committed facts; Wait and inspection preserve typed cancellation at admission.

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it exited, and back up the entire data directory and any separately located configuration. Native IPC moves from **111 to 123** and owner DB schema from **92 to 102**. Update the owner and CLI together and use native clients built for IPC **123**. The CLI contract remains **1**. Fresh database setup and upgrades now use the same migration files. To downgrade, restore the pre-upgrade backup rather than opening the upgraded database with the old binary.

## Verification / 検証

[Hosted checks][checks] passed on the source cut: quality, both native shards on Ubuntu, Windows, and macOS, and macOS database observation. This does not qualify a different release commit. Release archives must contain `LICENSE` and `THIRD-PARTY-NOTICES.html`; generate notices from the locked release checkout.

ソース時点の[ホスト検証][checks]では、品質チェック、Ubuntu・Windows・macOS の各 2 シャード、macOS の DB 観測が通過しました。別のリリースコミットにはこの結果を流用できません。配布アーカイブには `LICENSE` と、ロック済みのリリースソースから生成した `THIRD-PARTY-NOTICES.html` を同梱します。

[previous]: https://github.com/tya5/shellboy/tree/v0.27.0
[source]: https://github.com/tya5/shellboy/tree/6baa5028f87ec0ba48e5f452316c24e813c0c057
[checks]: https://github.com/tya5/shellboy/actions/runs/49657619334
