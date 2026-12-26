# Protocol next (#773)

## Refusal reasons for a stopping or non-serve owner

Two refusals gain `details.reason`, an optional fact on an existing error; the code
(`invalid_state`) and the message are unchanged and no error code is added.

- `owner_shutting_down`: the owner refuses the operation because it is stopping. Core
  makes it in one place (`ApiError::stopped_owner`), for admission, the request
  entry, the operations that check the stop before they save, and an operation,
  observation or search the stop cuts while it runs (each keeps its own message).
- `not_a_serve_owner`: `owner.shutdown` reached an owner that has no serve loop to stop.

An operation's own `invalid_state` carries neither. A client treats a reason it does
not know, or no reason, as no reason. An older client ignores the field.
