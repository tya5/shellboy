# Pre-prompt agent session binding

A delegated handler binds its opaque backend session with `agent.session.bind`
under its current Turn claim before sending the first prompt. Core writes the
existing Thread session field, fenced by the saved connection and reasoning
epoch. Repeating the same binding is safe; a different session cannot overwrite
it. `agent.turn.finish` no longer accepts a `backend_session` reference.
