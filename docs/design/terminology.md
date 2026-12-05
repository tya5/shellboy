# Core, owner, and client

- **Core** is the product and its program. In user-facing text, use **Core**
  when telling someone to start, stop, restart, or connect to the running process.
- **Owner** is the running Core process responsible for one data directory.
  Only that process writes the database while it owns the directory. Use
  **owner** when the distinction matters, such as in diagnostics, contracts,
  and design descriptions.
- **Client** is any process that talks to the owner, including the CLI, the
  terminal UI, or another program.
