# Protocol next (#553)

## Owner Docs source registry

`docs.source.list` now enumerates the running owner's database registry and no
longer returns `content_hash`. Remove `expected_hash` from `docs.source.add`
and `docs.source.remove` requests; these strict requests reject that retired
field. Add takes `name` and an absolute `path`; remove takes `name`. Use the
owner's operation receipt, not a TOML hash, to recover an ambiguous write.

Use `docs.source.get` (`name`) for one registration and `docs.source.update`
(`name`, absolute `path`) to change its root. Both return `source`; update
also returns `written`. These operations do not edit `config.toml`.

`config.get` and owner-wide activity status can report `docs_source_move`
with `key`, `config_path`, and `state`. `moved_remove_from_config` means the
legacy registrations were copied; `changed_after_move` means later edits
were not applied. Manage registrations with `docs.source.*` instead.

The registry admits a total of 1,048,576 bytes, charging each UTF-8 name and
path plus four bytes per registration. Over-budget add/update returns
`input_limit` with `actual_bytes` and `limit_bytes`. A legacy registry that
cannot fit is not imported; startup reports `not_applied_over_budget` with
`limit_bytes`. Reduce `docs.sources` in the selected file and restart. When
legacy entries are invalid, the owner instead reports
`not_applied_invalid_legacy` and can retry after correction and restart. When
the entire file exceeds the config inspection size limit, `config.get`
returns its normal `input_limit` with the notice in `error.details`.

## Owner instruction layers

`config.set` refuses `extra_instructions`; use `layer` commands. `config.get`
no longer lists it as a setting and, with owner-wide activity status, may
report `extra_instructions_move` using the same typed diagnostic as Docs.
`layer.list` displays moved paths as editable global registrations, not
read-only `static` declarations. A matching user-owned global file keeps its
registration ID and takes its first legacy position rather than appearing twice.

Startup imports eligible Docs and instruction rows and their receipts in one
owner database transaction. Invalid legacy input, a Docs budget refusal, or a
same-name/different-path Docs conflict (`not_applied_conflict`)
adds neither rows nor a receipt for that key; the other eligible key can still
move. Existing receipts prevent replay. Startup does not edit `config.toml`.
