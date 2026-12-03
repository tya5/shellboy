# Protocol next (#551)

`serve` accepts repeatable `--instructions FILE` and `--docs-source NAME=PATH`
launch inputs for the lifetime of the owner. These declarations do not modify
configuration or the persisted registries. Fresh Turn captures append launch
files between the moved legacy prefix and ordinary global layers.

Owner-wide `status` may include `launch_inputs`, with `instruction_count`
instead of instruction declarations. In every Status scope, Run rows report
`instruction_warning_count` instead of individual warnings. Saved warnings are unchanged.
`layer.list`, `layer.get`,
`docs.source.list`, and `docs.source.get` mark their launch entries with
`launch_provided: true` and `read_only: true`. Docs selection uses the same
owner IPC reads as persisted sources. Names already reserved by bundled,
persisted, or launch sources cause `operation_conflict`; live Docs mutations
cannot change or shadow a launch source.

Saved Turn metadata and instruction warnings mark actual launch captures with
`launch_provided: true`, independently of the editable layer owner label.
