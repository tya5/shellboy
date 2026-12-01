# Protocol next (#531)

`layer.add`, `layer.list`, `layer.get`, `layer.update`, and `layer.remove` manage
SQLite declarations. Omit `thread_id` for global scope; supply it for exact-Thread
scope. Deleting a Thread deletes its declarations. The default owner namespace is
`user`. Owner and ID address a declaration within the selected scope; namespaces
are not separately authenticated principals. A removal with a registration ID
matches only that registration. `changed_by` records model origins.

Both scopes support absolute file paths or nonempty inline text (4096 UTF-8 bytes).
Files are bounded to 8192 bytes when observed. In each dynamic scope, declarations
are sorted by numeric order, then ID and owner. `layer.list` shows effective order,
including read-only configured files and, on a Thread, AGENTS.md. Read `items`
and pass `next_cursor` back with the same scope to continue. Only the current
page is resolved. `extra_instructions`
remains a config list, adopted live through `config set`, not a layer command target.

A newly prepared Turn captures the Core preamble, configured files, dynamic global
layers, AGENTS.md, then exact-Thread layers. Prepared Turns reuse their captured head.
Project instructions (AGENTS.md) take precedence over component notes, which describe
what is available and do not set policy.
