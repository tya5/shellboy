# Protocol next (#721)

## Agent session report carries the process's own handshake facts

`agent.turn.append` with `update.kind: "session"` now requires `capabilities`,
a session-capabilities object with only `load_session`: what the new agent
process declared as `agentCapabilities.loadSession` in its own ACP
`initialize`. It carries no model-list or `cwd_change` fields; those stay
connection-check facts in the check report's `Capabilities`, and nothing is
sent as a placeholder for them. Core records it on the Thread's handler slot
and uses `load_session` to decide whether an idle slot retires at Turn end, so
the decision no longer depends on a connection check since the owner started.
A session report without `capabilities`, or with any other field in it, is
refused as invalid. See
[external agent backends](../external-agent-backends.md#session-continuation-and-handoff).
