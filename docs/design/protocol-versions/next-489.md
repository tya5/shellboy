# Protocol next (#489)

## Filtered Thread list creation order

`thread.list` accepts creation order with discovery filters, and `awaiting`
combines with search, tags, and directory. `awaiting` always uses creation
order and reports it in `filters.order`. Restart old Awaiting lists without a
cursor; their Thread-ID cursors expire. Existing non-Awaiting updated order
is unchanged. Continue sparse pages until `next_cursor` is absent.
