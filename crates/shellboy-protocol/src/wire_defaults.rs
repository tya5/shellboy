use crate::DEFAULT_LIST_LIMIT;
pub const DEFAULT_HISTORY_EXCERPT_CHARS: u32 = 512;
pub const MAX_BODY_BYTES: u32 = 64 * 1024;
pub const DEFAULT_SEARCH_LIMIT: u32 = 10;
pub const DEFAULT_WAIT_TIMEOUT_MS: u64 = 30_000;
pub const DEFAULT_ENCODING: &str = "UTF-8";

pub fn list_limit() -> u32 {
    DEFAULT_LIST_LIMIT
}

pub fn history_excerpt_chars() -> u32 {
    DEFAULT_HISTORY_EXCERPT_CHARS
}

pub fn body_limit() -> u32 {
    MAX_BODY_BYTES
}

pub fn search_limit() -> u32 {
    DEFAULT_SEARCH_LIMIT
}

pub fn timeout_ms() -> u64 {
    DEFAULT_WAIT_TIMEOUT_MS
}

pub fn utf8() -> String {
    DEFAULT_ENCODING.to_owned()
}

pub fn window_side() -> u32 {
    20
}

pub fn is_false(value: &bool) -> bool {
    !*value
}

pub(crate) fn is_true(value: &bool) -> bool {
    *value
}
pub(crate) fn default_true() -> bool {
    true
}

pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

pub const MAX_LIST_LIMIT: u32 = 200;
