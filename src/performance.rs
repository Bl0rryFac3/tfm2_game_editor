//! Low-End applies the game's own persisted graphics options after the game exits.
//! The stable career API does not expose live graphics configuration.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresetState {
    Off,
    On,
    PendingEnable,
    PendingRestore,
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
    pub fn label_key(self) -> &'static str {
        match self {
            Self::ScreenMode => "perf_screen_mode",
            Self::Width => "perf_width",
            Self::Height => "perf_height",
            Self::FrameLimit => "perf_frame_limit",
            Self::VerticalSync => "perf_vsync",
        }
    }

    #[cfg(any(windows, test))]
    fn config_key(self) -> &'static str {
        match self {
            Self::ScreenMode => "screen_mode",
            Self::Width => "width",
            Self::Height => "height",
            Self::FrameLimit => "frame_limit",
            Self::VerticalSync => "vertical_sync",
        }
    }

    #[cfg(any(windows, test))]
    fn accepts(self, value: &Value) -> bool {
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

impl PresetError {
    pub fn message_key(self) -> &'static str {
        match self {
            Self::Unavailable => "perf_unavailable",
            Self::Config => "perf_config_error",
            Self::Receipt => "perf_receipt_error",
            Self::Busy => "perf_busy",
            Self::Stale => "perf_stale",
            Self::Helper => "perf_helper_error",
            Self::Failed => "perf_failed",
        }
    }
}

#[cfg(any(windows, test))]
#[path = "performance_storage.rs"]
mod storage;

#[cfg(windows)]
pub fn inspect() -> Result<PresetStatus, PresetError> {
    storage::inspect()
}

#[cfg(not(windows))]
pub fn inspect() -> Result<PresetStatus, PresetError> {
    Err(PresetError::Unavailable)
}

#[cfg(windows)]
pub fn schedule(expected: &PresetStatus) -> Result<PresetStatus, PresetError> {
    storage::schedule(expected)
}

#[cfg(not(windows))]
pub fn schedule(_expected: &PresetStatus) -> Result<PresetStatus, PresetError> {
    Err(PresetError::Unavailable)
}

#[cfg(windows)]
pub use storage::run_helper;
