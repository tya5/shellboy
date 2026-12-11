# Protocol next (#622)

## Owner-assigned conversation rows

`events.wait.live_text` includes the reserved `reply_id` and selected
`position` for conversation attempts. `events.wait.attempt_ends` includes the
same reply ID on settlement. `conversation.observe` remains unchanged.
`history.window` can opt in with `include_placement: true` to receive the
placement fact in the same selected cut as its typed body items. Up to eight
`outstanding_operation_ids` can request exact selected input positions without
widening the body slice.
With the placement opt-in, `terminal_reply_id` requests the disposition of one
exact reply key. `placement.terminal` reports `saved` with the current selected
position (or null if no longer selected), or `not_kept` from the same committed
terminal publication as `events.wait`. If neither durable selected membership
nor a retained terminal fact is available, the field is omitted; absence is
not retirement.

See [the row contract](../protocol.md#owner-assigned-conversation-rows-622).
