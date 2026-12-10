# Protocol next (#620)

`agent.turn.finish` accepts an optional `failure_reason` on `failed` outcomes:
`not_signed_in`, `selection_refused`, `agent_exited`, or `refused`. Unknown
values are rejected. Omit the field if the handler cannot classify the failure.

Core settles the attempt as before and includes the classified reason in the
existing attempt-end notification and recovery readback. The recovery message
is authored by Core, not the handler. No retry policy or event stream changes.
