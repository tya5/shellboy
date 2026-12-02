# State policy follow-ups (#534)

The [standing state policy](state-policy.md) replaces the earlier classification. Its table maps each [inventory](state-policy-inventory-534.md) row to one storage and activation boundary, with the reason and the current exceptions. This file records follow-ups, not changes users can rely on today.

- **Who changes it?** Keep administrator-managed policies in TOML, growing command-managed resources in their database, and other owners' inputs outside Core settings. Keep secrets in the separate credentials file or process environment. A cache or index is not authoritative state.
- **What would break if it changed midway?** Load runtime machinery settings when its consumer starts, copy defaults at creation, capture work inputs for a new Run or Turn, and expose saved records at commit. Static TOML instruction references and dynamic SQLite layers both apply to the next fresh Turn, without rewriting an already prepared Turn.

### Readback and proposals, not shipped changes

The adopted readback should show **saved value**, **effective value**, and **when the saved value applies**. Today the owner config API shows the file and loaded values, and write results indicate live application or restart. That is not a general per-setting report and does not describe each Run or Turn's captured input. No new readback fields are introduced by these docs.

- **(a) [#540](https://github.com/tya5/shellboy/issues/540).** Propose an explicit unadopted-file indication and one explicit adoption action. Today `config get` only observes, and a later accepted `config set` can adopt prior live differences.
- **(b) [#541](https://github.com/tya5/shellboy/issues/541).** Propose taking a separate embedding copy at startup so conversations can adopt changes from the next Run. No live embedding swap or automatic reindex is implied.
- **(c) [#542](https://github.com/tya5/shellboy/issues/542).** Propose removing the global compaction fallback if unused; otherwise align its activation with the next-Run boundary. The global fallback is still startup-only today.

The user approved all three behavior changes as separate follow-ups; they are not implemented here. This update changes no code, settings, watcher, migration, storage location, or protocol.
