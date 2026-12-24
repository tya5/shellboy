# Protocol next (#745)

## Agent context occupancy

`agent.turn.finish` gains an optional `context` `{used, size}` (`ContextOccupancy`, both
non-negative integers, tokens as the agent reported them in its latest ACP
`usage_update`). A handler sends one pair per finish, on any outcome, and omits it when the
agent reported none; Core then keeps the stored pair. The finish digest includes it, so a
replay with a changed pair conflicts.

Core stores the pair in the `thread.backend_session` envelope next to the native session
(`{definition, session, context?}`), written only while the envelope still holds the Turn's
own session under its definition, so a session that was reset or replaced during the Turn
keeps no pair of the older Turn, and a new session starts without one. No migration: an
older binary reads the envelope and ignores the new field.

`thread.get` returns `agent_context` `{used, size}` beside `context_usage` for a Thread whose
connection is an agent and whose stored session belongs to the connection's current
definition; it is absent otherwise. For an agent connection `effective_auto_compact_at`,
`effective_auto_compact_target_percent` and `effective_summary_max_chars` are absent from
`thread.get` and from the `thread.set` result. `thread.set` refuses `auto_compact_at`,
`auto_compact_target_percent` and `summary_max_chars` (a clear included) with
`invalid_argument` when the connection in effect after the call is an agent; the saved
values stay for a change back to a direct model.
