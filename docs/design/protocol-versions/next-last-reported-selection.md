# Last reported selection on the Thread execution image (#763)

`ThreadExecution` (the `execution` of `thread.get` with `include_execution`, and
`execution_change: current` of `events.wait` with `execution_thread_id`) gains an
optional `last_reported_selection` (`ReportedSelection`: `model`, `model_name`,
`effort`). It is the report of the Thread's newest conversation attempt that has
ended (completed, failed, incomplete or cancelled), read from that attempt's saved
row when the image is made; nothing new is saved. It is absent when that attempt
reported none (an HTTP connection, an agent that sent no report, a failure before
the agent ran); an older report is never shown behind it. A running attempt does
not count, so the field keeps the last model that ran while another attempt runs.
Summary attempts do not count.

Every commit that ends a conversation attempt publishes the Thread's execution, so
an armed reader receives the new value; admission publishes nothing, because it
does not change the value. The encoded image limit grows by the largest report
to 9856 bytes. The CLI does not read the image; its contract and `status` (with its
per-attempt `reported_selection`) do not change.
