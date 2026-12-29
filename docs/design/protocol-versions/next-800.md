# Protocol next (#800)

## Agent startup failures

`agent.turn.finish` with `outcome: "failed"` can carry a new value in its
existing `failure_reason` field: `{"start_failed":{"step":S,"cause":C}}`.
It means that this Turn's prompt was not given to the agent. The step is one of
`program`, `handshake`, `new_session`, `load_session`, `option`, or `prompt`.
Use `prompt` only if the staged prompt is known to be wholly unsent.

The cause is exactly one of:

- `{"os_error":{}}` or `{"os_error":{"code":N}}` for an OS error.
- `{"exited":{}}`, `{"exited":{"code":N}}`, or `{"exited":{"signal":N}}`
  when the agent ended on its own, never when cleanup caused the exit.
- `"closed"` for a closed pipe when the exit is not known.
- `{"agent_error":{"code":N}}` for an integer JSON-RPC error code.
- `"invalid_reply"`, `"unsupported_version"`, or `"invalid_setup"`.

Do not include agent text, paths, arguments, or environment values. Keep
`selection_refused` for a value the session does not offer and retain known
`not_signed_in` or `usage_limit` reasons. Core's process or session-bind
refusals and failed cleanup are not reported through `start_failed`.
`session_resume_failed` remains readable for saved reasons; handlers now use
`start_failed` with `load_session` for new load failures. Core keeps the typed
reason and writes the recovery message. The reason does not establish whether
the old process is gone and does not trigger a retry.
