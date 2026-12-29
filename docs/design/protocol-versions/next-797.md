# Protocol next (#797)

## Accepted answers cannot be withdrawn

`message.cancel` returns the per-item outcome `already_answered` for a queued
accepted answer. The answer stays; send a correction instead.
