# Frame-sized saved usage groups (#484)

For attempt-based `usage.get` grouping, an omitted `limit` returns all groups
that fit in the frame from the current candidate window. The existing raw
scan caps and watermark are unchanged. An explicit `limit` still caps group
count. Follow `next_cursor` until `more` is false. Group keys can recur in
later candidate windows: combine additive facts by key, not page percentiles
or ratios. `shell-exit` keeps its existing group limit default.
