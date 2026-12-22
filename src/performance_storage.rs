use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Operation, PresetChange, PresetError, PresetField, PresetState, PresetStatus};

pub(super) const VERSION: u32 = 1;
const MAX_JSON_BYTES: u64 = 64 * 1024;
const FIELDS: [PresetField; 5] = [
    PresetField::ScreenMode,
    PresetField::Width,
    PresetField::Height,
    PresetField::FrameLimit,
    PresetField::VerticalSync,
];

pub(super) type Config = Map<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Receipt {
    pub(super) version: u32,
    pub(super) active: Vec<PresetChange>,
    pub(super) last_error: Option<PresetError>,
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Request {
    pub(super) version: u32,
    pub(super) game_pid: u32,
    pub(super) helper_pid: Option<u32>,
    pub(super) operation: Operation,
    pub(super) changes: Vec<PresetChange>,
    pub(super) applying: bool,
}

pub(super) struct Paths {
    pub(super) config: PathBuf,
    pub(super) receipt: PathBuf,
    pub(super) pending: PathBuf,
}

impl Paths {
    pub(super) fn new(game_dir: &Path) -> Self {
        let dir = game_dir.join("config").join("game");
        Self {
            config: dir.join("base.json"),
            receipt: dir.join("game-editor-low-end.json"),
            pending: dir.join("game-editor-low-end.pending.json"),
        }
    }

    pub(super) fn config(&self) -> Result<Config, PresetError> {
        let config: Config = read_json(&self.config).map_err(|_| PresetError::Config)?;
        check_config(&config)?;
        Ok(config)
    }

    pub(super) fn receipt(&self) -> Result<Receipt, PresetError> {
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

    pub(super) fn pending(&self) -> Result<Option<Request>, PresetError> {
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

pub(super) fn matches_fields(config: &Config, changes: &[PresetChange], use_after: bool) -> bool {
    changes.iter().all(|change| {
        let expected = if use_after {
            &change.after
        } else {
            &change.before
        };
        config.get(change.field.config_key()) == Some(expected)
    })
}

pub(super) fn planned_status(config: &Config, receipt: &Receipt) -> PresetStatus {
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

pub(super) fn completed_receipt(request: &Request) -> Receipt {
    Receipt {
        active: match request.operation {
            Operation::Enable => request.changes.clone(),
            Operation::Restore => Vec::new(),
        },
        ..Receipt::default()
    }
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

pub(super) fn write_new_json(path: &Path, data: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(data).map_err(io::Error::other)?;
    let mut file = OpenOptions::new().create_new(true).write(true).open(path)?;
    if let Err(err) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

pub(super) fn write_atomic_json(path: &Path, data: &impl Serialize) -> io::Result<()> {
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
pub(super) mod windows {
    use super::*;
    use std::ffi::c_void;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    const SYNCHRONIZE: u32 = 0x0010_0000;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    pub(crate) const GAME_EXE: &str = "TeamfightManager2.exe";
    pub(crate) const HELPER_EXE: &str = "game_editor_performance.exe";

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

    pub(crate) struct Process(*mut c_void);

    impl Process {
        pub(crate) fn wait_result(&self, timeout: u32) -> u32 {
            unsafe { WaitForSingleObject(self.0, timeout) }
        }

        pub(crate) fn open(pid: u32) -> Option<Self> {
            let handle =
                unsafe { OpenProcess(SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            (!handle.is_null()).then_some(Self(handle))
        }

        pub(crate) fn image(&self) -> Option<PathBuf> {
            let mut buf = vec![0u16; 32_768];
            let mut len = buf.len() as u32;
            if unsafe { QueryFullProcessImageNameW(self.0, 0, buf.as_mut_ptr(), &mut len) } == 0 {
                return None;
            }
            fs::canonicalize(std::ffi::OsString::from_wide(&buf[..len as usize])).ok()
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

    pub(crate) fn name_matches(path: &Path, expected: &str) -> bool {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(expected))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::commit::apply_changes;
    use super::super::recovery::{interrupted_receipt, pending_status};
    use super::*;

    #[test]
    fn p45_legacy_pending_and_receipt_schema_still_round_trip() {
        let fields = json!([{"field":"FrameLimit", "before":60, "after":30}]);
        let doc = json!({"version":1,"game_pid":17,"helper_pid":null,"operation":"Enable",
                         "changes":fields,"applying":false});
        let mut req: Request = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(serde_json::to_value(&req).unwrap(), doc);
        assert_eq!(pending_status(&req).state, PresetState::PendingEnable);
        assert_eq!(
            serde_json::to_value(completed_receipt(&req)).unwrap(),
            json!({"version":1,"active":fields,"last_error":null})
        );
        req.operation = Operation::Restore;
        assert_eq!(pending_status(&req).state, PresetState::PendingRestore);
        assert_eq!(completed_receipt(&req), Receipt::default());
    }

    #[test]
    fn p45_stale_last_field_does_not_partially_commit() {
        let mut config = normal_config();
        let changes = enable_changes(&config);
        let last = changes.last().unwrap();
        config.insert(last.field.config_key().into(), last.after.clone());
        let original = config.clone();
        assert_eq!(
            apply_changes(&mut config, &changes),
            Err(PresetError::Stale)
        );
        assert_eq!(config, original);
    }

    #[test]
    fn p45_interrupted_restore_never_forgets_a_partially_restored_preset() {
        let mut config = normal_config();
        let changes = enable_changes(&config);
        apply_changes(&mut config, &changes).unwrap();
        let receipt = Receipt {
            active: changes,
            ..Receipt::default()
        };
        let request = Request {
            version: VERSION,
            game_pid: 17,
            helper_pid: Some(18),
            operation: Operation::Restore,
            changes: planned_status(&config, &receipt).changes,
            applying: true,
        };
        let first = &request.changes[0];
        config.insert(first.field.config_key().into(), first.after.clone());
        let partial = interrupted_receipt(&config, receipt.clone(), &request);
        assert_eq!(partial.active, receipt.active);
        assert_eq!(partial.last_error, Some(PresetError::Failed));
        let rest = planned_status(&config, &partial);
        assert_eq!(rest.preserved, 1);
        apply_changes(&mut config, &rest.changes).unwrap();
        assert_eq!(
            interrupted_receipt(&config, receipt, &request),
            Receipt::default()
        );
    }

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

    // Hold an actual Win32 handle denying replacement, in an empty private
    // test directory. The production replacement must fail without partial
    // writes or orphaned temporary files, then work once the handle closes.
    #[cfg(windows)]
    #[test]
    fn p46_sharing_violation_preserves_bytes_then_allows_retry() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = std::env::temp_dir().join(format!(
            "game-editor-lock-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let file = root.join("base.json");
        let before = normal_config();
        write_new_json(&file, &before).unwrap();
        let bytes = fs::read(&file).unwrap();
        let mut after = before.clone();
        apply_changes(&mut after, &enable_changes(&before)).unwrap();
        assert_ne!(before, after);
        let lock = OpenOptions::new().read(true).share_mode(1).open(&file).unwrap();
        assert!(write_atomic_json(&file, &after).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        drop(lock);
        write_atomic_json(&file, &after).unwrap();
        assert_eq!(read_json::<Config>(&file).unwrap(), after);
        fs::remove_file(file).unwrap();
        fs::remove_dir(root).unwrap();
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
