# Protocol next (#522)

## History message identity is independent of reply state

`history.read`, `history.list` and `history.window` retain the received ask's
`node_id` as its message ID and `provenance.message.expect_reply: true`,
including after a reply in another Thread. Message provenance no longer emits
`reply_state` or `reply_node_id`; use `message.get` with that ID for those
facts. Existing `reply_to` provenance is unchanged.
