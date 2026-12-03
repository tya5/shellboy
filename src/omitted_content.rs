//! Provider-independent description of content omitted from a request.
use serde::Serialize;

pub use shellboy_protocol::attachment_reply::OmissionReason;
#[derive(Clone, Debug, Serialize)]
pub struct OmittedContent<R> {
    pub reason: OmissionReason,
    #[serde(rename = "ref")]
    pub reference: R,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    pub retained: bool,
    pub read: &'static str,
}
