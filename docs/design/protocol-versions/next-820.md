# Protocol next (#820)

## Calls external agents run now

`events.wait` takes `include_calls` (default false). The reply then carries
`open_calls`: one `{thread_id, attempt_id, calls, omitted?}` per asked Thread
with a running call, and `open_calls_incomplete: true` when a Thread did not fit.
A call is `{id, name, display?, received_at}`; `display` has the type and the
text of the saved call's `display` ([131](131.md)). A label can be seen before
its call is saved, and also when that save then fails. The list is complete for the
asked Threads at `change_cursor`, also on `baseline`, `timeout` and
`resync_required`. It is absent when not asked for and on a page with
`more: true`. A change of the list alone answers with `status: "text"`. Without
the flag, replies do not change. There is no storage change. Contract:
[calls external agents run now](../protocol.md#calls-external-agents-run-now-on-eventswait-820).
