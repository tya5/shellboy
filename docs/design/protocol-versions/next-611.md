# Protocol next (#611)

## Saved working directory on history nodes

`history.list`, `history.window`, and `history.read` return a node-level `cwd` when its producing Turn recorded its effective Thread working directory at start. Later Thread changes do not change this value. The field is absent when no value was recorded, including pre-migration Turns and nodes without a producing Turn. This does not track shell directory changes or resolve paths in Core.

The recorded cwd also supplies execution for these Turns. Legacy Turns still execute with the current Thread cwd and omit the node field. History list continuation retains the first row that does not fit; an oversized cursorless window returns `input_limit` so the caller can request a smaller window. No recorded path is truncated.

Single-node History read may shorten the requested text page to fit the response, without changing cwd or other fixed fields. Its continuation advances only over admitted text. If even the fixed fields and required continuation cannot fit, it returns `input_limit`.
