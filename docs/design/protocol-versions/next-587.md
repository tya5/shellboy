# Protocol next (#587)

## Named Ask settlement

`message.ignore` takes the exact `message_id` of an open, applied Ask to a
named recipient and returns `message_id` and `at`. It saves `ignored`, releases
exact reply waits, and sends the existing outcome notice to a model sender.
It does not change the Thread recipient's Run-end policy. A refused
`message.cancel` item for a settled named Ask also reports `reply_state`.
