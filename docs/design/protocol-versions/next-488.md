# Protocol next (#488)

## Exact active Shell selection by Run

`shell.list(active_run_ids)` accepts 1–200 distinct nonempty Run IDs of at
most 256 bytes each, without discovery filters, a cursor, or a nondefault
limit. It returns at most one active Shell per Run, in Run request order,
with bounded command text and its last saved output time. Starting, running,
and stopping Shells qualify. Earliest saved start wins, unknown starts sort
last, and execution ID breaks ties, as in the existing first-Shell view.

Each Run examines at most 129 active candidates. If it has more than 128,
its ID appears in `limited_run_ids` and no Shell is guessed for that Run.
Other Runs still get their own complete selection. Runs without an active
Shell have no item and are not marked limited. No discovery cursor is issued.
The `execution_ids` and `active_run_ids` selectors are mutually exclusive.
Discovery requires omitting both.

## Running wait targets

`ShellWait` no longer carries `target_thread_id`. The client's typed wait
condition identifies the target. Running uses exact owner batches to resolve
it and retains the base row if a target is absent or a read is refused.
Exact Shell reads now include the last saved output timestamp when known.

## Watch detail composition

`thread.list` no longer accepts `include_detail` or returns the bundled `detail`
field. Watch composes exact Thread availability and titles, active Shell by Run,
pending delivery counts, Turn recovery and answer identity, and History excerpts.
The detail calls are independent reads, not a single snapshot. Discovery and
row-only refresh are unchanged.
