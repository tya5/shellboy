# Named connection action preconditions (#614)

Named `connection.test` (including agent handshake and Try) and
`credentials.clear` accept the optional `expected_hash` from `config.get`'s
`file.content_hash`, as `config.set` does. A mismatch returns
`operation_conflict` / `expected_hash_changed` before any request, agent launch,
or credential deletion. The hash observes saved configuration, not independent
changes to credential values. Omitted preconditions preserve existing behavior.
