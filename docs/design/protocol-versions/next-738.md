# Protocol next (#738)

## Agent handler admission

`status.ipc_admission` gains `handler: {limit, refused}`. `limit` is the bound of
one live agent handler slot (4). `refused` counts refusals across all slots since
the owner started. `max_connections` now includes 4 for every live handler slot.

Every command a handler sends (it carries a `HandlerKey`) is admitted under that
slot's own bound instead of the `ordinary` or `wait` class. A token that no live
slot owns is refused at admission with `invalid_state` "Agent handler is not
current", the refusal Control already gave. When the slot's bound is full, the
refusal is the usual capacity refusal (`phase: admission`,
`request_may_have_been_applied: false`, `retry_after_ms`).
