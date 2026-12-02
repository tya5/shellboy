# Protocol next (#540)

## Explicit configuration adoption

`config.adopt` requires `expected_hash` from `config.get.file.content_hash` and shares the configuration write receipt. It publishes live values without rewriting the file. `config.set` publishes only its explicit edits. Startup-only settings still require their consumer to restart.

`config.get` reports `field_state` by TOML dotted key alongside the existing redacted saved and effective values. `pending_in_file` distinguishes a saved difference from an adopted value, and `applies_at` identifies the capture boundary. `has_unadopted_changes` detects live differences, not changes to TOML formatting.
