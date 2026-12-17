# Protocol next (#722)

## Expected registration on layer updates

`layer.update` accepts the existing optional `registration_id` as the
registration the client last read. When present, the saved layer must still
carry it, for an enable or disable, a source edit and a source replacement
alike. `layer.remove` already carried the field; a removal whose registration
matches no saved layer is now refused too, instead of answering `unchanged`.

A mismatch, or a layer that no longer exists, fails with `operation_conflict`
and `details.reason` `expected_registration_changed`, the same shape as
`expected_hash_changed` for `config.set`: `request_may_have_been_applied` is
`false` and `details.current` is the current registration while the layer
exists. Nothing is written and no `config_changed` hint is published. The
Thread AGENTS.md layer and launch layers have no registration; naming one for
them, or on `layer.add`, is `invalid_argument`.

A request with no `registration_id` behaves as before, including the
`unchanged` answer for a removal that finds no layer. The wire shape is
unchanged (the schema is not regenerated); an older owner rejects
`registration_id` on `layer.update` as `invalid_argument`.

`shellboy layer update` gains `--registration R`.
