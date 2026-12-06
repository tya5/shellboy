# Preview-bound Thread prune (#598)

`thread.prune` requires an explicit Thread and either `dry_run: true` or an
opaque `preview_marker`. `before_node_id` is optional. The read-only preview
returns exact original IDs and logical payload bytes, the time span, separately
reported summary/spill and protected/shared effects, and the marker. External
owner confirmation fails with `preview_stale` if the qualified plan changed.

This is an incompatible CLI contract change: the unguarded mutating invocation
and formerly documented candidate fields are removed. Advance the CLI contract
number at landing separately from numbering the native IPC change. The storage change is an index-only migration for reverse replacement
registrations. No new queue or GC worker.
