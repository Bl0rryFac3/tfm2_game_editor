//! Resolve pending graphics requests on the editor side.
use super::{storage::*, PresetError, PresetStatus};

pub(super) fn pending_status(request: &Request) -> PresetStatus {
    PresetStatus {
        state: request.operation.into(),
        changes: request.changes.clone(),
        preserved: 0,
        last_error: None,
    }
}

pub(super) fn interrupted_receipt(config: &Config, receipt: Receipt, request: &Request) -> Receipt {
    if request.applying && matches_fields(config, &request.changes, true) {
        return completed_receipt(request);
    }
    Receipt {
        last_error: Some(PresetError::Failed),
        ..receipt
    }
}
