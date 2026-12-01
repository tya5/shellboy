# Protocol next (#529)

## Page direct children

`thread.list` accepts optional `parent` (`shellboy thread list --parent THREAD_ID`).
It restricts discovery to direct children of a non-deleted Thread, keeping existing
archive modes and creation order. A missing parent returns `thread_not_found`. A cursor cannot be
reused with a different parent or without the parent filter. Each item carries `has_children`
(boolean): whether it has a non-deleted direct child visible under the request's
archived filter.

With `parent`, `order: updated` and `cwd` are not supported (`invalid_argument`).
