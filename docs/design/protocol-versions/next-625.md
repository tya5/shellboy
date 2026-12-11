# Protocol next (#625)

## Agent check authentication label

A handshake report to `agent.check.finish` may include `auth_label` alongside
`auth`. It is optional, opaque display text (nonblank, at most 256 UTF-8 bytes,
without control characters). The existing check receipt and `connection.test`
result return it unchanged when present and omit it otherwise. It does not
change authorization or attest to the billing route of a later Turn.
