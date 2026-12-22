//! Shared graphics preset data. The game and post-exit process agree on these wire types.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresetState {
    Off,
    On,
    PendingEnable,
    PendingRestore,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Operation {
    Enable,
    Restore,
}

impl From<Operation> for PresetState {
    fn from(operation: Operation) -> Self {
        match operation {
            Operation::Enable => Self::PendingEnable,
            Operation::Restore => Self::PendingRestore,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PresetStatus {
    pub state: PresetState,
    pub changes: Vec<PresetChange>,
    pub preserved: usize,
    pub last_error: Option<PresetError>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PresetChange {
    pub field: PresetField,
    pub before: Value,
    pub after: Value,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PresetField {
    ScreenMode,
    Width,
    Height,
    FrameLimit,
    VerticalSync,
}

impl PresetField {
    #[cfg(any(windows, test))]
    pub(super) fn config_key(self) -> &'static str {
        match self {
            Self::ScreenMode => "screen_mode",
            Self::Width => "width",
            Self::Height => "height",
            Self::FrameLimit => "frame_limit",
            Self::VerticalSync => "vertical_sync",
        }
    }

    #[cfg(any(windows, test))]
    pub(super) fn accepts(self, value: &Value) -> bool {
        match self {
            Self::ScreenMode => matches!(
                value.as_str(),
                Some("Fullscreen" | "Windowed" | "Borderless")
            ),
            Self::Width | Self::Height => value
                .as_u64()
                .is_some_and(|value| (1..=32_768).contains(&value)),
            Self::FrameLimit => value.as_u64().is_some_and(|value| value <= u32::MAX as u64),
            Self::VerticalSync => value.is_boolean(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum PresetError {
    Unavailable,
    Config,
    Receipt,
    Busy,
    Stale,
    Helper,
    Failed,
}
