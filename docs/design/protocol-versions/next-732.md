# Protocol next (#732)

## Thread list roots

`thread.list` accepts an optional `roots: true` (omitted when false, so existing
operation fingerprints are unchanged). It lists only the rows that head their
subtree inside the request's `archived` selection: a row whose parent is absent,
deleted, or outside the selection. It is refused with `parent`, `count_only` and
`thread_ids` (`invalid_argument`). Order, cursor, other filters and row fields
are unchanged, and the result's `filters` echoes `roots: true`; a cursor issued with `roots` is `cursor_expired` on a read
without it, and the reverse. Roots are read through the bounded candidate window (at most 200 examined rows per
page), so a page may be short or empty with a `next_cursor`. Details: [thread organization](../thread-organization.md).

Requests are strict, so a client sends `roots` only to an owner of this
protocol; no capability name is added (the CLI and owner ship together, as for
the earlier `thread.list` arguments). No table, state, worker or migration.
