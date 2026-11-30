# Protocol next (#488)

## Exact Run summaries

`run.list` takes `run_ids`: 1–200 distinct nonempty exact IDs of at most 256
bytes each. `items` contains found Run IDs, owning Thread IDs, and saved Run
states in request order. Missing Run IDs are omitted. No discovery cursor or
usage collection. `run.get` is unchanged.

Exact `thread.list(thread_ids)` rows include optional `title_fallback` when the
Thread title projection could not find display text. The title string remains
unchanged for existing clients; Running localizes the typed fallback instead
of interpreting the string.

## Exact History excerpts

`history.read` with `node_ids` accepts optional `excerpt_chars` (1–4096 Unicode
scalars). The ordinary exact observation and singular body reads are unchanged.
Available nodes can return `excerpt` and `excerpt_truncated`. The existing
1 MiB per-node source limit and a 4 MiB batch source limit apply before loading
payloads. If a budget omits an available node's text, its `excerpt` is absent and
`excerpt_truncated` is true. Unavailable nodes retain their availability and
omit both fields. The response retains the request's order and has no cursor.

## Exact Shell execution readback

`shell.list` accepts optional `execution_ids`: 1–200 distinct nonempty IDs of
at most 256 bytes each. Exact selection returns existing executions in request
order using the existing Shell item and live owner projection. Missing IDs
are omitted. Discovery filters, nondefault limits, and cursors cannot be
combined with exact selection; exact results have no continuation. Requests
without `execution_ids` keep the discovery behavior.

## Exact pending delivery counts

`message.pending` takes 1–200 distinct, nonempty `thread_ids` of at most
256 bytes each. It returns `thread_id`, `total`, and `total_exact` for each
available Thread in request order. Missing and deleted Threads are omitted.
The reader counts accepted or held messages not yet admitted to the Thread
path. It checks at most 129 saved receipts per status and Thread; when the
lookahead finds more than 128 raw receipts in either status, `total` is a
lower bound and `total_exact` is false. This does not read message previews
or count reply duties. There is no discovery cursor.

CLI: `message pending --thread THREAD [--thread THREAD ...]`.
