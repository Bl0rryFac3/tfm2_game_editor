use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{PresetChange, PresetError, PresetField, PresetState, PresetStatus};

const VERSION: u32 = 1;
const MAX_JSON_BYTES: u64 = 64 * 1024;
const FIELDS: [PresetField; 5] = [
    PresetField::ScreenMode,
    PresetField::Width,
    PresetField::Height,
    PresetField::FrameLimit,
    PresetField::VerticalSync,
];

type Config = Map<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Receipt {
    version: u32,
    active: Vec<PresetChange>,
    last_error: Option<PresetError>,
}

impl Default for Receipt {
    fn default() -> Self {
        Self {
            version: VERSION,
            active: Vec::new(),
            last_error: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Request {
    version: u32,
    game_pid: u32,
    helper_pid: Option<u32>,
    operation: Operation,
    changes: Vec<PresetChange>,
    applying: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Operation {
    Enable,
    Restore,
}

struct Paths {
    config: PathBuf,
    receipt: PathBuf,
    pending: PathBuf,
}

impl Paths {
    fn new(game_dir: &Path) -> Self {
        let dir = game_dir.join("config").join("game");
        Self {
            config: dir.join("base.json"),
            receipt: dir.join("game-editor-low-end.json"),
            pending: dir.join("game-editor-low-end.pending.json"),
        }
    }

    fn config(&self) -> Result<Config, PresetError> {
        let config: Config = read_json(&self.config).map_err(|_| PresetError::Config)?;
        check_config(&config)?;
        Ok(config)
    }

    fn receipt(&self) -> Result<Receipt, PresetError> {
        let receipt: Receipt = match read_json(&self.receipt) {
            Ok(receipt) => receipt,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Receipt::default()),
            Err(_) => return Err(PresetError::Receipt),
        };
        if receipt.version != VERSION || !valid_changes(&receipt.active) {
            return Err(PresetError::Receipt);
        }
        Ok(receipt)
    }

    fn pending(&self) -> Result<Option<Request>, PresetError> {
        let request: Request = match read_json(&self.pending) {
            Ok(request) => request,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(PresetError::Receipt),
        };
        if request.version != VERSION || request.game_pid == 0 || !valid_changes(&request.changes) {
            return Err(PresetError::Receipt);
        }
        Ok(Some(request))
    }
}

fn check_config(config: &Config) -> Result<(), PresetError> {
    if config
        .get("frame_limit_config_version")
        .and_then(Value::as_u64)
        != Some(1)
        || FIELDS.iter().any(|field| {
            !config
                .get(field.config_key())
                .is_some_and(|value| field.accepts(value))
        })
    {
        return Err(PresetError::Config);
    }
    Ok(())
}

fn valid_changes(changes: &[PresetChange]) -> bool {
    changes.len() <= FIELDS.len()
        && changes.iter().enumerate().all(|(index, change)| {
            !changes[..index]
                .iter()
                .any(|earlier| earlier.field == change.field)
                && change.field.accepts(&change.before)
                && change.field.accepts(&change.after)
                && change.before != change.after
        })
}

fn enable_changes(config: &Config) -> Vec<PresetChange> {
    let mut changes = Vec::new();
    let mut add = |field: PresetField, after: Value| {
        let before = &config[field.config_key()];
        if before != &after {
            changes.push(PresetChange {
                field,
                before: before.clone(),
                after,
            });
        }
    };
    let width = config["width"].as_u64().expect("validated width");
    let height = config["height"].as_u64().expect("validated height");
    if width >= 1280 && height >= 720 {
        add(PresetField::ScreenMode, Value::from("Windowed"));
        add(PresetField::Width, Value::from(1280));
        add(PresetField::Height, Value::from(720));
    }
    let cap = config["frame_limit"]
        .as_u64()
        .expect("validated frame limit");
    if cap == 0 || cap > 30 {
        add(PresetField::FrameLimit, Value::from(30));
        add(PresetField::VerticalSync, Value::from(false));
    }
    changes
}

fn restore_changes(config: &Config, active: &[PresetChange]) -> (Vec<PresetChange>, usize) {
    let changes: Vec<_> = active
        .iter()
        .filter(|change| config.get(change.field.config_key()) == Some(&change.after))
        .map(|change| PresetChange {
            field: change.field,
            before: change.after.clone(),
            after: change.before.clone(),
        })
        .collect();
    let preserved = active.len() - changes.len();
    (changes, preserved)
}

fn matches_fields(config: &Config, changes: &[PresetChange], use_after: bool) -> bool {
    changes.iter().all(|change| {
        let expected = if use_after {
            &change.after
        } else {
            &change.before
        };
        config.get(change.field.config_key()) == Some(expected)
    })
}

fn planned_status(config: &Config, receipt: &Receipt) -> PresetStatus {
    if receipt.active.is_empty() {
        PresetStatus {
            state: PresetState::Off,
            changes: enable_changes(config),
            preserved: 0,
            last_error: receipt.last_error,
        }
    } else {
        let (changes, preserved) = restore_changes(config, &receipt.active);
        PresetStatus {
            state: PresetState::On,
            changes,
            preserved,
            last_error: receipt.last_error,
        }
    }
}

fn pending_status(request: &Request) -> PresetStatus {
    PresetStatus {
        state: match request.operation {
            Operation::Enable => PresetState::PendingEnable,
            Operation::Restore => PresetState::PendingRestore,
        },
        changes: request.changes.clone(),
        preserved: 0,
        last_error: None,
    }
}

fn completed_receipt(request: &Request) -> Receipt {
    Receipt {
        active: match request.operation {
            Operation::Enable => request.changes.clone(),
            Operation::Restore => Vec::new(),
        },
        ..Receipt::default()
    }
}

fn interrupted_receipt(config: &Config, receipt: Receipt, request: &Request) -> Receipt {
    if request.applying && matches_fields(config, &request.changes, true) {
        return completed_receipt(request);
    }
    Receipt {
        last_error: Some(PresetError::Failed),
        ..receipt
    }
}

fn apply_changes(config: &mut Config, changes: &[PresetChange]) -> Result<(), PresetError> {
    if !matches_fields(config, changes, false) {
        return Err(PresetError::Stale);
    }
    for change in changes {
        config.insert(change.field.config_key().to_owned(), change.after.clone());
    }
    Ok(())
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> io::Result<T> {
    let mut bytes = Vec::new();
    BufReader::new(File::open(path)?)
        .take(MAX_JSON_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_JSON_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "configuration exceeds size limit",
        ));
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn write_new_json(path: &Path, data: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(data).map_err(io::Error::other)?;
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    if let Err(err) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

fn write_atomic_json(path: &Path, data: &impl Serialize) -> io::Result<()> {
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    let file_id = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("tmp-{}-{file_id}", std::process::id()));
    write_new_json(&temp, data)?;
    let result = replace_file(&temp, path);
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(not(windows))]
fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(windows)]
use windows::replace_file;
#[cfg(windows)]
pub use windows::{inspect, run_helper, schedule};

#[cfg(windows)]
mod windows {
    use std::ffi::{c_void, OsStr};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::process::CommandExt;
    use std::process::{self, Command, Stdio};

    use super::*;

    const SYNCHRONIZE: u32 = 0x0010_0000;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_TIMEOUT: u32 = 258;
    const INFINITE: u32 = 0xffff_ffff;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    const GAME_EXE: &str = "TeamfightManager2.exe";
    const HELPER_EXE: &str = "game_editor_performance.exe";

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn QueryFullProcessImageNameW(
            handle: *mut c_void,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    }

    struct Process(*mut c_void);

    impl Process {
        fn open(pid: u32) -> Option<Self> {
            let handle =
                unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            (!handle.is_null()).then_some(Self(handle))
        }

        fn alive(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, 0) == WAIT_TIMEOUT }
        }

        fn image(&self) -> Option<PathBuf> {
            let mut buf = vec![0u16; 32_768];
            let mut len = buf.len() as u32;
            if unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) } == 0 {
                return None;
            }
            fs::canonicalize(std::ffi::OsString::from_wide(&buf[..len as usize])).ok()
        }

