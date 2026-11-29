# Development status

## Current main

Current main: `7caacad31d2553d0dd41f41e8ac8af09faba69c1`, IPC 58, owner
database migration 78. It includes #448 and the #487 test-only fix. The v0.18.0
source candidate is this exact SHA. See the [effective specification](../design/effective-spec.md)
and the [release readiness table](../validation/acceptance.md#core-v0180-release-readiness).

- **Terminal and owner:** #311 landed. The TUI attaches to the selected owner or
  starts a detached one on confirmed absence. Quitting the TUI does not stop the
  owner. Relaunch restores the saved draft and view; losing the owner does not
  silently reconnect or resend. Wait cancellation does not stop the target.
- **History and view state:** #459 landed typed display truncation and omission.
  #450 items 6/8 landed byte-accounted inactive Thread views and exact clipboard
  target retention. If a draft save's anchor expires, the draft can still be
  saved while the previous view position is preserved. #483 and #486 landed
  test-only replacements or removals, not changes to those behaviors.
- **Docs, artifacts, and commands:** #479 landed owner configuration operations
  for Docs sources. #467 landed search/read fingerprints. #457 landed universal
  acceptance of the global operation ID flag, artifact MIME inheritance and
  page limits, and typed refusal of Thread self-waits. The #421 guide changes
  landed; the Unit 1 cursor rename is not part of this checkpoint.

## Restart point

Start from published `origin/main` and use [#463](https://github.com/tya5/shellboy/issues/463)
for release decisions. Preserve the [exact-SHA hosted results and outstanding
acceptance checks](../validation/acceptance.md#core-v0180-release-readiness).
#476 is not a v0.18.0 gate. #481 item 4 was withdrawn, not landed. Do not treat
branch CI, a scripted PTY, or a synthetic viewport as release acceptance.

Earlier checkpoints and branches are in the [development history](status-history.md).
