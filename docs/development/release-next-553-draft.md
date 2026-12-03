# Next Core release: owner Docs and instructions (#553)

On startup, the owner copies legacy `docs.sources` registrations and
`extra_instructions` paths into its database. Eligible rows and their receipts
commit together. Startup never edits `config.toml`. A matching user-owned
global instruction file keeps its registration ID and takes its first legacy position.

Use `config get` or owner-wide `status` to check each move. Remove old keys
only after their move is reported. If the owner reports invalid legacy input
or a Docs budget refusal, correct that key and restart. A same-name Docs path
conflict leaves the owner registration unchanged and defers the Docs move. After a move, change
registrations with `docs source` or `layer`; editing the old key cannot restore
a removed registration. Without a running owner, Docs offers bundled guides
only.
