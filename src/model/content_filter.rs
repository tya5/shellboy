//! Guidance for a provider filter result; not a retry policy.
pub const NEXT_ACTIONS_HINT: &str = "The provider filter stopped the response. Retry may receive a different verdict; rephrase and resume; remove relevant tool output or detach attachments with /detach. When copying existing files, shell cp or curl can copy them without having the model emit their body.";
