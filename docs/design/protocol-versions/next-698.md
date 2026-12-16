# Protocol next (#698)

- `events.outputs_image` adds a writer-fenced `outputs.window` baseline and
  opt-in `events.wait.outputs_thread_ids` for exact Threads.
- A covered `changes[].outputs` unit carries committed artifact and saved
  attachment upserts and tombstones, including any newly visible boundary
  row. Attachment deselection is an upsert, not a tombstone. Retention may
  report loss when its bounded lookup cannot prove every key.
- On loss or resync, keep the last view while fetching one bounded Outputs
  window. No list or detail request is needed to apply a covered unit.
