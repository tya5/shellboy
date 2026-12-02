use super::*;

states!(AttachmentKind { Image => "image", File => "file" });
args!(ArtifactAddArgs { thread_id: String, uri: String, title: String, #[serde(default)] mime: Option<String> });
args!(ArtifactUpdateArgs { artifact_id: String, uri: String, #[serde(default)] title: Option<String>, #[serde(default)] mime: Option<String> });
args!(ArtifactRemoveArgs {
    artifact_id: String
});
args!(ArtifactListArgs { #[serde(default)] thread_id: Option<String>, #[serde(default)] scheme: Option<String>, #[serde(default)] cursor: Option<String>, #[serde(default="list_limit")] limit: u32 });
args!(ArtifactGetArgs { artifact_id: String, #[serde(default)] version: Option<i64>, #[serde(default)] cursor: Option<String>, #[serde(default)] limit: Option<u32> });
args!(ArtifactReadArgs { thread_id: String, artifact_id: String, version: i64, #[serde(default, skip_serializing_if = "Option::is_none")] path: Option<String> });
args!(AttachmentReloadArgs { thread_id: String });
args!(AttachmentListArgs { #[serde(default, skip_serializing_if = "Option::is_none")] attachment_ids: Option<Vec<String>>, #[serde(default)] thread_id: Option<String>, #[serde(default = "list_limit")] limit: u32, #[serde(default)] cursor: Option<String> });
args!(AttachmentAddArgs { #[serde(default)] thread_id: Option<String>, paths: Vec<String>, kind: AttachmentKind });
args!(AttachmentRemoveArgs { #[serde(default)] thread_id: Option<String>, attachment_id: String });
