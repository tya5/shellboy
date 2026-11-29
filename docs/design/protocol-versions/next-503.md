# Protocol next (#503)

## Operation epoch refusals

- `storage_limit`, `details.reason: "operation_epoch_rolled"`, and
  `details.request_may_have_been_applied: false`: this request triggered the
  roll because its reservation still did not fit after a valid reclamation
  pass. It was not applied. An explicit new attempt needs a current-epoch ID.
- `operation_expired`, `details.reason: "operation_epoch_stale"`, and
  `details.request_may_have_been_applied: true`: the request presented an ID
  that is not in the current epoch and is not eligible to proceed. This
  submission does not execute. Receipt lookup precedes the epoch check where
  replay is supported: a matching retained receipt still controls replay.
  Without a receipt, the owner cannot distinguish a never-admitted ID from a
  previously applied one whose receipt was reclaimed. If prior application is
  uncertain, inspect saved state and history before issuing a new ID; do not
  automatically retry. This reason does not identify the request that rolled
  the epoch.

A connection can mint an ID in the epoch advertised by `Welcome`, then reach
admission after another writer rolls it. The same distinction applies if a
roll occurs between pressure-pass jobs. A retry of an already refused roller
ID is stale, not a second roll. Existing replay and receipt retention are
unchanged; an expired outcome on a retained receipt is not an epoch refusal.

## 操作エポックによる拒否

- `storage_limit` / `operation_epoch_rolled` / `request_may_have_been_applied: false`:
  この要求がエポックの切り替えを起こし、未実行で拒否された。再度試すには現在の
  エポックで新しい ID を使う。
- `operation_expired` / `operation_epoch_stale` / `request_may_have_been_applied: true`:
  現在のエポックに属さない ID のため、この送信は実行されない。再送を扱う経路では
  先にレシートを照会する。レシートがなければ、過去に実行されたかは判断できない。
  結果が不明なら保存済みの状態と履歴を確認し、自動再送しない。
