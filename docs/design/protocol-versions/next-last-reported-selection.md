# Last reported selection on thread.get (#763)

`thread.get` (both forms) gains an optional `last_reported_selection`
(`ReportedSelection`: `model`, `model_name`, `effort`) beside `agent_context`. It is
the report of the Thread's newest conversation attempt that has ended (completed,
failed, incomplete or cancelled), read from that attempt's saved row in the same
read; nothing new is saved. It is absent when that attempt reported none (an HTTP
connection, an agent that sent no report, a failure before the agent ran); an older
report is never shown behind it. A running attempt does not count, so the field
keeps the last model that ran while another attempt runs. Summary attempts do not
count. A saved report that does not decode fails the read.

Every commit that ends a conversation attempt is an ordinary Thread change, so a
client that rereads `thread.get` on Thread change hints receives the new value.
The execution image does not change. The CLI contract and `status` (with its
per-attempt `reported_selection`) do not change.
