# Shellboy Core v0.24.0

Changes since Core v0.23.0, through main commit [`39022f9`][source].

## Match the CLI contract before dispatch (#592)

Programs can run `shellboy protocol cli-contract` to get the local executable's
CLI contract number as one decimal integer and a newline, without contacting an
owner. This release starts at **1**. Pass `--require-cli-contract 1` on each
invocation that depends on that contract. A different number is refused before
dispatch, with `invalid_argument` and both contract numbers. Commands without the
flag behave as before. The CLI contract is separate from the native IPC version;
matching one does not waive the other. See the [CLI reference][cli].

## Settle named Asks and work from a terminal agent (#587, #590)

`message ignore --message MESSAGE_ID` settles one open, applied Ask to a named
recipient without sending an answer. It releases exact-ID reply waits and
notifies a model sender. It does not change Thread-recipient Ask settlement;
a sender withdrawing an Ask still uses `message cancel`.

The bundled [external terminal agent guide][external] and `shellboy/external-agent-skill`
Docs entry explain how to read a named inbox, read the complete Ask, and send or
settle a reply from an existing terminal session. The guide also bundles optional
POSIX and PowerShell Stop hooks for Claude Code. Enable one only after checking
that no other Stop hook can continue the session; neither hook watches for new
mail or launches an agent.

## Send files and find saved attachments (#571, #572, #573, #586)

- `message send` can include files and text in one submission. Repeat
  `--attach-file PATH` with ordinary text input, or use `--stdin-json` for a
  single text-and-attachments envelope. The selected owner applies its existing
  attachment limits; an incomplete transfer does not submit a partial message.
- The native draft transfer accepts named files and preserves original PNG,
  JPEG, GIF, and WebP bytes for images. Opt-in typed History items now expose
  saved attachment IDs without reading attachment content.

## Read configured instructions, not arbitrary paths (#582)

Use `layer list` or `layer get` to identify a configured file-backed instruction
layer, then `layer read` with its scope, ID, and `--expected-path`. The selected
owner verifies the declaration and serves bounded pages; the CLI streams the
contents without adding a newline. This does not grant arbitrary file access.

## Preview exact Thread deletion and open artifact content directly (#588, #589)

- `thread delete-set --preview THREAD_ID...` previews a literal set of Thread IDs.
  Use the returned marker and the same IDs with `--confirm` to delete that set.
  The command neither resolves ID prefixes nor expands descendants.
- Core removes `artifact.read` and its CLI binding. Artifact registration,
  metadata, version history, list filtering, and removal remain available.
  Consumers must reach the registered content independently; registration does
  not make bytes available from the owner.

## Recover interrupted work without probing idle Threads (#593)

Startup finds the same interrupted work from pending Runs, Turns, recovery
candidates, saved capture headers, and Waits instead of probing every Thread
or scanning the event table for headers. Recovery and settlement are unchanged.
The schema upgrade builds a partial index for saved capture headers; it may take
longer than a normal restart on a large database. SQLite `quick_check` after an
unclean stop is unchanged.

## Other changes

- Native IPC refuses mismatched builds before dispatch and reports both versions,
  which side is older, and how to pair matching builds. `status` identifies the
  running owner build and IPC version; `--version` reports the local executable
  (#583).
- Asks can carry a typed answer schema, and the terminal UI can open a reply form
  for the saved question. Replies and intentional declines use the existing
  reply duty (#579, #580).
- Adding, updating, or removing a saved Docs source now publishes the existing
  configuration change hint so owner clients can refresh their views (#581).
- `storage status` reports rotated diagnostic logs, recognized maintenance
  scratch, and unfinished endpoint publications. Explicit cleanup commands
  remove the corresponding leftovers; reporting alone deletes nothing.
- Windows shell stopping can confirm Job cleanup without a numeric root exit
  code. Managed draft attachments also show a display path suitable for the
  Windows terminal UI.

## Upgrade

Stop the old owner with `shellboy shutdown --data-dir DIR`, confirm it has
exited, and back up the entire data directory and any separately located
configuration before starting the new owner. Update native clients and the
owner together: v0.24.0 uses native IPC **95**, compared with **85** in v0.23.0.
The independent CLI contract starts at **1**.

The owner database moves from schema **86** to **87**. On startup,
[`0087_interruption_capture_headers.sql`][migration] creates the index for
saved interruption capture headers. Do not open an upgraded directory with an
older Core. To roll back, stop the new owner and restore the pre-upgrade data
and configuration backups before starting the older build.

## Verification

[Hosted CI run 47516142208][source-ci] passed on `39022f9` (Ubuntu, Windows, and
both macOS shards). It verifies that source cut, not the release candidate or
published archives. See the [release readiness table][acceptance] for remaining
installation, upgrade, rollback, and physical-host checks.

[source]: https://github.com/tya5/shellboy/commit/39022f986699074ee870a94d9f9a4f30de595b46
[source-ci]: https://github.com/tya5/shellboy/actions/runs/47516142208
[cli]: https://github.com/tya5/shellboy/blob/39022f986699074ee870a94d9f9a4f30de595b46/docs/guides/cli-reference.md
[external]: https://github.com/tya5/shellboy/blob/39022f986699074ee870a94d9f9a4f30de595b46/docs/guides/external-agent.md
[migration]: https://github.com/tya5/shellboy/blob/39022f986699074ee870a94d9f9a4f30de595b46/migrations/0087_interruption_capture_headers.sql
[acceptance]: validation/acceptance.md#core-v0240-release-readiness
