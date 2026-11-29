# Protocol next (#490)

## Thread list creation order

Discovery requests to `thread.list` that omit `order` now use creation order:
newest first, unknown creation times last, with descending Thread IDs for ties.
Activity changes do not move rows in this order. Explicit `order: updated`
still selects updated order outside Awaiting lists. Awaiting still always uses
creation order.

The default now uses the creation-order cursor scope. An updated-order cursor
cannot continue an omitted-order request under the new default: restart without
that cursor, or explicitly request `order: updated` to continue an otherwise
matching updated-order listing.

Exact-ID reads (`thread_ids`) still do not sort or page; they preserve the
requested ID order. Omit `order` or use the new default (`created`). Explicit
`order: updated` is now rejected as a non-default order for exact-ID reads.
