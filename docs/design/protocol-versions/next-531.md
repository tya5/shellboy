# Protocol next (#531)

## ACP editor note

`thread.acp_editor` takes `thread_id` and an optional `registration_id`. The
operation itself selects the fixed ACP editor note: there is no text or path
argument. Omit the registration ID on Open; the owner returns an opaque ID
and replaces any previous ACP note registration on that Thread. Send that ID
on Close; `removed` reports whether it still matched that exact Thread. An
old Close never removes a replacement registration. Authenticated model-shell
origins cannot register or close notes; this is a same-user owner-client hook,
not authentication of the ACP executable.

Fresh Turns capture the note after AGENTS.md while registered, including Turns
started outside the editor. Closing an editor does not revoke permissions or
change a prepared Turn. A Thread deletion removes its registration in the same
transaction. The Thread-scoped store holds one ACP editor registration per
Thread; it uses the existing database owner and no worker or queue of its own.
