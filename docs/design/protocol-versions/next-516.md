# Protocol next (#516)

## Owner-wide artifact list

`artifact.list` without `thread_id` lists the owner's artifacts, optionally
filtered by the latest URI scheme. It seeks by descending artifact creation
and ascending artifact ID, independently of Thread or artifact updates. Rows
identify their owning Thread but do not add Thread titles or state. The cursor
is bound to the owner-wide order and scheme. The Thread-scoped read is unchanged.
