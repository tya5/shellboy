# Protocol next (#691)

## History branch-mark spans

`thread.branches` replaces the `node_ids` mark mode with `spans`, inclusive
ordinal ranges checked against the supplied `history.window` selection
`revision`. A `current` reply gives every mark per span; unmarked spans have
empty arrays. A `stale` reply gives the current revision and no spans. The
family listing is unchanged. The CLI mark mode is now `--revision N --span
FIRST:LAST` (repeat `--span` for each visible row).
