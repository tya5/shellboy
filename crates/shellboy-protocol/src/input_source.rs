use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, schemars::JsonSchema,
)]
pub enum InputSource {
    Human,
    Parent,
    SelfModel,
    OtherModel,
    Revisit,
    #[default]
    Unknown,
}
