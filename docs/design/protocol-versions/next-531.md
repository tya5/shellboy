# Protocol next (#531)

## Thread component instructions

`thread.layer` takes an exact `thread_id`, opaque `component_id` and either
`text` (register) or `registration_id` (remove). Registration accepts nonempty
text of at most 4096 UTF-8 bytes and returns an opaque registration ID. One
Thread holds up to eight component registrations. The same component key
replaces its registration on that Thread; removal succeeds only when the
Thread, component key and registration ID all match. A stale remove cannot
remove a replacement. The component key is a namespace under same-user local
trust, not a separately authenticated principal. Model-shell origins cannot
invoke the operation. User and global layers are not addressable here.

Fresh Turns capture component text after AGENTS.md in component ID order.
Removing a note does not revoke permissions or change a prepared Turn. A Thread
deletion removes its component declarations in the same transaction. No new
worker or queue is used.
