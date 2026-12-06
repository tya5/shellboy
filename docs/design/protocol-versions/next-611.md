# Protocol next (#611)

## Saved working directory on history nodes

`history.list`, `history.window`, and `history.read` return a node-level `cwd` for an adopted answer whose request recorded its effective Thread working directory. Later changes do not affect the answer. Older answers and other nodes omit the field. Core does not track shell `cd` or resolve relative paths.

Execution still reads the current Thread cwd at each request boundary. History list continuation retains the first row that does not fit; an oversized cursorless window returns `input_limit` so the caller can request a smaller window. No recorded path is truncated.

Single-node History read may shorten the requested text page to fit the response, without changing cwd or other fixed fields. Its continuation advances only over admitted text. If even the fixed fields and required continuation cannot fit, it returns `input_limit`.
