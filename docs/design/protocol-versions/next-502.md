# Protocol next (#502)

## Grouped usage seeks the requested period

`usage.get` hour, day, Thread, and model reads seek the requested period. A
cursor issued before this change is rejected with `cursor_expired`; start the
read again without it. Continue with the same filters and cursor until `more`
is false. One group can still span multiple pages. The 31-day maximum is
removed for grouped periods; page and group limits are unchanged.

Attempt groups no longer return `excluded_time_count` or `outside_period_count`:
they do not examine unrelated history to count it. Summary usage no longer
returns `unknown_time_compaction_records`; summaries without usable first-request
times cannot be assigned to a period. `shell-exit` retains its existing cursor
and counters. Ungrouped and exact-attempt reads are unchanged.
