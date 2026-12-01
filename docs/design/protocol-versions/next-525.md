# Batch attachment registration (#525)

`attachment.add` takes a nonempty `paths` array instead of `path`; the supplied
`kind` applies to every path. The CLI exposes repeated `--path` and still accepts
one `--path` or `attach PATH`. The whole batch is registered as one source or no
references are registered. If an observed file exceeds the existing per-file
limit, the operation returns `input_limit` with `actual_bytes` and `limit_bytes`.
Draft send and send-time omission are unchanged.
The result schema describes the existing array of attachment records.
