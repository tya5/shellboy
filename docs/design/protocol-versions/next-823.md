# Protocol next (#823)

## Agent session start descriptor

History read, list, and window can expose a typed `agent_session_started_fresh`
notification in node provenance. Its optional `start` is `fresh` (the first agent
session of the Thread) or `handoff` (a new session without what the agent knew
before). `start` is absent for records that did not save it. The saved `cause` is
not published. Records saved before this version get the descriptor on read; no
saved data is rewritten. Imported copies stay unnamed.

`history.window` with `items` returns an empty `items` list for such a row instead
of one `unavailable` item with reason `legacy`, because the record has no text. A
client that does not know the kind skips the row; its ordinal stays in the page.
