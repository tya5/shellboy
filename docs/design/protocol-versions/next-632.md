# Protocol next (#632)

## Delegated agent session visibility

`agent.turn.finish` can report `session_started_fresh: true` for a completed
Turn that created its backend session. When the Thread already had a binding or
a prior adopted delegated attempt, Core commits one `agent_session_started_fresh`
History notice after the adopted answer, without changing its live row position.
An absent field has the prior behavior. `saved_session_load_failed` is a typed
failure reason; no adapter payload or saved session ID is exposed in the notice.
