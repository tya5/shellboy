# Protocol next (#597)

## Layer enabled state and snapshot membership

`layer.update` accepts `enabled: true` or `false`. A toggle by itself preserves
source, order, and registration. It is an external owner mutation. The stored
flag is scoped to the addressed layer: global or exact Thread. The reserved
Thread AGENTS.md and launch-provided global layers also accept toggles, but not
source/order changes. A saved launch toggle is inert when that launch identity
is not supplied. Disabled layers remain listed, inspectable, and readable.

Layer declarations include `enabled`. Each item in exact-Thread `layer.list`
also includes `applied`, true only if the same scoped layer identity was present
in the latest saved Turn instruction snapshot. For a registered layer this
requires the saved registration ID; older snapshots without that identity do
not establish a match. The flag does not depend on live file content. A running
or retried Turn keeps its saved snapshot; newly prepared Turns omit disabled
layers.
