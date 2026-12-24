# Protocol next (#743)

## `index.status` argument `inventory`

`index.status` takes a new optional argument `inventory` (boolean, default true). With
`inventory: false` Core runs no count over all jobs or all chunks of a space: the
response leaves out `done`, `spaces[].segments`, `spaces[].vector_payload_bytes`,
`retained_vector_payload_bytes` and `shrink`. A field that was not counted is absent,
never 0. With the default every field is present as before.

## Response fields that become optional

`done`, `spaces[].segments` and `spaces[].vector_payload_bytes` are optional in the
response (absent only when the request set `inventory` to false);
`retained_vector_payload_bytes` and `shrink` already were. `pending`, `running`,
`failed` and `held_auto_history` stay required: they follow the live backlog, not the
indexed history. `spaces[].retained_remove_with` is set by the same test as before
("inactive and has any vector"), read without counting.

The TUI header, which reads only the pause on every index mark, sends
`inventory: false`; the CLI, the F8 popup and Studio keep the default and their output
does not change. No table, index, trigger or setting is added.
