# Shellboy Core v0.30.0

Changes since the [v0.29.0 tag][previous], through Core main [`df291db`][source].

## 日本語

### 外部エージェントのスレッド

- エージェントのターン実行中に届いたメッセージは、ハンドラーがセッションの報告で `mid_turn_input` を申告している場合に限り、そのターンに参加します。申告がなければ、従来どおり保留して、ターンの終了後に次のターンへ送信順にまとめて渡します。
- 申告はセッションを開いたプロセス自身の報告だけで判断します。接続テストや、エージェントの種類で判断することはありません。
- ハンドラーは `agent.turn.wait` に `attempt_id` と `input: true` を指定して、保留中のメッセージを送信順に受け取ります。その時点で履歴に参加させられる先頭の連続した範囲だけが返ります。実行中のプロンプトに渡したあと、`agent.turn.append` の `{kind: input, message_ids}` で、渡した範囲を送信順の先頭から確認応答します。同じ確認応答の再送は受け付けます。メッセージを飛ばした確認応答と、申告のないセッションからの確認応答は拒否します。
- 確認応答されたメッセージは、そのターンに `existing_turn` として割り当てられ、`delivery_context.reason` は `mid_turn_input` になります。次のステップの境目で履歴に入ります。開いている返答テキストは先に閉じ、実行中のツールのステップは、結果が確定するまでメッセージを待たせます（呼び出しと結果は分かれません）。開いている返答は ID を保ったまま、メッセージの後ろに移ります。
- 確認応答の前にターンが終了または取り消された場合、メッセージは保留のままで、次のターンで使われます。確認応答の後、履歴に入る前にターンが中断された場合は、次のターンに持ち越します。ハンドラーが確認応答の前に止まった場合、メッセージは失われず、重複して渡されることがあります。
- 実行中のターンのハンドラーが待機している間にメッセージが送信されたとき、またはセッションの報告が届いたときは、待機が起きて保留中のメッセージを読み直します。待機を始めた後にセッションの報告が届いた場合も、すぐに提示されます。
- 接続テストの報告 `capabilities` から `mid_turn_input` を削除しました。この項目を含む報告は、未知の項目として拒否されます。

### ネイティブ IPC

IPC は **131 から 132** になりました。セッションの報告の `capabilities` に `mid_turn_input`（既定は偽）が加わり、`agent.turn.wait` に `input`（既定は偽。`attempt_id` が必要）、`agent.turn.append` に `kind: input` の更新が加わりました。接続テストの `capabilities` からは `mid_turn_input` がなくなりました。テーブル、列、操作、請求の状態は増えません。申告のないハンドラーの動作は変わりません。

### エージェントガイド

外部エージェントのスレッドで、実行中のターンにメッセージが届く場合の説明を更新しました。接続が実行中のプロンプトへ渡せるときは、メッセージはターンの途中で届いてステップの間に参加します。そうでなければ、従来どおり次のターンの入力になります。

### 更新する前に

`shellboy shutdown --data-dir DIR` で旧オーナーを停止し、終了を確認してから、データディレクトリ全体と別の場所にある設定をバックアップしてください。ネイティブ IPC は **131 から 132** に変わります。オーナー DB スキーマは **105** のままで、移行はありません。オーナーと CLI は一緒に更新し、ネイティブクライアントは IPC **132** 対応のビルドにそろえてください。CLI 契約は **1** のままです。外部エージェントのハンドラーは、接続テストの報告から `mid_turn_input` を除いてください。ダウングレードには更新前のバックアップを使用してください。

## English

### External agent Threads

- A message that arrives while an agent Turn runs joins that Turn only when the handler declared `mid_turn_input` in its session report. Without the declaration the message is held as before and goes to one next Turn, in send order, after the Turn ends.
- Core reads only the report of the process that opened the session. It never decides from a connection check or from the kind of agent.
- A handler calls `agent.turn.wait` with `attempt_id` and `input: true` and receives the held messages in send order: the leading run that can join the History now. After giving them to the running prompt, it acknowledges them with `agent.turn.append` `{kind: input, message_ids}`, a send-order prefix of what was offered. A repeated acknowledgement is accepted again. An acknowledgement that skips a message, or one from a session without the declaration, is refused.
- Acknowledged messages are assigned to the Turn as `existing_turn` with `delivery_context.reason` `mid_turn_input`, and join the History at the next step boundary: open reply text closes first, and an open tool step keeps them until its results settle (a call and its result are never split). The open reply keeps its ID and moves after the message.
- If the Turn finishes or is cancelled before the acknowledgement, the message stays held and starts the next Turn. If it is interrupted after the acknowledgement and before the message reaches the History, the message is carried into the next Turn. If the handler stops before acknowledging, no message is lost; one may be delivered twice.
- A parked handler wait on a running Turn wakes and reads the held messages again when a message is sent or the session report arrives, so a report that arrives after the wait started takes effect at once.
- The connection check's `capabilities` no longer has `mid_turn_input`. A report that still sends it is refused as an unknown field.

### Native IPC

IPC moves from **131 to 132**. The session report's `capabilities` gains `mid_turn_input` (default false), `agent.turn.wait` gains `input` (default false; needs `attempt_id`), and `agent.turn.append` gains a `kind: input` update. The connection check's `capabilities` no longer carries `mid_turn_input`. No table, column, operation or claim state is added. Handlers that do not declare the capability behave as before.

### Agent Guide

The description of a message that arrives during an external agent Turn is updated. When the connection can steer a running prompt, the message reaches the agent during the Turn and joins it between its steps; otherwise it becomes the next Turn's input as before.

### Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it exited, and back up the entire data directory and any separately located configuration. Native IPC moves from **131 to 132**. The owner DB schema stays at **105** and there is no migration. Update the owner and CLI together and use native clients built for IPC **132**. The CLI contract remains **1**. An external agent handler must stop sending `mid_turn_input` in its connection check report. To downgrade, restore the pre-upgrade backup.

## Verification / 検証

[Hosted checks][checks] passed on the source cut: quality including release dependency license generation, the native shards on Ubuntu, Windows, and macOS, and macOS database observation. This does not qualify a different release commit. Release archives must contain `LICENSE` and `THIRD-PARTY-NOTICES.html`; generate notices from the locked release checkout.

ソース時点の[ホスト検証][checks]では、依存ライセンスの生成を含む品質チェック、Ubuntu・Windows・macOS の各シャード、macOS の DB 観測が通過しました。別のリリースコミットにはこの結果を流用できません。配布アーカイブには `LICENSE` と、ロック済みのリリースソースから生成した `THIRD-PARTY-NOTICES.html` を同梱します。

[previous]: https://github.com/tya5/shellboy/tree/v0.29.0
[source]: https://github.com/tya5/shellboy/tree/df291db700ddb4b47dd58b08a4023dc1471e0bd7
[checks]: https://github.com/tya5/shellboy/actions/runs/50459474649
