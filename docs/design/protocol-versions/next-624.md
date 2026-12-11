# Protocol next (#624)

## Agent-reported attempt selection

`agent.turn.finish` accepts an optional `reported_selection` with `model`,
`effort`, or both. Each value is opaque nonblank text of at most 256 UTF-8
bytes without control characters. Core stores it with the exact attempt in the
existing terminal observations and returns it on that attempt's `status` row.
`attempt_model` still shows the requested model. Absence is unknown. This does
not change selection, outcome, or retry policy and is never a live update.
