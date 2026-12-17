# Protocol next (#715)

- An `agent.turn.wait` Turn grant's `instructions` is now a string or null,
  rendered by Core from the Turn's captured instruction head with the model
  input renderer: the captured Core preamble, then extra layers, the project
  `AGENTS.md`, and component layers in model order (file-backed layers carry
  the `Working instructions from "PATH" …` header), then the optional handoff
  line, joined by blank lines. Empty parts are skipped.
- The former `instructions.head` and `instructions.handoff_line` object fields
  are removed. Handlers pass the text through; they no longer join layers.
  See [external agent backends](../external-agent-backends.md).
