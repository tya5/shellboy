# Protocol next (#697)

## History branch-mark viewport range

`thread.branches` replaces `spans` with one `range` (`first_ordinal` and
`last_ordinal`, inclusive), checked against the `history.window` selection
`revision`. A `current` reply returns a flat `marks` array with exact anchor
IDs and ordinals, counts, and roles. A `stale` reply is unchanged. The family
listing is unchanged. If the complete reply exceeds the 8 MiB frame budget,
Core returns `input_limit` with no partial marks. The mark CLI now accepts one `--range FIRST:LAST`.
