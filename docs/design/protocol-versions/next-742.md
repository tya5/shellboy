# Handler admission in status (#742)

## `status.ipc_admission.handler`

`status.ipc_admission` gains `handler: {limit, refused}`, the same shape as every
other class. `limit` is the bound of one live agent handler slot (4). `refused`
counts the refusals across all slots since the owner started, so a refusal under a
handler's own bound can be told from client load. Nothing else on the wire changes.
