# Protocol next (#611)

## Saved working directory on history nodes

`history.list`, `history.window`, and `history.read` return a node-level `cwd` when its producing Turn recorded its effective Thread working directory at start. Later Thread changes do not change this value. The field is absent when no value was recorded, including pre-migration Turns and nodes without a producing Turn. This does not track shell directory changes or resolve paths in Core.
