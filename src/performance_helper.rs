//! Post-exit executable. The game DLL never compiles the blocking wait.
#[path = "performance_types.rs"]
mod types;
pub(super) use types::*;

#[cfg(any(windows, test))]
#[path = "performance_storage.rs"]
mod storage;

#[path = "performance_commit.rs"]
mod commit;
#[cfg(test)]
#[path = "performance_recovery.rs"]
mod recovery;

#[cfg(windows)]
pub(super) use helper::run_helper;

#[cfg(windows)]
mod helper {
    use super::{
        commit::{apply_changes, check_ownership},
        storage::{windows::*, *},
        *,
    };
    use std::{ffi::OsStr, fs, process};

    const WAIT_OBJECT_0: u32 = 0;
    const INFINITE: u32 = 0xffff_ffff;

    pub fn run_helper() -> Result<(), PresetError> {
        let mut args = std::env::args_os().skip(1);
        let pid = args
            .next()
            .and_then(|arg| arg.to_str().and_then(|arg| arg.parse::<u32>().ok()))
            .filter(|pid| *pid != 0)
            .ok_or(PresetError::Helper)?;
        if args.next().is_some() {
            return Err(PresetError::Helper);
        }
        let self_exe = fs::canonicalize(std::env::current_exe().map_err(|_| PresetError::Helper)?)
            .map_err(|_| PresetError::Helper)?;
        let editor_dir = self_exe.parent().ok_or(PresetError::Helper)?;
        let mods_dir = editor_dir.parent().ok_or(PresetError::Helper)?;
        if !name_matches(&self_exe, HELPER_EXE)
            || !name_matches(editor_dir, "game_editor")
            || !name_matches(mods_dir, "mods")
        {
            return Err(PresetError::Helper);
        }
        let root = mods_dir.parent().ok_or(PresetError::Helper)?;
        let game_exe =
            fs::canonicalize(root.join(OsStr::new(GAME_EXE))).map_err(|_| PresetError::Helper)?;
        let paths = Paths::new(root);
        let mut request = paths
            .pending()?
            .filter(|request| request.game_pid == pid && request.helper_pid.is_none())
            .ok_or(PresetError::Helper)?;
        request.helper_pid = Some(process::id());
        write_atomic_json(&paths.pending, &request).map_err(|_| PresetError::Receipt)?;
        let receipt = paths.receipt()?;
        let mut applied = false;
        let outcome = (|| {
            let game = Process::open(pid).ok_or(PresetError::Helper)?;
            if game.image().as_deref() != Some(&game_exe)
                || game.wait_result(INFINITE) != WAIT_OBJECT_0
            {
                return Err(PresetError::Helper);
            }
            check_ownership(&paths, &request, &receipt)?;
            let mut config = paths.config()?;
            let fresh = planned_status(&config, &receipt);
            let expected_state = match request.operation {
                Operation::Enable => PresetState::Off,
                Operation::Restore => PresetState::On,
            };
            if fresh.state != expected_state || fresh.changes != request.changes {
                return Err(PresetError::Stale);
            }
            apply_changes(&mut config, &request.changes)?;
            request.applying = true;
            write_atomic_json(&paths.pending, &request).map_err(|_| PresetError::Receipt)?;
            if !request.changes.is_empty() {
                write_atomic_json(&paths.config, &config).map_err(|_| PresetError::Failed)?;
            }
            applied = true;
            Ok(())
        })();

        // This also covers an early failure before the wait completed.
        // Never consume a replacement job or overwrite a newer receipt.
        check_ownership(&paths, &request, &receipt)?;
        let receipt = if applied {
            completed_receipt(&request)
        } else {
            Receipt {
                last_error: outcome.err(),
                ..receipt
            }
        };
        write_atomic_json(&paths.receipt, &receipt).map_err(|_| PresetError::Receipt)?;
        fs::remove_file(&paths.pending).map_err(|_| PresetError::Receipt)?;
        receipt.last_error.map_or(Ok(()), Err)
    }
}
