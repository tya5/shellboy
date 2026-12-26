# Index revert and retry (#777)

`index.shrink` requires the reviewed `requeue` policy when starting a revert,
and rejects it in all other modes. A different current policy returns
`operation_conflict` with `details.reason: expected_requeue_changed`, the current
policy in `details.current`, and `request_may_have_been_applied: false`.
`index.status` exposes `shrink.requeue_agreed`. `rebuild_in_progress` means no
requeue while the same profile has a rebuild pointer.

While paused, an unscoped `index.preview` reports `paused`, `admissions`,
`prepared_jobs`, and `effects` with the existing totals. Only saved segments
contribute size; clearing the pause does not retry failed work.
