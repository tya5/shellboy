# Protocol next (#665)

## Run-owned shell launch from a Turn

`shell.start` accepts `{command}` and requires the CLI authority of a live Turn
(the caller's origin names that Turn, and the Turn is still the Run's current
one). The owner runs the command with its configured shell in the Thread's
working directory with closed stdin. The execution is always background and
belongs to the Turn's Run: it uses the existing shell lifecycle and completion
delivery, including Run stop, and its end opens the next Turn of that Run. Any
other caller is refused. The result is
`{status: "running", execution_id, background: true}`.

`shellboy shell start -- COMMAND...` joins the words after `--` with single
spaces into `command`.
