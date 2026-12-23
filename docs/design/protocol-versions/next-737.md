# Protocol next (#737)

## Usage-limit failure reason

`agent.turn.finish` with outcome `failed` accepts one more `failure_reason`:
`{"usage_limit":{"resets_at":N}}`, where `resets_at` is optional and is the reset
the agent reported as data, in Unix seconds UTC. The handler sends it when the
agent's own error says its plan or quota limit ended the prompt; it never takes
the reset from message text. The earlier values keep their form. Unknown fields
in the new value are rejected.

Core saves it as `details.agent_failure_reason` like the other reasons. When
`resets_at` is later than Core's clock at the write (and its year is at most
9999), Core also saves `details.usage_limit` with the same fields as an HTTP
usage limit (`kind: usage_limit_reached`, `resets_at`, `resets_at_utc`), so the
Turn's recovery wait is the saved fact of #321 and is resumed once at the
reset by the same owner path under `recovery.auto_retry_usage_limit`. A reset
that is not ahead of the clock saves only the reason, and the message names the
time and says a retry can work now; an omitted or invalid reset saves only the
reason and says the reset is not known. Nothing is armed in either case and a
person retries. The recovery hint promises a resume exactly when the scheduler
would resume the Turn from the saved reason (waiting in recovery, the setting on,
a reset newer than the one the Turn consumed); HTTP and agent failures share that
one function, it runs again when a resume consumes the reset and the Turn stays
in recovery, and a wake Turn, which settles failed, is never promised a resume.

**Behaviour change for release notes:** agent Threads stopped by their plan limit
now resume by themselves once, at the reset the agent reported, because
`recovery.auto_retry_usage_limit` defaults to on. Before, they stayed in recovery
until a person ran `run retry`. Set the option to false to keep recovery manual.

No table, column, op, state, timer or setting is added.
