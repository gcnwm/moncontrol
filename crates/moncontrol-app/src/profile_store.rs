//! Acknowledged, atomic persistence for mode profiles. Preferences and usage stay in NSH storage.

use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::profiles::ModeProfile;
use nsh_core::storage::Storage;
use std::collections::BTreeMap;
use std::fmt;
#[cfg(unix)]
use std::fs::File;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub const PROFILES_FILE_NAME: &str = "mode_profiles_v1.json";
pub const LEGACY_PROFILES_KEY: &str = "mode_profiles_v1";
pub const EPHEMERAL_PROFILES_TEST_KEY: &str = "__moncontrol_ephemeral_profiles";
// Older builds must refuse canonical `srgb` files as newer, not set them aside as corrupt.
pub const PROFILE_FILE_VERSION: u64 = 2;

/// Where a stored mode profile came from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Imported,
    FromMonitor,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredProfile {
    pub profile: ModeProfile,
    pub source: Source,
}

pub type Profiles = BTreeMap<(ModelId, &'static str), StoredProfile>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileStoreError {
    QuotaExceeded,
    Io(String),
}

impl fmt::Display for ProfileStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QuotaExceeded => f.write_str("app storage quota exceeded"),
            Self::Io(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for ProfileStoreError {}

impl From<io::Error> for ProfileStoreError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Debug, PartialEq)]
pub enum LoadOutcome {
    Loaded(Profiles),
    Missing,
    CorruptSetAside { aside: PathBuf, reason: String },
}

pub trait ProfileStore: Send + Sync + 'static {
    fn load(&self) -> Result<LoadOutcome, ProfileStoreError>;
    fn save(&self, profiles: &Profiles) -> Result<(), ProfileStoreError>;
    fn is_legacy_nsh_storage(&self) -> bool {
        false
    }
}

pub fn serialize_entries(profiles: &Profiles) -> Vec<serde_json::Value> {
    profiles
        .values()
        .map(|stored| {
            let source = if stored.source == Source::FromMonitor { "monitor" } else { "imported" };
            serde_json::json!({ "profile": stored.profile.to_json(), "source": source })
        })
        .collect()
}

pub fn parse_entries(entries: &[serde_json::Value]) -> Result<Profiles, String> {
    let mut profiles = Profiles::new();
    for entry in entries {
        let profile = ModeProfile::from_json(&entry["profile"]).map_err(|error| error.to_string())?;
        let source = match entry["source"].as_str() {
            Some("monitor") => Source::FromMonitor,
            Some("imported") => Source::Imported,
            _ => return Err("invalid profile source".to_owned()),
        };
        insert_loaded(&mut profiles, entry, StoredProfile { profile, source });
    }
    Ok(profiles)
}

/// A legacy alias must never replace a canonical copy, regardless of entry order.
fn insert_loaded(profiles: &mut Profiles, entry: &serde_json::Value, stored: StoredProfile) {
    let key = (stored.profile.model, stored.profile.mode);
    let alias = entry["profile"]["mode"].as_str() != Some(stored.profile.mode);
    if !alias || !profiles.contains_key(&key) {
        profiles.insert(key, stored);
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ParseFileError {
    UnsupportedVersion(u64),
    Malformed(String),
}

pub fn parse_file(bytes: &[u8]) -> Result<Profiles, ParseFileError> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|error| ParseFileError::Malformed(error.to_string()))?;
    match value["version"].as_u64() {
        Some(1 | PROFILE_FILE_VERSION) => {}
        Some(version) => return Err(ParseFileError::UnsupportedVersion(version)),
        None => return Err(ParseFileError::Malformed("missing or invalid profile file version".to_owned())),
    }
    let entries =
        value["profiles"].as_array().ok_or_else(|| ParseFileError::Malformed("missing profiles array".to_owned()))?;
    parse_entries(entries).map_err(ParseFileError::Malformed)
}

#[cfg(unix)]
fn sync_parent_dir(parent: &Path) -> io::Result<()> {
    // Called only after a successful rename: execute-only directories can permit the rename
    // without allowing us to open the directory for an fsync.
    let dir = match File::open(parent) {
        Ok(dir) => dir,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => return Ok(()),
        Err(error) => return Err(error),
    };
    match dir.sync_all() {
        Err(error) if matches!(error.kind(), io::ErrorKind::InvalidInput | io::ErrorKind::Unsupported) => Ok(()),
        result => result,
    }
}

