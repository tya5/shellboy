# Protocol next (#622)

## Owner-assigned conversation rows

`events.wait.live_text` includes the reserved `reply_id` and selected
`position` for conversation attempts. `events.wait.attempt_ends` includes the
same reply ID on settlement. `conversation.observe` exposes the current live
placement and bounded selected input placements without a second stream.
See [the row contract](../protocol.md#owner-assigned-conversation-rows-622).
