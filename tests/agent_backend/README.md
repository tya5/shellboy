# Native agent-handler witness (#612)

This is test-only. The real owner launches the integration test executable as
its configured handler in the fixture's temporary working directory. The child
reads the scenario file there and uses the repository's native IPC client with
the issued handler identity. No provider, model call or external adapter runs.

The current stack can pull and report a connection check, not a delegated Turn.
The handler refuses unexpected work rather than simulating a Turn. The scenario
file separates the saved answer from explicit Ask settlement. Extend this same
child when the implementation branch publishes the typed Turn commands:

1. Create a Thread on `fixture`, submit the first input, and match the observed
   `agent.turn.wait` claim to that exact Thread/input. Append the text chunks to
   the observed claim and finish it. Wait for ordinary settlement and read the
   exact saved assistant answer through ordinary History.
2. Submit the second case as a Thread Ask. Use the origin issued with the live
   claim to reply to the observed Ask ID; assert the saved reply and the
   separate History answer. Do not derive an origin from the handler token.
3. Submit the third case as an Ask. Finish without sending any reply or ignore
   command. Wait on the exact reply duty and check `ignored`; separately assert
   that the ordinary answer is saved, not substituted for an Ask reply.

Keep causal ordering from owner observations, use the existing test watchdog,
and shut down the owner normally. The aggregate registration belongs in
`tests/integration/main.rs` when the new-files-only boundary is lifted; no
manifest, aggregate registry, or implementation file is changed by this slice.
