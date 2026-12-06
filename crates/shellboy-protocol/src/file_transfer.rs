//! Stateless pages of an owner-readable regular file.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// Base64 expands each three bytes to four. Reserve room for the JSON envelope,
// identity, numeric offsets and the bounded request identifier.
pub const MAX_FILE_PAGE_BYTES: usize = (crate::wire_defaults::MAX_FRAME_BYTES - 8192) / 4 * 3;

crate::record!(
    #[serde(deny_unknown_fields)]
    FileIdentity {
        volume: String,
        file: String,
        size: u64,
        modified_at: String,
    }
);

crate::record!(
    #[serde(deny_unknown_fields)]
    FileReadArgs {
        path: String,
        #[serde(default)] offset: u64,
        #[serde(default)] expected: Option<FileIdentity>,
    }
);

crate::record!(FilePage {
    identity: FileIdentity,
    kind: FileKind,
    bytes_base64: String,
    next_offset: Option<u64>,
});

crate::states!(FileKind { Regular => "regular" });
