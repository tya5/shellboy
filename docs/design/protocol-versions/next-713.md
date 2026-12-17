# Protocol next (#713)

- `agent.turn.finish` takes an optional `background_pending` boolean
  (default `false`). `true` means the agent still has background work that
  can start a cycle of its own after this Turn; Core keeps the Run live while
  it is reported.
- New `agent.background.report {handler, pending}` reports a change of pending
  background work while no Turn is claimed. Result:
  `{"kind":"recorded","pending":BOOL}`.
- New `agent.turn.start {handler}` asks for a Turn in the live Run for a cycle
  the agent started on its own. Result `{"kind":"started","run_id","turn_id"}`
  or `{"kind":"refused","reason"}` with reason `turn_active`,
  `recovery_wait`, `stopping` or `no_live_run`. A repeated operation ID
  returns the saved answer.
- An `agent.turn.wait` Turn grant has `trigger`: `input` for an ordinary Turn,
  `agent` for a Turn opened by `agent.turn.start`. An `agent` grant is not
  prompted.
- A process origin from `agent.process.issue` is owned by the Thread's handler
  slot. Calls with it are attributed to the slot's live claim (Run and Turn);
  with no live claim but a live Run, read-only commands are admitted and
  others are refused with `invalid_state`.
- A Turn opened by `agent.turn.start` never enters `recovery_wait`; on failure
  it settles `failed`.
  See [agent-started Turns](../external-agent-backends.md#agent-started-turns-713).
