# Saved recovery-wait descriptor (#805)

History read, list, and window can expose a typed `reply_recovery_wait`
notification in node provenance. It has only `kind` and `thread_id` (the asked
Thread). Its time is the node's `created_at`. Preexisting notices without a
saved descriptor stay unnamed; there is no backfill.
