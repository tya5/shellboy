# Protocol next (#572)

## Saved attachment IDs in History

The opt-in `history.window` item projection emits `kind: "attachment"` with
`item_identity` and `attachment_id` for an admitted canonical saved attachment
reference. Item coordinates, ordering, and existing admission and frame budgets
remain unchanged. Malformed references and opaque legacy attachment items are
not promoted. History does not check availability or include paths or bytes.
Call the existing exact `attachment.list` with the same Thread, one attachment
ID, limit one and no cursor for current metadata.
