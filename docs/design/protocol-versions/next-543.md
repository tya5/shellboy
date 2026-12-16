# Protocol next (#543)

## Index startup recovery status

`index.status` can reply before index startup recovery finishes. Its result has
an optional `recovery` field: `running` while recovery is underway, `failed`
if recovery could not complete, and absent after successful recovery. A failed
recovery prevents index claims without taking general IPC or search offline.
