# Mid-turn input for agent Turns (#730)

An agent session can take a message into its running prompt. The session
report's `capabilities` gains `mid_turn_input` (default false). With it,
`agent.turn.wait {attempt_id, input: true}` can return `{kind: "input", attempt_id,
messages: [{message_id, input}]}`: the Thread's held messages in send order,
each projected as a grant projects input. `input` defaults to false and needs
`attempt_id`; a handler sends false for the rest of an attempt after a failed
steer, so send order holds. `agent.turn.append` gains
`update: {kind: "input", message_ids}`: the handler acknowledges a send-order
prefix after giving it to the prompt. Core assigns those messages to the
running Turn (`assignment: existing_turn`, `delivery_context.reason:
mid_turn_input`) and joins them to the selected path at the next step
boundary with the native path admission. A repeated ack is accepted again; an
ack that skips a message, or one from a session without the capability, is
refused.

The connection check's `capabilities.mid_turn_input` is removed: nothing read
it, and Core never decides mid-turn input from a check. A check report that
still sends it is refused as an unknown field.

No table, column, op or claim state is added. Handlers that do not declare the
capability behave exactly as before.
