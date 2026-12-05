# Thread artifacts

An artifact is a Thread-owned record with an independent ID and Core-authored UTC creation and update timestamps. Its versions append from 1, carrying an opaque URI, title, optional MIME and UTC creation timestamp. URI and title require 1 to 2,048 and 1 to 256 UTF-8 bytes respectively; MIME is optional and at most 128 bytes. The owner rejects oversized strings and never normalizes them. Omitted update title keeps the prior title; omitted MIME saves no MIME for the new version.

The existing owner database writer owns both tables and commits them with the mutation receipt. The existing Thread change hint wakes `events.wait` clients, which reread on a matching hint or resync. There is no artifact-specific publisher, queue or worker.

`artifact.list` without `thread_id` lists the owner's artifacts, including those on archived Threads, in descending artifact creation order and ascending artifact ID. `scheme` optionally filters by the lowercase scheme of the current version. The two owner-wide indexes cover this order with and without the scheme filter. Each row includes its `thread_id` but not Thread titles or state. Activity and version updates do not move an owner's artifact in the order; pages are live, so a new artifact or an artifact that starts matching the filter before the current cursor is visible after restarting from page one. `artifact add` and `artifact update` save `artifact.current_scheme` in the version transaction (null for a schemeless URI); fork and rewind copy it with the versions.

With `thread_id`, listing keeps descending artifact update time and ascending ID. A Thread-scoped scheme read retains its live, non-archived owner check and projects `owner_title` in the same bounded read. A scoped scheme page examines at most 128 candidates plus one lookahead; an empty or short page may have a `next_cursor` that resumes after the last examined candidate. `artifact.get` returns one version when selected, or the latest metadata and a descending page of version numbers and timestamps. Paged reads default to 50 rows and allow 1 to 200. Cursors bind to their order, scope and filters.

Archive keeps artifacts. Fork and the rewind child copy the complete metadata snapshot with distinct artifact IDs in the existing Thread copy transaction; rewind does not change the original's inventory. Confirmed Thread deletion removes roots in the existing tombstone transaction, with versions removed by foreign-key cascade; canonical `thread.delete_preview` counts all roots in the selected Threads. The finite UI observation reads at most 1,025 indexed roots to report an exact count through 1,024 or an incomplete observation with a lower bound of 1,024. This does not limit artifact registration. Neither deletion nor `artifact.remove` touches referenced content. The CLI joins schemeless relative paths, and the relative folder of a `shellboy-app:` URI, to its own working directory before sending add/update, dropping `.` components lexically without resolving symlinks or changing the treatment of `..`. Registration stores the URI as given: add, update, list and get do not interpret schemes or MIME, resolve paths or check existence, and the owner never fetches, copies, previews or cleans up content.

## Content access

Core owns metadata only and does not relay artifact bytes. Registering a
`shellboy-app:` URI never starts or selects a service. A client must have
independent access to the app folder (locally or through a separately configured
endpoint). A client on the owner machine can read a local `file:` URI or absolute
path directly.
