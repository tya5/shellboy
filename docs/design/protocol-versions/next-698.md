# Protocol next (#698)

- `events.outputs_image` adds a writer-fenced `outputs.window` baseline and
  opt-in `events.wait.outputs_thread_ids` for exact Threads.
- A covered `changes[].outputs` unit carries committed artifact and saved
  attachment upserts and tombstones, including any newly visible boundary
  row. Attachment deselection is an upsert, not a tombstone. Retention may
  report loss when its bounded lookup cannot prove every key.
- On loss or resync, keep the last view while fetching one bounded Outputs
  window. No list or detail request is needed to apply a covered unit.

The shared request envelope caps `operation_id` at 1,024 UTF-8 bytes. A
pre-dispatch rejection of a longer ID omits the reply ID; the one-request IPC
connection correlates the typed error.

- A truncated nonempty `outputs.window` section supplies its list verb's next
  cursor so an explicit More read starts after the shown prefix. No list cursor
  is emitted in change events.
