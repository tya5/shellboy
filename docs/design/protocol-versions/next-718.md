# Protocol next (#718)

## Managed draft attachments by ID

`UiAttachment.path` (draft snapshots in `draft.save`, `draft.get`,
`draft.submit` and `message.get` edit sources) is optional. Present, it is a
client-named file, opened as before. Absent, `id` names Core's managed file (a
`draft.image` commit `id` or a saved managed attachment ID), and `draft.submit`
resolves it for the target Thread. Unknown and other-Thread IDs are refused
with `invalid_argument`; a removed managed file with `target_unavailable`.
Edit sources return managed attachments without `path`, with an optional
display-only `name` (the managed file's name). A client no longer submits
Core's managed file by path. See
[Managed draft attachments by ID](../protocol.md#managed-draft-attachments-by-id-718).
