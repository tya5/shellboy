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
