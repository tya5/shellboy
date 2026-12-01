# Protocol next (#520)

## Received asks by reply state

`message.list` accepts `reply_state`: `awaiting`, `replied`, `withdrawn`, or
`ignored`. Omission retains the open-duty query (`pending` and
`awaiting_own_ask`). Terminal selection requires a Thread or named inbox.
`withdrawn` selects the saved `cancelled` state. Returned rows carry the saved
`reply` object, including `node_id` when replied, as in `message.get`. The page
reports an explicit reply-state selection in `filters.reply_state`; its cursor
binds to the effective state as well as the direction filters.
