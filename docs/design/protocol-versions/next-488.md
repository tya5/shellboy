# Protocol next (#488)

## Exact Turn summaries

`turn.list` accepts 1–200 distinct `turn_ids` of at most 256 bytes each. It
returns existing Turns in request order with saved Turn, Run and Thread IDs,
state, optional end message ID and optional typed recovery error. Recovery
JSON is limited to 16 KiB per Turn and 64 KiB across the request; a row whose
error is omitted by the budget reports `recovery_limited`. There is no
cursor or usage read. `turn.get` is unchanged.
