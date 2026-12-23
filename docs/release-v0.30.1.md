# Shellboy Core v0.30.1

## 日本語

v0.30.1 は v0.30.0 の修正リリースです。機能の追加はありません。

### 外部エージェントのスレッド

- v0.30.0 では、他のスレッドや CLI、クライアントの要求が IPC の共有処理枠（通常の要求用の 8）を使い切っている間に、実行中のエージェントのターンが自分の書き込み（`agent.turn.append`、`agent.turn.finish` など）を拒否され、`handler exited` で止まってスレッドが復旧待ちになることがありました。ハンドラーが送る要求は、共有の枠を使わず、そのハンドラー自身の枠だけで受け付けるようにしました。受付後は、クライアントの負荷がこの要求を拒否することはありません。
- 対象は、ハンドラーが送る `agent.turn.wait`、`agent.turn.append`、`agent.turn.finish`、`agent.turn.start`、`agent.background.report`、`agent.check.finish`、`agent.process.issue`、`agent.process.retire` です。
- 枠は、生きているハンドラー 1 つにつき 4 です。内訳は、待機の取得 1、書き込み 1、実行中の試行の観測 1、直前に閉じた観測 1 です。`attempt_id` を指定した待機は、相手が切断すると終了して枠を返します。`attempt_id` のない待機は、従来どおり切断では取り消しません。ハンドラーが自分の枠を超えると、通常の容量拒否（`retry_after_ms` 付き）を返します。ほかのハンドラーやクライアントの枠は減りません。
- 現在のハンドラーとして登録されていないトークンの要求は、受付時に `invalid_state`「Agent handler is not current」で拒否します。
- エージェントが自分のバックグラウンド処理（ビルドやテストなど）の終了を待ってターンを終えると、処理が終わっても続きが始まらず、実行中の表示のまま止まる不具合を直しました。`shellboy handler connect` が `agent.turn.start` と `agent.background.report` を拒否していたためです。v0.29.0 と v0.30.0 が対象です。
- 接続の上限は、生きているハンドラー 1 つにつき 4 増えます（69 + 4 × 生きているハンドラー数）。Unix のシェル起動の確認が予約するファイルディスクリプターも、同じ現在の上限で数えます。ハンドラーの子プロセスが終了すると、その予約は戻ります。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。ネイティブ IPC は **132**、CLI 契約は **1**、オーナー DB スキーマは **105** のままで、v0.30.0 から変わりません。移行はありません。既存の ACP ハンドラーとネイティブクライアントは、そのまま使えます。オーナーと CLI は一緒に更新してください。ダウングレードには更新前のバックアップを使用してください。

## English

v0.30.1 is a fix release for v0.30.0. It adds no feature.

### External agent Threads

- In v0.30.0, while requests from other Threads, the CLI or clients held the whole shared IPC work class (8 slots for ordinary requests), a running agent Turn could have its own writes (`agent.turn.append`, `agent.turn.finish` and others) refused, stop with `handler exited`, and leave its Thread in recovery wait. Requests that a handler sends are now admitted under that handler's own bound and no longer take a slot from the shared class. Once a request is identified as a handler's, client load cannot refuse it.
- The requests are the handler's `agent.turn.wait`, `agent.turn.append`, `agent.turn.finish`, `agent.turn.start`, `agent.background.report`, `agent.check.finish`, `agent.process.issue` and `agent.process.retire`.
- The bound is 4 for each live handler: one wait pull, one write, one observation of the running attempt, and one observation the handler has just closed. A wait that names an `attempt_id` ends when its peer disconnects and returns its slot; a wait without `attempt_id` is still not cancelled by a disconnect, as before. A handler that exceeds its own bound gets the usual capacity refusal (with `retry_after_ms`); no other handler's or client's slots shrink.
- A request whose token is not a registered current handler is refused at admission with `invalid_state` "Agent handler is not current".
- An agent that ended its Turn to wait for its own background work, such as a build or a test run, did not continue when that work finished, and its Thread stayed shown as running. `shellboy handler connect` refused `agent.turn.start` and `agent.background.report`; it now relays them. This affected v0.29.0 and v0.30.0.
- The connection cap grows by 4 for every live handler (69 + 4 × live handlers). The descriptor reserve that checks Unix shell starts uses the same current cap. The reserve returns when the handler's child process exits.

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it exited, and back up the entire data directory and any separately located configuration. Native IPC stays at **132**, the CLI contract at **1** and the owner DB schema at **105**, all unchanged from v0.30.0, and there is no migration. Existing ACP handlers and native clients keep working. Update the owner and CLI together. To downgrade, restore the pre-upgrade backup.
