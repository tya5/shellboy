# Protocol next (#573)

## Native draft file transfer

`draft.image` begin adds optional `kind` (`image` by default) and `filename`
(required only for `file`). A file commit adds `kind: file` alongside `id` and
`path`; absent `kind` means `image` for both direct results and saved receipts. File uploads use the same limits, receipts and managed
store; original bytes and the file's name survive into ordinary file delivery.
