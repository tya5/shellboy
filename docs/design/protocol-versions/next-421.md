# Protocol next (#421)

## Wait cursor families

`events.wait` takes and returns `change_cursor` (`events wait --change-cursor`).
`wait` takes and returns `settlement_cursor` (`wait --settlement-cursor`) for
`thread_settled`. The old `after` arguments and `--after` flags are not aliases.
Clients must migrate their request and response fields together.

Shell byte positions still come from `shell.read` and remain `cursor` in
`shell_output` conditions. Shell-only waits no longer echo a byte cursor at the
top level. An admission timeout can echo the supplied settlement position without
advancing it or observing any owner predicate. The existing cursor validators
refuse tokens from a different family. Event baseline/resync, settlement and
shell retention behavior are otherwise unchanged.
