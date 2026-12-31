# Protocol next (#813)

## Human question relations

History message provenance has a new optional `reply_action` (`accept` or
`decline`) on a typed answer to a question to `human`. The question can carry
`expect_reply` and `answer_schema`; its answer can carry `reply_to`. Consumers
must accept this relation on assistant question rows as well as on user rows.
`history.export` does not change. There is no storage change.
