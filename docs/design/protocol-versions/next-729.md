# Protocol next (#729)

## Delegated tool call display facts

`history.window` items of kind `tool_call` gain an optional `display` object
with optional `description` and `argument_excerpt`. Core fills it only for calls
saved in a delegated (external agent) step (`assistant_response` with
`delegated_step: true`), when it builds the item from the saved arguments, so
Turns saved before this change get it too. `description` is the call's
`description` argument bounded like a native shell description (80 characters,
plain text on one line). `argument_excerpt` is the first non-blank of `command`,
`file_path`, `pattern`, `url` and `query`, bounded like a native shell link's
`command_excerpt` (80 characters, control characters as spaces). The extraction
is the one `history.read --display` uses. `display` is absent when the
arguments do not parse or name none of these; each field is absent on its own.

Native tool calls are unchanged: their row text stays on the node's execution
links. Tool results never carry `display` or their output; read a result with
`history.read` on its `tool_result` node by `call_id`.
