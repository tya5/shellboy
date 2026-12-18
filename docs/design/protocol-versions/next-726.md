# Protocol next (#726)

## Typed agent failure reasons

`agent.turn.finish` accepts three more `failure_reason` values on `failed`
outcomes: `input_unsupported`, `{"agent_stopped":{"stop_reason":R}}` with R
`max_tokens`, `max_turn_requests` or `refusal`, and
`{"agent_error":{"code":N}}` with the integer JSON-RPC code of the agent's
prompt reply. The earlier values keep their string form. Unknown values,
stop reasons and fields are rejected; an omitted reason still shows the generic
message, so a handler that sends none is unchanged.

Core saves the value as `details.agent_failure_reason` of the Turn's recovery
reason and in the attempt-end notification, with a Core-authored message per
value. No retry policy, text classification or event stream changes.
