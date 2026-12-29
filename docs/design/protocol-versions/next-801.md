# Protocol next (#801)

## Settings notifications

The `thread_settings_changed` notification can include `agent_background_ended: true`
when applying a connection or working-directory change ended the agent's pending
background work. The field is absent when that effect was not observed.
