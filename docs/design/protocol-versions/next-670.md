# Protocol next (#670)

## Delegated Turn message holds

The existing `held_by` value can report `{"kind":"agent_turn_end"}` while a
message waits for an active delegated Turn to end. Its receipt uses the
existing `context.hold_reason` value `agent_turn_end`. Unknown hold reasons
retain the existing `unknown` projection. No new field or stream is added.