        fn wait(&self) -> bool {
            unsafe { WaitForSingleObject(self.0, INFINITE) == WAIT_OBJECT_0 }
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub(crate) fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
        let from = wide(from);
        let to = wide(to);
        let flags = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), flags) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn process_is_same(pid: u32, expected: &Path) -> bool {
        Process::open(pid)
            .is_some_and(|process| process.alive() && process.image().as_deref() == Some(expected))
    }

    fn current_game() -> Result<PathBuf, PresetError> {
        let exe = fs::canonicalize(std::env::current_exe().map_err(|_| PresetError::Unavailable)?)
            .map_err(|_| PresetError::Unavailable)?;
        if !name_matches(&exe, GAME_EXE) {
            return Err(PresetError::Unavailable);
        }
        Ok(exe)
    }

    fn name_matches(path: &Path, expected: &str) -> bool {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(expected))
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
            if game.image().as_deref() != Some(&game_exe) || !game.wait() {
                return Err(PresetError::Helper);
            }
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn normal_config() -> Config {
        serde_json::from_value(json!({
            "screen_mode": "Borderless", "width": 1920, "height": 1080,
            "frame_limit_config_version": 1, "frame_limit": 60, "vertical_sync": true,
            "lang": "ko", "master_volume": 0.65,
        }))
        .unwrap()
    }

    #[test]
    fn apply_and_restore_only_owned_values() {
        let original = normal_config();
        check_config(&original).unwrap();
        let mut config = original.clone();
        let changes = enable_changes(&config);
        assert_eq!(changes.len(), 5);
        apply_changes(&mut config, &changes).unwrap();
        assert_eq!(config["screen_mode"], json!("Windowed"));
        assert_eq!(config["width"], json!(1280));
        assert_eq!(config["height"], json!(720));
        assert_eq!(config["frame_limit"], json!(30));
        assert_eq!(config["vertical_sync"], json!(false));
        assert_eq!(config["master_volume"], original["master_volume"]);
        let (restoring, preserved) = restore_changes(&config, &changes);
        assert_eq!(preserved, 0);
        apply_changes(&mut config, &restoring).unwrap();
        assert_eq!(config, original);
    }

    #[test]
    fn restore_preserves_manually_changed_values() {
        let mut config = normal_config();
        let changes = enable_changes(&config);
        apply_changes(&mut config, &changes).unwrap();
        config.insert("frame_limit".into(), json!(24));
        config.insert("lang".into(), json!("ja"));
        let (restoring, preserved) = restore_changes(&config, &changes);
        assert_eq!(preserved, 1);
        apply_changes(&mut config, &restoring).unwrap();
        assert_eq!(config["frame_limit"], json!(24));
        assert_eq!(config["lang"], json!("ja"));
        assert_eq!(config["width"], json!(1920));
    }

    #[test]
    fn lower_settings_and_stale_preview_are_safe() {
        let mut config = normal_config();
        let changes = enable_changes(&config);
        config.insert("frame_limit".into(), json!(20));
        config.insert("width".into(), json!(1024));
        assert_eq!(
            apply_changes(&mut config, &changes),
            Err(PresetError::Stale)
        );
        assert_eq!(config["screen_mode"], json!("Borderless"));
        assert!(enable_changes(&config).is_empty());
        config.insert("frame_limit_config_version".into(), json!(2));
        assert_eq!(check_config(&config), Err(PresetError::Config));
    }

    #[test]
    fn interrupted_commits_keep_a_recoverable_receipt() {
        let mut config = normal_config();
        let off = Receipt::default();
        let changes = enable_changes(&config);
        let mut request = Request {
            version: VERSION,
            game_pid: 17,
            helper_pid: Some(18),
            operation: Operation::Enable,
            changes,
            applying: false,
        };
        assert_eq!(pending_status(&request).state, PresetState::PendingEnable);
        assert_eq!(
            interrupted_receipt(&config, off.clone(), &request).last_error,
            Some(PresetError::Failed)
        );
        request.applying = true;
        apply_changes(&mut config, &request.changes).unwrap();
        let recovered = interrupted_receipt(&config, off, &request);
        assert_eq!(planned_status(&config, &recovered).state, PresetState::On);
        assert_eq!(recovered.active, request.changes);
    }

    #[test]
    fn atomic_config_replace_and_sidecar_reads() {
        let root =
            std::env::temp_dir().join(format!("game-editor-perf-test-{}", std::process::id()));
        let paths = Paths::new(&root);
        fs::create_dir_all(paths.config.parent().unwrap()).unwrap();
        let original = normal_config();
        write_atomic_json(&paths.config, &original).unwrap();
        let changes = enable_changes(&paths.config().unwrap());
        assert!(valid_changes(&changes));
        let request = Request {
            version: VERSION,
            game_pid: 17,
            helper_pid: None,
            operation: Operation::Enable,
            changes,
            applying: false,
        };
        write_new_json(&paths.pending, &request).unwrap();
        assert_eq!(
            write_new_json(&paths.pending, &request).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(paths.pending().unwrap().unwrap().game_pid, 17);
        let mut changed = original.clone();
        apply_changes(&mut changed, &request.changes).unwrap();
        write_atomic_json(&paths.config, &changed).unwrap();
        let receipt = completed_receipt(&request);
        write_atomic_json(&paths.receipt, &receipt).unwrap();
        assert_eq!(paths.receipt().unwrap(), receipt);
        assert_eq!(paths.config().unwrap(), changed);
        fs::remove_dir_all(&root).unwrap();
    }
}