#[cfg(windows)]
fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let wide = |path: &Path| -> io::Result<Vec<u16>> {
        let mut wide: Vec<_> = path.as_os_str().encode_wide().collect();
        if wide.contains(&0) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "path contains a NUL"));
        }
        wide.push(0);
        Ok(wide)
    };
    let from = wide(from)?;
    let to = wide(to)?;
    // SAFETY: both paths are NUL-terminated and live for the duration of the call.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Write and sync a private temporary file, then replace the destination without a deletion gap.
/// Success acknowledges the file write and replacement, not just acceptance into an app cache.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing file name"))?;
    fs::create_dir_all(parent)?;
    let (tmp, mut file) = loop {
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{}.{}.{seq}.tmp", name.to_string_lossy(), std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&tmp) {
            Ok(file) => break (tmp, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let mut replaced = false;
    let result = (|| {
        let written = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        written?;
        #[cfg(windows)]
        replace_file(&tmp, path)?;
        #[cfg(not(windows))]
        fs::rename(&tmp, path)?;
        replaced = true;
        #[cfg(unix)]
        sync_parent_dir(parent)?;
        Ok(())
    })();
    if result.is_err() && !replaced {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub struct FileProfileStore {
    path: PathBuf,
    io_lock: Mutex<()>,
    /// A read failure or newer format must never be replaced by the next live auto-backup.
    preserve_existing: AtomicBool,
}

impl FileProfileStore {
    pub fn in_dir(dir: impl AsRef<Path>) -> Self {
        Self {
            path: dir.as_ref().join(PROFILES_FILE_NAME),
            io_lock: Mutex::new(()),
            preserve_existing: AtomicBool::new(false),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn set_aside(&self) -> io::Result<PathBuf> {
        let mut index = 0_u64;
        loop {
            let suffix = if index == 0 { ".corrupt".to_owned() } else { format!(".corrupt.{index}") };
            let mut name = self.path.as_os_str().to_owned();
            name.push(suffix);
            let aside = PathBuf::from(name);
            match fs::symlink_metadata(&aside) {
                Ok(_) => index += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::rename(&self.path, &aside)?;
                    #[cfg(unix)]
                    sync_parent_dir(self.path.parent().expect("profile file has a parent"))?;
                    return Ok(aside);
                }
                Err(error) => return Err(error),
            }
        }
    }
}

impl ProfileStore for FileProfileStore {
    fn load(&self) -> Result<LoadOutcome, ProfileStoreError> {
        let _guard = self.io_lock.lock().unwrap();
        let result = (|| {
            let bytes = match fs::read(&self.path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(LoadOutcome::Missing),
                Err(error) => return Err(error.into()),
            };
            match parse_file(&bytes) {
                Ok(profiles) => Ok(LoadOutcome::Loaded(profiles)),
                Err(ParseFileError::UnsupportedVersion(version)) => {
                    Err(ProfileStoreError::Io(format!("unsupported profile file version {version}")))
                }
                Err(ParseFileError::Malformed(reason)) => {
                    Ok(LoadOutcome::CorruptSetAside { aside: self.set_aside()?, reason })
                }
            }
        })();
        if result.is_err() {
            self.preserve_existing.store(true, Ordering::Relaxed);
        }
        result
    }

    fn save(&self, profiles: &Profiles) -> Result<(), ProfileStoreError> {
        let _guard = self.io_lock.lock().unwrap();
        if self.preserve_existing.load(Ordering::Relaxed) {
            return Err(ProfileStoreError::Io(
                "preserving an unreadable or unsupported profile file; restart after resolving it".to_owned(),
            ));
        }
        let bytes = serde_json::to_vec_pretty(&serde_json::json!({
            "version": PROFILE_FILE_VERSION,
            "profiles": serialize_entries(profiles),
        }))
        .map_err(|error| ProfileStoreError::Io(error.to_string()))?;
        write_file_atomic(&self.path, &bytes)?;
        Ok(())
    }
}

/// Browser/headless fallback. Native hosts with a data directory use `FileProfileStore`.
pub struct NshStorageProfileStore;

impl ProfileStore for NshStorageProfileStore {
    fn load(&self) -> Result<LoadOutcome, ProfileStoreError> {
        let Some(text) = Storage::get_item(LEGACY_PROFILES_KEY) else {
            return Ok(LoadOutcome::Missing);
        };
        let entries: Vec<serde_json::Value> =
            serde_json::from_str(&text).map_err(|error| ProfileStoreError::Io(error.to_string()))?;
        // Keep the legacy reader's per-entry recovery and default source. One bad old entry
        // must not hide all the valid copies when the native store migrates this array.
        let mut profiles = Profiles::new();
        for entry in &entries {
            match ModeProfile::from_json(&entry["profile"]) {
                Ok(profile) => {
                    let source = if entry["source"] == "monitor" { Source::FromMonitor } else { Source::Imported };
                    insert_loaded(&mut profiles, entry, StoredProfile { profile, source });
                }
                Err(error) => {
                    log::warn!("dropping stored profile: {error}");
                }
            }
        }
        Ok(LoadOutcome::Loaded(profiles))
    }

    fn save(&self, profiles: &Profiles) -> Result<(), ProfileStoreError> {
        let text = serde_json::to_string(&serialize_entries(profiles))
            .map_err(|error| ProfileStoreError::Io(error.to_string()))?;
        Storage::set_item(LEGACY_PROFILES_KEY, text).map_err(|_| ProfileStoreError::QuotaExceeded)
    }

    fn is_legacy_nsh_storage(&self) -> bool {
        true
    }
}

fn override_slot() -> &'static Mutex<Option<Arc<dyn ProfileStore>>> {
    static OVERRIDE: OnceLock<Mutex<Option<Arc<dyn ProfileStore>>>> = OnceLock::new();
    OVERRIDE.get_or_init(|| Mutex::new(None))
}

/// Inject a profile writer for headless tests. Install before the surface creates its Store.
pub fn set_profile_store(store: Arc<dyn ProfileStore>) {
    *override_slot().lock().unwrap() = Some(store);
}

pub fn clear_profile_store() {
    *override_slot().lock().unwrap() = None;
}

pub fn resolve_profile_store() -> Arc<dyn ProfileStore> {
    if let Some(store) = override_slot().lock().unwrap().clone() {
        return store;
    }
    #[cfg(debug_assertions)]
    if Storage::get_item(EPHEMERAL_PROFILES_TEST_KEY).as_deref() == Some("1") {
        return Arc::new(NshStorageProfileStore);
    }
    if let Some(dir) = nsh_core::prelude::data_dir() {
        Arc::new(FileProfileStore::in_dir(dir))
    } else {
        Arc::new(NshStorageProfileStore)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static SEQUENCE: AtomicU64 = AtomicU64::new(0);
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                ".profile-store-unit-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn profiles(brightness: i32) -> Profiles {
        parse_entries(&[serde_json::json!({
            "profile": {
                "model": "mpg322ur_qd_oled_x24", "mode": "user",
                "data": { "cmds": { "Image.Brightness": [brightness, true, true] }, "nums": {} }
            },
            "source": "monitor"
        })])
        .unwrap()
    }

    fn assert_no_tmp(dir: &Path) {
        assert!(
            fs::read_dir(dir).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().ends_with(".tmp"))
        );
    }

    #[test]
    fn atomic_write_replaces_privately_and_leaves_no_tmp() {
        let dir = TestDir::new();
        let parent = dir.0.join("new");
        let path = parent.join(PROFILES_FILE_NAME);
        write_file_atomic(&path, b"first").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        write_file_atomic(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert_no_tmp(&parent);
    }

    #[test]
    fn legacy_hdr_file_migrates_saves_canonical_and_canonical_wins_in_either_order() {
        let dir = TestDir::new();
        let store = FileProfileStore::in_dir(&dir.0);
        let mut canonical = serialize_entries(&profiles(60)).remove(0);
        canonical["profile"]["mode"] = serde_json::json!("srgb");
        let mut legacy = canonical.clone();
        legacy["profile"]["mode"] = serde_json::json!("hdr");
        legacy["profile"]["data"]["cmds"]["Image.Brightness"][0] = serde_json::json!(30);
        for version in [1, 2] {
            for entries in
                [vec![legacy.clone()], vec![legacy.clone(), canonical.clone()], vec![canonical.clone(), legacy.clone()]]
            {
                fs::write(
                    store.path(),
                    serde_json::to_vec(&serde_json::json!({
                        "version": version, "profiles": entries,
                    }))
                    .unwrap(),
                )
                .unwrap();
                let LoadOutcome::Loaded(loaded) = store.load().unwrap() else { panic!("loaded") };
                assert_eq!(loaded.len(), 1);
                let copy = loaded.get(&(ModelId::Mpg322urQdOledX24, "srgb")).unwrap();
                assert_eq!(copy.profile.data["cmds"]["Image.Brightness"][0], if entries.len() == 1 { 30 } else { 60 });
                store.save(&loaded).unwrap();
                let json: serde_json::Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
                assert_eq!(json["version"], 2);
                assert_eq!(json["profiles"][0]["profile"]["mode"], "srgb");
                assert_eq!(store.load().unwrap(), LoadOutcome::Loaded(loaded));
            }
        }
    }

    #[test]
    fn file_store_roundtrips_and_overwrites() {
        let dir = TestDir::new();
        let store = FileProfileStore::in_dir(&dir.0);
        assert_eq!(store.load().unwrap(), LoadOutcome::Missing);
        store.save(&profiles(30)).unwrap();
        assert_eq!(store.load().unwrap(), LoadOutcome::Loaded(profiles(30)));
        store.save(&profiles(60)).unwrap();
        let restarted = FileProfileStore::in_dir(&dir.0);
        assert_eq!(restarted.load().unwrap(), LoadOutcome::Loaded(profiles(60)));
        let text = fs::read_to_string(store.path()).unwrap();
        assert!(text.contains('\n'), "profile file should be pretty-printed");
        assert_eq!(serde_json::from_str::<serde_json::Value>(&text).unwrap()["version"], PROFILE_FILE_VERSION);
        assert_no_tmp(&dir.0);
    }

    #[test]
    fn corrupt_file_is_set_aside_without_clobbering_an_earlier_copy() {
        let dir = TestDir::new();
        let store = FileProfileStore::in_dir(&dir.0);
        let old_aside = dir.0.join(format!("{PROFILES_FILE_NAME}.corrupt"));
        fs::write(&old_aside, b"earlier corruption").unwrap();
        fs::write(store.path(), b"not json").unwrap();
        let LoadOutcome::CorruptSetAside { aside, reason } = store.load().unwrap() else {
            panic!("corrupt file must be set aside");
        };
        assert_eq!(aside, dir.0.join(format!("{PROFILES_FILE_NAME}.corrupt.1")));
        assert!(!reason.is_empty());
        assert_eq!(fs::read(&aside).unwrap(), b"not json");
        assert_eq!(fs::read(&old_aside).unwrap(), b"earlier corruption");
        store.save(&profiles(60)).unwrap();
        assert_eq!(store.load().unwrap(), LoadOutcome::Loaded(profiles(60)));
    }

    #[test]
    fn unsupported_version_refuses_overwrite() {
        let dir = TestDir::new();
        let store = FileProfileStore::in_dir(&dir.0);
        let original = br#"{"version":3,"profiles":[]}"#;
        fs::write(store.path(), original).unwrap();
        assert_eq!(parse_file(original), Err(ParseFileError::UnsupportedVersion(3)));
        assert!(store.load().is_err());
        assert!(store.save(&profiles(60)).is_err());
        assert_eq!(fs::read(store.path()).unwrap(), original);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn only_v1_and_v2_profile_files_are_supported() {
        for version in [0, 1, 2, 3, u64::MAX] {
            let bytes = serde_json::to_vec(&serde_json::json!({ "version": version, "profiles": [] })).unwrap();
            assert_eq!(
                parse_file(&bytes),
                match version {
                    1 | 2 => Ok(Profiles::new()),
                    _ => Err(ParseFileError::UnsupportedVersion(version)),
                }
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_file_refuses_overwrite_even_after_permissions_recover() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new();
        let store = FileProfileStore::in_dir(&dir.0);
        store.save(&profiles(30)).unwrap();
        let original = fs::read(store.path()).unwrap();
        fs::set_permissions(store.path(), fs::Permissions::from_mode(0o000)).unwrap();
        let readable = fs::read(store.path()).is_ok();
        if readable {
            fs::set_permissions(store.path(), fs::Permissions::from_mode(0o600)).unwrap();
            eprintln!("skipping unreadable-file assertions: this user can read mode 000");
            return;
        }
        assert!(store.load().is_err());
        // The directory is still writable: replacement would otherwise destroy the old copy.
        assert!(store.save(&profiles(60)).is_err());
        fs::set_permissions(store.path(), fs::Permissions::from_mode(0o600)).unwrap();
        assert!(store.save(&profiles(60)).is_err());
        assert_eq!(fs::read(store.path()).unwrap(), original);
        assert_no_tmp(&dir.0);
    }

    #[test]
    fn blocked_parent_and_failed_replace_clean_up() {
        let dir = TestDir::new();
        let blocked = dir.0.join("blocked");
        fs::write(&blocked, b"keep").unwrap();
        assert!(write_file_atomic(&blocked.join(PROFILES_FILE_NAME), b"new").is_err());
        assert_eq!(fs::read(&blocked).unwrap(), b"keep");
        let destination_dir = dir.0.join(PROFILES_FILE_NAME);
        fs::create_dir(&destination_dir).unwrap();
        assert!(write_file_atomic(&destination_dir, b"new").is_err());
        assert!(destination_dir.is_dir());
        assert_no_tmp(&dir.0);
    }
}
