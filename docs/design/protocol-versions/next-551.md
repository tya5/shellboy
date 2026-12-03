# Protocol next (#551)

`serve` accepts repeatable `--instructions FILE` and `--docs-source NAME=PATH`
launch inputs for the lifetime of the owner. These declarations do not modify
configuration or the persisted registries. Fresh Turn captures append launch
files after persisted global layers and before project instructions.

Owner-wide `status` may include `launch_inputs`. `layer.list`, `layer.get`,
`docs.source.list`, and `docs.source.get` mark their launch entries with
`launch_provided: true` and `read_only: true`. Docs selection uses the same
owner IPC reads as persisted sources. Names already reserved by bundled,
persisted, or launch sources cause `operation_conflict`; live Docs mutations
cannot change or shadow a launch source.
