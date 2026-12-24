//! Exact request-content markers; status alone never qualifies a replacement.
use crate::{config::Api, model::ModelError};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Rejection {
    Content,
    Policy,
}

pub(crate) fn classify(api: Api, error: &ModelError) -> Option<Rejection> {
    if error.kind == "provider_policy" {
        return Some(Rejection::Policy);
    }
    let code = error.provider_code.as_deref();
    match api {
        // https://platform.openai.com/docs/api-reference/responses/object
        Api::Responses => match code {
            Some(
                "image_content_policy_violation"
                | "content_policy_violation"
                | "bio_policy"
                | "misalignment_policy_violation",
            ) => Some(Rejection::Policy),
            Some(
                "invalid_image"
                | "invalid_image_format"
                | "invalid_base64_image"
                | "invalid_image_url"
                | "image_too_large"
                | "image_too_small"
                | "image_parse_error"
                | "invalid_image_mode"
                | "image_file_too_large"
                | "unsupported_image_media_type"
                | "empty_image_file"
                | "failed_to_download_image"
                | "image_file_not_found",
            ) if matches!(error.status, None | Some(400 | 413 | 422)) => Some(Rejection::Content),
            _ => None,
        },
        // https://docs.anthropic.com/en/api/errors
        Api::AnthropicMessages
            if error.status == Some(413)
                && error.provider_type == crate::model::ProviderErrorType::RequestTooLarge =>
        {
            Some(Rejection::Content)
        }
        // https://platform.openai.com/docs/api-reference/chat/object
        // content_filter is a finish_reason, not a request-content error code.
        Api::ChatCompletions | Api::AnthropicMessages => None,
    }
}
