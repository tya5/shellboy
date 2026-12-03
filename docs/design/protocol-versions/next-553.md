# Protocol next (#553)

## Conditional Docs source removal

`docs.source.remove` accepts an optional `expected_path`. Compare it as an
exact string against the saved registration in the deletion transaction. A
mismatch leaves the row intact and returns the current `source`, `state:
"changed"`, `removed: false`, and `written: false`. An unknown name still
returns `target_unavailable`. Omitting the guard retains removal by name.
