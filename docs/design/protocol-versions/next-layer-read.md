# Configured instruction layer content (#582)

Add `layer.read` and `shellboy layer read`. This adds no tables, persisted state,
workers, or dependencies. The established control-file lane and each layer's
existing context loader own the I/O and content limits. The caller's path is
an exact declaration comparison, never a path to open. Only external owner
clients can read bodies; layer metadata alone does not grant access.

A page contains UTF-8 text, its byte offset, the whole loaded body's byte count
and SHA-256, and, when needed, a continuation with the next byte offset and the
same hash. Resubmit the same exact declaration selector with the continuation.
If the declaration or the bytes changed, restart from the first page. Page
length follows the existing IPC frame bound, with room for worst-case JSON
escaping; the loader's total limit is unchanged. There is no retained paging
snapshot or preview cap. This reports current loader output, not an earlier
Turn's preserved snapshot.
