# Protocol next (#721)

## Agent session report carries the handshake capabilities

`agent.turn.append` with `update.kind: "session"` now requires `capabilities`,
in the same shape as the connection check's handshake report. The handler sends
what the new agent process declared in its own ACP `initialize` (for example
`resume` from `loadSession`). Core records it on the Thread's handler slot and
uses `resume` to decide whether an idle slot retires at Turn end, so the
decision no longer depends on a connection check since the owner started. A
session report without `capabilities` is refused as invalid. See
[external agent backends](../external-agent-backends.md#session-continuation-and-handoff).
