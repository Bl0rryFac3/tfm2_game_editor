//! In-game graphics controls. Scheduling never waits for the game to exit.
#[path = "performance_types.rs"]
mod types;
pub(super) use types::*;

#[cfg(any(windows, test))]
#[path = "performance_storage.rs"]
mod storage;

#[cfg(test)]
#[path = "performance_commit.rs"]
mod commit;
#[cfg(any(windows, test))]
#[path = "performance_recovery.rs"]
mod recovery;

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

#[cfg(not(windows))]
pub fn inspect() -> Result<PresetStatus, PresetError> {
    Err(PresetError::Unavailable)
}

#[cfg(not(windows))]
pub fn schedule(_expected: &PresetStatus) -> Result<PresetStatus, PresetError> {
    Err(PresetError::Unavailable)
}

#[cfg(windows)]
pub(super) use editor::{inspect, schedule};

#[cfg(windows)]
mod editor {
    use super::{
        recovery::*,
        storage::{windows::*, *},
        *,
    };
    use std::fs;
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{self, Command, Stdio};

    const WAIT_TIMEOUT: u32 = 258;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn process_is_same(pid: u32, expected: &Path) -> bool {
        Process::open(pid).is_some_and(|process| {
            process.wait_result(0) == WAIT_TIMEOUT && process.image().as_deref() == Some(expected)
        })
    }

    fn current_game() -> Result<PathBuf, PresetError> {
        let exe = fs::canonicalize(std::env::current_exe().map_err(|_| PresetError::Unavailable)?)
            .map_err(|_| PresetError::Unavailable)?;
        if !name_matches(&exe, GAME_EXE) {
            return Err(PresetError::Unavailable);
        }
        Ok(exe)
    }

    struct Current {
        status: PresetStatus,
        stale_receipt: Option<Receipt>,
    }

    fn current(paths: &Paths, game_exe: &Path, helper_exe: &Path) -> Result<Current, PresetError> {
        let config = paths.config()?;
        let receipt = paths.receipt()?;
        let Some(request) = paths.pending()? else {
            return Ok(Current {
                status: planned_status(&config, &receipt),
                stale_receipt: None,
            });
        };
        if process_is_same(request.game_pid, game_exe)
            || request.helper_pid.is_some_and(|pid| process_is_same(pid, helper_exe))
            // A quick restart can reach this check while the worker starts.
            || fs::metadata(&paths.pending)
                .and_then(|metadata| metadata.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age < std::time::Duration::from_secs(3))
        {
            return Ok(Current {
                status: pending_status(&request),
                stale_receipt: None,
            });
        }
        let recovered = interrupted_receipt(&config, receipt, &request);
        Ok(Current {
            status: planned_status(&config, &recovered),
            stale_receipt: Some(recovered),
        })
    }

    fn game_paths(game_exe: &Path) -> Result<(Paths, PathBuf), PresetError> {
        let game_dir = game_exe.parent().ok_or(PresetError::Unavailable)?;
        let helper = game_dir.join("mods").join("game_editor").join(HELPER_EXE);
        let helper = fs::canonicalize(helper).map_err(|_| PresetError::Helper)?;
        Ok((Paths::new(game_dir), helper))
    }

    pub fn inspect() -> Result<PresetStatus, PresetError> {
        let game = current_game()?;
        let (paths, helper) = game_paths(&game)?;
        Ok(current(&paths, &game, &helper)?.status)
    }

    pub fn schedule(expected: &PresetStatus) -> Result<PresetStatus, PresetError> {
        let game = current_game()?;
        let (paths, helper) = game_paths(&game)?;
        let actual = current(&paths, &game, &helper)?;
        let operation = match actual.status.state {
            PresetState::Off => Operation::Enable,
            PresetState::On => Operation::Restore,
            _ => return Err(PresetError::Busy),
        };
        if &actual.status != expected {
            return Err(PresetError::Stale);
        }
        if operation == Operation::Enable && actual.status.changes.is_empty() {
            return Ok(actual.status);
        }
        if let Some(recovered) = actual.stale_receipt {
            write_atomic_json(&paths.receipt, &recovered).map_err(|_| PresetError::Receipt)?;
            fs::remove_file(&paths.pending).map_err(|_| PresetError::Receipt)?;
        }
        let request = Request {
            version: VERSION,
            game_pid: process::id(),
            helper_pid: None,
            operation,
            changes: actual.status.changes,
            applying: false,
        };
        write_new_json(&paths.pending, &request).map_err(|err| {
            if err.kind() == io::ErrorKind::AlreadyExists {
                PresetError::Busy
            } else {
                PresetError::Receipt
            }
        })?;
        let spawned = Command::new(helper)
            .arg(request.game_pid.to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if spawned.is_err() {
            let _ = fs::remove_file(&paths.pending);
            return Err(PresetError::Helper);
        }
        Ok(pending_status(&request))
    }
}
