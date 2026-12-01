# Protocol next (#518)

## Shell wait outcomes

For `shell_ended`, `wait` supplements the existing condition snapshot with
`output_tail` (the bounded `ShellOutput` read) or `output_tail_unavailable`
(`output_expired` or `wait_budget_exhausted`) on a match. When the snapshot
observes a still-live target it carries `notice: "wait ended, target still
running"` with the `execution_id`. Status, matches and reason are unchanged.
