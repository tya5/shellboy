# Protocol next (#559)

## Identify the send that started a Turn

For a Turn started by a client send, `turn_started.change` and
`events.wait` live-text entries for the Turn's attempts carry the exact
client `input_operation_id`. The saved notification's typed History
`provenance.notification` also carries this field. Draft and first sends use their submission
operation ID. If held sends are released together at Run completion, the
first receipt in delivery order supplies the ID. This is independent of
`input_through_node_id`, which still describes the selected prompt boundary.
A send that joins an already-running Turn does not change its start facts.
Owner notices and other non-send starts omit the field.

New operation admission rejects IDs longer than 1,024 UTF-8 bytes with
`invalid_argument` (`details.field: "operation_id"`). Existing receipts remain
replayable. A pre-upgrade held send whose ID exceeds the bound is still
delivered, but its Turn omits `input_operation_id`.
