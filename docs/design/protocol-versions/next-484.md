# Protocol next (#484)

## Frame-sized saved usage groups

For attempt-based `usage.get` grouping, an omitted `limit` returns all groups
that fit in the frame from the current candidate window. The existing raw
scan caps and watermark are unchanged. An explicit `limit` still caps group
count. Follow `next_cursor` until `more` is false. Group keys can recur in
later candidate windows: combine additive facts by key, not page percentiles
or ratios. `shell-exit` keeps its existing group limit default.

## Mergeable paired cache sums

Each attempt-based grouped item includes `cache.paired_input_tokens` and
`cache.paired_cached_tokens`: exact unsigned decimal strings for requests with
both counts known. Sum each field across the desired groups and windows, then
divide the cached sum by the input sum. The existing `cache.ratio` is unchanged;
a zero input sum does not define a ratio. `shell-exit` items have no cache data.
