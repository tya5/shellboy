# Protocol next (#517)

## Shell placement change hints

`events.wait` can return `shell_placement_changes`: up to 64
`{thread_id, execution_id, seq}` entries for successful explicit foreground
releases to background. The field is absent when empty. Hints share the
existing Thread filter and cursor, and carry no Shell state. Reread that
execution with `shell.get`. Baseline, timeout, and resync do not replay hints.
