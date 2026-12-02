//! Local input paths only: no filesystem access, canonicalization, or wire policy.
pub(crate) use shellboy_protocol::input_path::{relative_to, utf8};

/// Maximum entries observed by a registered-folder walk.
pub(crate) const FOLDER_WALK_MAX_DEPTH: usize = 64;
pub(crate) const FOLDER_WALK_MAX_ENTRIES: usize = 100_000;
