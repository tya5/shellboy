# Protocol next (#583)

## Version skew and owner status

A version-skewed IPC Hello receives a framed `{"error": ApiError}` instead of
`Welcome`. The connection closes without dispatch. The refusal carries both
protocol numbers, the older side, and matching-build guidance. Exact matching
remains mandatory; there is no compatibility window.

Both status result variants now require `owner_version` and `protocol_version`.
The new protocol number keeps clients from accepting owners that can omit these
fields. The public schema describes the Hello reply and both result variants.
