# Protocol next (#739)

This changes the native IPC wire incompatibly: the old plain-string model entries
and the old plain `selection_refused` are refused, so the owner and every handler
change together. The number moves once, with the other `next-*.md` notes, when the
branch lands. It also changes two CLI results (below), so the CLI contract goes
from 1 to 2.

## One option type

A connection's selectable models are `capabilities.models` of the
`agent.check.finish` handshake report. Each entry is now an object
`{"value": ID, "name": NAME}` where `name` is optional: the agent's own label for
the value (for example `opus` and `Opus 5.6`). The handler omits a name that is
blank, longer than 256 bytes or holds a control character; Core never derives
one. A list holds at most 128 entries with distinct values; every string is 1 to
256 bytes without control characters. The earlier plain-string entries are not
accepted. The connection check stays the only writer, and nothing is saved over
an owner restart.

## `model list`

`ModelListResult.models` stays the list of values. A new optional `names` map
(`{value: name}`) holds only the values the agent named, and is omitted when there
is none. An HTTP connection sends none. This result is additive.

## Reported selection

`reported_selection` of `agent.turn.finish` gains `model_name`, the agent's own
name for `model` at the time it reported, valid only with `model`. It is saved
with the attempt and shown by `status` next to the model.

## Selection refused

The failure reason `selection_refused` changes from a plain string to
`{"selection_refused": {"field": "model" | "effort", "accepted": [OPTION…]}}`.
`accepted` is what the agent's live session offered for that field, in the
option form above (same bounds; omitted when the session gave no list). The plain
string `selection_refused` is no longer accepted. Core saves the reason, with all
of `accepted`, as `details.agent_failure_reason`, and its message lists as many
options as fit its bound and says how many more. `turn get` and `run get` return
the complete list. Attempt-end events and the Thread's execution image (`thread
get` with `include_execution`, and the execution change of `events.wait`) carry
the reason without `accepted`, so a long list never makes them unavailable; an
absent list there means "read the Turn".

## CLI contract 2

`run get` and `turn get` return `details.agent_failure_reason` as an object for a
refused selection, and `connection test` returns `capabilities.models` as
objects, so the contract in `src/cli.rs` and the CLI reference goes to 2. Turns
saved before the upgrade keep their old plain `selection_refused` string when read.

No table, column, op, state, timer or setting is added. `thread create` and
`thread set` still accept any model value, and `thread get` shows no name.
