# Protocol next (#504)

## Configured connection name limit

Configured connection names now use the existing credential-operation limit of
256 UTF-8 bytes, measured on the decoded name. An oversized name is rejected
when loading the file or applying `config.set`. The edit returns
`config_invalid` with `details.written: false`. Existing oversized keys must be
renamed explicitly; there is no automatic rewrite of configuration or saved
history. See [configured connection names](../protocol.md#configured-connection-names-504).
