# Protocol next (#778)

## Definitions turned off by a refused Thread delete

`thread.delete` and `thread.delete_set` still stop scheduled executions before
rechecking deletion. A refusal after the disabling transaction reports the
counts in its message and adds `details.disabled_schedules` only when this
request turned off an enabled definition. The object has an exact `total` and
`items` with at most the first 100 definitions in schedule ID order. Each item
has `thread_id`, `schedule_id`, and `kind` (`time` or `service`). A larger `total`
means the list is incomplete; inspect `schedule list` and `service list` for
the current definitions. The report records what the
request changed, not a fresh listing: already-disabled definitions are omitted,
and an included one-shot may have retired by the time the refusal arrives.
A replay of the saved refusal returns the same report. Core does not restore
definitions or redo the delete on restart. If interrupted before saving the
refusal, the receipt can remain uncertain. A storage read failure during drain
returns the report without attempting another write; that report is not saved
and cannot be replayed. For an uncertain receipt, inspect `schedule list` and
`service list` for the current state.
