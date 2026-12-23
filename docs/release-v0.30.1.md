# Shellboy Core v0.30.1

## 日本語

v0.30.1 は v0.30.0 の修正リリースです。機能の追加はありません。

### 外部エージェントのスレッド

- v0.30.0 では、他のスレッドや CLI、クライアントの要求が IPC の共有処理枠（通常の要求用の 8）を使い切っている間に、実行中のエージェントのターンが自分の書き込み（`agent.turn.append`、`agent.turn.finish` など）を拒否され、`handler exited` で止まってスレッドが復旧待ちになることがありました。ハンドラーが送る要求は、共有の枠を使わず、そのハンドラー自身の枠だけで受け付けるようにしました。受付後は、クライアントの負荷がこの要求を拒否することはありません。
- 対象は、ハンドラーが送る `agent.turn.wait`、`agent.turn.append`、`agent.turn.finish`、`agent.turn.start`、`agent.background.report`、`agent.check.finish`、`agent.process.issue`、`agent.process.retire` です。
- 枠は、生きているハンドラー 1 つにつき 4 です。内訳は、待機の取得 1、書き込み 1、実行中の試行の観測 1、直前に閉じた観測 1 です。`attempt_id` を指定した待機は、相手が切断すると終了して枠を返します。`attempt_id` のない待機は、従来どおり切断では取り消しません。ハンドラーが自分の枠を超えると、通常の容量拒否（`retry_after_ms` 付き）を返します。ほかのハンドラーやクライアントの枠は減りません。
- 現在のハンドラーとして登録されていないトークンの要求は、受付時に `invalid_state`「Agent handler is not current」で拒否します。
- 接続の上限は、生きているハンドラー 1 つにつき 4 増えます（69 + 4 × 生きているハンドラー数）。Unix のシェル起動の確認が予約するファイルディスクリプターも、同じ現在の上限で数えます。ハンドラーの子プロセスが終了すると、その予約は戻ります。
- `shellboy status` の `ipc_admission` に `handler`（`limit` はハンドラー 1 つの枠、`refused` は全ハンドラーの拒否数）が加わりました。`max_connections` は、現在の生きているハンドラーの分を含みます。

### ネイティブ IPC

IPC は **132 から 133** になりました。`status` の `ipc_admission` に `handler: {limit, refused}` が加わっただけで、ほかのコマンドと結果は変わりません。テーブル、列、操作、請求の状態は増えません。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。ネイティブ IPC は **132 から 133** に変わります。オーナー DB スキーマは **105** のままで、移行はありません。オーナーと CLI は一緒に更新し、外部エージェントのハンドラー（ACP を含む）とそのほかのネイティブクライアントは IPC **133** 対応のビルドにそろえてください。CLI 契約は **1** のままです。ダウングレードには更新前のバックアップを使用してください。

## English

v0.30.1 is a fix release for v0.30.0. It adds no feature.

### External agent Threads

- In v0.30.0, while requests from other Threads, the CLI or clients held the whole shared IPC work class (8 slots for ordinary requests), a running agent Turn could have its own writes (`agent.turn.append`, `agent.turn.finish` and others) refused, stop with `handler exited`, and leave its Thread in recovery wait. Requests that a handler sends are now admitted under that handler's own bound and no longer take a slot from the shared class. Once a request is identified as a handler's, client load cannot refuse it.
- The requests are the handler's `agent.turn.wait`, `agent.turn.append`, `agent.turn.finish`, `agent.turn.start`, `agent.background.report`, `agent.check.finish`, `agent.process.issue` and `agent.process.retire`.
- The bound is 4 for each live handler: one wait pull, one write, one observation of the running attempt, and one observation the handler has just closed. A wait that names an `attempt_id` ends when its peer disconnects and returns its slot; a wait without `attempt_id` is still not cancelled by a disconnect, as before. A handler that exceeds its own bound gets the usual capacity refusal (with `retry_after_ms`); no other handler's or client's slots shrink.
- A request whose token is not a registered current handler is refused at admission with `invalid_state` "Agent handler is not current".
- The connection cap grows by 4 for every live handler (69 + 4 × live handlers). The descriptor reserve that checks Unix shell starts uses the same current cap. The reserve returns when the handler's child process exits.
- `shellboy status` `ipc_admission` gains `handler` (`limit` is one handler's bound, `refused` counts refusals across all handlers). `max_connections` includes the current live handlers.

### Native IPC

IPC moves from **132 to 133**. Only `status` `ipc_admission` gains `handler: {limit, refused}`; no other command or result changes. No table, column, operation or claim state is added.

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it exited, and back up the entire data directory and any separately located configuration. Native IPC moves from **132 to 133**. The owner DB schema stays at **105** and there is no migration. Update the owner and CLI together, and build external agent handlers (including ACP handlers) and other native clients for IPC **133**. The CLI contract remains **1**. To downgrade, restore the pre-upgrade backup.
