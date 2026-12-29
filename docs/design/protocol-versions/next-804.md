# Protocol next (#804)

## Delegated request recovery notice

A delivered `context_changed` notice can carry the `reply_recovery_wait`
subtype, with `observed_at` and a `change` containing `message_ids`, `thread_id`,
`run_id`, `turn_id` and `generation`. It is advisory, not a reply outcome.
A `turn_started` change may include `opening_notice_event_id`.
