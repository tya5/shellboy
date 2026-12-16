//! Monotonic samples for supplied fixture timestamps and paused Tokio clocks.

#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Samples the monotonic origin for synthetic fixture timestamps"
)]
pub(crate) fn std_now() -> std::time::Instant {
    std::time::Instant::now()
}

#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Samples the Tokio clock used by explicitly controlled test schedules"
)]
pub(crate) fn tokio_now() -> tokio::time::Instant {
    tokio::time::Instant::now()
}
