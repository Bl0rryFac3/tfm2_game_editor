//! The helper changes only the fields which still match the approved plan.
use super::{storage::*, PresetChange, PresetError};

pub(super) fn apply_changes(
    config: &mut Config,
    changes: &[PresetChange],
) -> Result<(), PresetError> {
    if !matches_fields(config, changes, false) {
        return Err(PresetError::Stale);
    }
    for change in changes {
        config.insert(change.field.config_key().to_owned(), change.after.clone());
    }
    Ok(())
}

// A game can stay open for hours after scheduling. Losing this request or its
// original restoration data means the helper must leave the files alone.
pub(super) fn check_ownership(
    paths: &Paths,
    request: &Request,
    receipt: &Receipt,
) -> Result<(), PresetError> {
    if paths.pending()?.as_ref() != Some(request) || paths.receipt()? != *receipt {
        return Err(PresetError::Stale);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::Operation;
    use super::*;
    use std::fs;

    #[test]
    fn p45_helper_rechecks_pending_owner_and_receipt_after_waiting() {
        let root =
            std::env::temp_dir().join(format!("game-editor-owner-test-{}", std::process::id()));
        let paths = Paths::new(&root);
        fs::create_dir_all(paths.pending.parent().unwrap()).unwrap();
        let receipt = Receipt::default();
        let mut job = Request {
            version: 1,
            game_pid: 101,
            helper_pid: Some(202),
            operation: Operation::Restore,
            changes: vec![],
            applying: false,
        };
        assert_eq!(
            check_ownership(&paths, &job, &receipt),
            Err(PresetError::Stale)
        );
        write_new_json(&paths.pending, &job).unwrap();
        assert_eq!(check_ownership(&paths, &job, &receipt), Ok(()));
        job.helper_pid = Some(203);
        assert_eq!(
            check_ownership(&paths, &job, &receipt),
            Err(PresetError::Stale)
        );
        job.helper_pid = Some(202);
        let changed = Receipt {
            last_error: Some(PresetError::Stale),
            ..receipt.clone()
        };
        write_new_json(&paths.receipt, &changed).unwrap();
        assert_eq!(
            check_ownership(&paths, &job, &receipt),
            Err(PresetError::Stale)
        );
        assert_eq!(paths.receipt().unwrap(), changed);
        fs::write(&paths.pending, b"{").unwrap();
        assert_eq!(
            check_ownership(&paths, &job, &receipt),
            Err(PresetError::Receipt)
        );
        fs::remove_dir_all(root).unwrap();
    }
}
