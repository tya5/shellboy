# Protocol next (#681)

## Shell labels on status Work items

A shell Work item returned by `status` can include `description` and
`command_excerpt`, both optional strings. They use the same sanitized and
redacted display projection as `shell.list` and are capped at 80 and 512
Unicode scalar values respectively. Each field is omitted if unavailable;
non-shell Work items omit both. Clients can display the label with the Work
item without waiting for a separate inspection request. Raw commands are
not included.
