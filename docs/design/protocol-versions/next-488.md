# Protocol next (#488)

## Exact Thread availability

`thread.list` accepts opt-in `include_availability: true` with 1–200 distinct
nonempty `thread_ids` (at most 256 bytes each), without `root` or `state`.
The `availability` array has one `{thread_id, availability}` entry per ID in
request order: `available`, `deleted` (retained tombstone), or `missing`.
The same read returns unchanged summaries for available Threads and no cursor.
Deleted or missing IDs have no summary. Requests without the option retain the
previous shape. No existing projection is removed.
