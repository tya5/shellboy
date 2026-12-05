# Protocol next (#586)

Breaking wire change: the former protocol rejects the new field on the closed
`draft.submit` request. Assign main + 1 at composition so the native handshake
refuses version skew before byte transfer; there is no compatibility decoder.

Native `draft.submit` accepts optional `external_send` for a new attachment
message to an existing Thread. It carries `sender_label`, `max_model_requests`,
and `resume_recovery`; absent `external_send` keeps the owner composer's
behavior. No model Origin is allowed on native draft transfer or submit.

See [External CLI attachment send](../protocol.md#external-cli-attachment-send-586).
