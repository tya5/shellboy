# Owner paths in status (#603)

The unscoped external `status` activity reply adds `data_dir` and `config_path`,
absolute display paths from the running owner. Report the configuration path the
owner selected even when its default file does not exist. No new command,
request field, storage schema, or change to scoped or memory status.
