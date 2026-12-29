//! Profile persistence on the real headless engine. All device reads come from a fake;
//! every test file lives inside this worktree and is removed by its guard.

use moncontrol_app::device::{DeviceBackend, DeviceError, DeviceRead, DeviceTarget, WriteOutcome, set_backend};
use moncontrol_app::profile_store::{
    EPHEMERAL_PROFILES_TEST_KEY, FileProfileStore, LEGACY_PROFILES_KEY, LoadOutcome, PROFILES_FILE_NAME, ProfileStore,
    ProfileStoreError, Profiles, Source, StoredProfile, clear_profile_store, resolve_profile_store, serialize_entries,
    set_profile_store,
};
use moncontrol_app::store::{ModeSync, PersistFailed};
use moncontrol_daemon::DaemonEvent;
use moncontrol_protocol::model::ModelId;
use moncontrol_protocol::plan::{Context, Reviewed};
use moncontrol_protocol::profiles::ModeProfile;
use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
use nsh_core::prelude::*;
use nsh_core::storage::Storage;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, MemoryStorage, windowed_root};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
const DISK_ERROR: &str = "simulated disk write denied after quota acceptance";

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            ".profile-store-integration-{}-{}",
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

struct Environment {
    _lock: MutexGuard<'static, ()>,
}

impl Environment {
    fn acquire() -> Self {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = Self { _lock: LOCK.lock().unwrap_or_else(|error| error.into_inner()) };
        clear_profile_store();
        *OBSERVED.lock().unwrap() = None;
        *SYNC_SEEN.lock().unwrap() = None;
        *RESTORED.lock().unwrap() = None;
        guard
    }
}

impl Drop for Environment {
    fn drop(&mut self) {
        clear_profile_store();
    }
}

struct FakeMonitor {
    published: Mutex<Option<Profiles>>,
    read: Mutex<DeviceRead>,
    reads: AtomicUsize,
    backs_up: AtomicBool,
}

impl FakeMonitor {
    fn new(backs_up: bool) -> Arc<Self> {
        let report = |kind| {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../research/snapshots/x24-presence-all-restored-{kind}.txt"));
            let text = fs::read_to_string(path).unwrap();
            let rx = text.lines().rfind(|line| line.starts_with("RX=")).unwrap();
            let bytes: Vec<_> = rx[3..].split('-').map(|hex| u8::from_str_radix(hex, 16).unwrap()).collect();
            assert_eq!(bytes.len(), 257);
            bytes[1..].to_vec()
        };
        let fake = Arc::new(Self {
            published: Mutex::new(None),
            read: Mutex::new(DeviceRead {
                path: "/fake/profile-storage-mpg322ur_qd_oled_x24".to_owned(),
                serial: Some("PROFILE-TEST".to_owned()),
                model: MODEL,
                values: report("values"),
                status: report("status"),
                hdr: Some(false),
                product: None,
            }),
            reads: AtomicUsize::new(0),
            backs_up: AtomicBool::new(backs_up),
        });
        set_backend(fake.clone());
        fake
    }

    fn profile(&self) -> ModeProfile {
        let read = self.read.lock().unwrap();
        MODEL.capture_profile(&read.values, &read.status).unwrap()
    }

    fn brightness(&self, value: i32) {
        let mut read = self.read.lock().unwrap();
        read.values = MODEL
            .plan_set_with(
                &read.values,
                &read.status,
                Context { hdr_active: Some(false) },
                "brightness",
                value,
                moncontrol_protocol::plan::Confirmation::Preview,
            )
            .unwrap()
            .expected_values()
            .to_vec();
    }
}

impl DeviceBackend for FakeMonitor {
    fn publish_profiles(&self, profiles: &Profiles) {
        *self.published.lock().unwrap() = Some(profiles.clone());
    }
    fn probe_candidates(&self) -> Result<Vec<moncontrol_daemon::ProbeCandidate>, DeviceError> {
        Ok(Vec::new())
    }
    fn probe(&self, _: &str, _: &[u16], _: bool) -> Result<moncontrol_daemon::ProbeBatch, DeviceError> {
        Err(DeviceError::Unsupported)
    }
    fn read(&self) -> Result<DeviceRead, DeviceError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        Ok(self.read.lock().unwrap().clone())
    }
    fn set(
        &self,
        _: Option<&DeviceTarget>,
        _: &str,
        _: i32,
        _: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        panic!("profile persistence must never write to a monitor")
    }
    fn switch_mode(
        &self,
        _: Option<&DeviceTarget>,
        _: &ModeProfile,
        _: Option<&Reviewed>,
    ) -> Result<WriteOutcome, DeviceError> {
        panic!("profile persistence must never switch monitor modes")
    }
    fn panel_protect(&self, _: Option<&DeviceTarget>) -> Result<(), DeviceError> {
        panic!("profile persistence must never start Panel Protect")
    }
    fn backs_up_profiles(&self) -> bool {
        self.backs_up.load(Ordering::Relaxed)
    }
    fn set_reminders_enabled(&self, _: bool) -> Result<(), DeviceError> {
        Ok(())
    }
    fn reply_reminder(&self, _: u64, _: &str, _: ReminderEvent, _: ReminderReply) -> Result<bool, DeviceError> {
        panic!("no reminders in profile persistence tests")
    }
    fn dismiss_reminder(&self, _: u64) -> Result<(), DeviceError> {
        panic!("no reminders in profile persistence tests")
    }
    fn next_event(&self) -> Option<DaemonEvent> {
        None
    }
    fn shutdown(&self) {}
}

/// Reproduce a native NSH host accepting a value before its eventual disk writer fails.
/// The profile writer must still report failure, even though the quota check accepted it.
struct QuotaAcceptingWriter {
    file: FileProfileStore,
    fail: AtomicBool,
    attempts: AtomicUsize,
}

impl QuotaAcceptingWriter {
    fn new(dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            file: FileProfileStore::in_dir(dir),
            fail: AtomicBool::new(true),
            attempts: AtomicUsize::new(0),
        })
    }
}

impl ProfileStore for QuotaAcceptingWriter {
    fn load(&self) -> Result<LoadOutcome, ProfileStoreError> {
        self.file.load()
    }
    fn save(&self, profiles: &Profiles) -> Result<(), ProfileStoreError> {
        self.attempts.fetch_add(1, Ordering::Relaxed);
        Storage::set_item("quota_accepted", serde_json::to_string(&serialize_entries(profiles)).unwrap()).unwrap();
        if self.fail.load(Ordering::Relaxed) {
            Err(ProfileStoreError::Io(DISK_ERROR.to_owned()))
        } else {
            self.file.save(profiles)
        }
    }
}

#[derive(Clone, Debug)]
struct Observation {
    busy: bool,
    has_monitor: bool,
    user: Option<StoredProfile>,
    rts: Option<StoredProfile>,
    legacy_writer: bool,
    data_dir: Option<PathBuf>,
}

static OBSERVED: Mutex<Option<Observation>> = Mutex::new(None);
// A status-only effect: busy/profile observations must not hide missing reactive dependencies.
static SYNC_SEEN: Mutex<Option<ModeSync>> = Mutex::new(None);
static RESTORED: Mutex<Option<Result<usize, PersistFailed>>> = Mutex::new(None);

fn imported() -> ModeProfile {
    ModeProfile::from_json(&serde_json::json!({
        "model": "mpg322ur_qd_oled_x24", "mode": "rts",
        "data": { "cmds": { "Image.Brightness": [37, true, true] }, "nums": {} }
    }))
    .unwrap()
}

#[component]
fn PersistenceProbe() -> impl IntoElement {
    moncontrol_app::store::start();
    let store = moncontrol_app::store::store();
    let legacy_writer = resolve_profile_store().is_legacy_nsh_storage();
    effect(move || {
        *SYNC_SEEN.lock().unwrap() = Some(store.mode_sync("user"));
    });
    effect(move || {
        *OBSERVED.lock().unwrap() = Some(Observation {
            busy: store.busy(),
            has_monitor: store.model().is_some(),
            user: store.profile(MODEL, "user"),
            rts: store.profile(MODEL, "rts"),
            legacy_writer,
            data_dir: data_dir(),
        });
    });
    view()
        .child(moncontrol_app::main_window::shell())
        .child(nsh_base::button().test_id("refresh").on_press(move || store.refresh()).child("Refresh"))
        .child(
            nsh_base::button()
                .test_id("restore")
                .on_press(move || {
                    *RESTORED.lock().unwrap() = Some(store.restore_profiles(vec![imported()]).map(|saved| saved.saved));
                })
                .child("Restore"),
        )
}

fn memory(legacy: Option<&Profiles>, ephemeral: bool) -> Arc<MemoryStorage> {
    let mut entries = vec![("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned())];
    if let Some(profiles) = legacy {
        entries.push((LEGACY_PROFILES_KEY.to_owned(), serde_json::to_string(&serialize_entries(profiles)).unwrap()));
    }
    if ephemeral {
        entries.push((EPHEMERAL_PROFILES_TEST_KEY.to_owned(), "1".to_owned()));
    }
    MemoryStorage::new(entries)
}

fn start(storage: Arc<MemoryStorage>, data_dir: Option<PathBuf>) -> Headless {
    *OBSERVED.lock().unwrap() = None;
    *SYNC_SEEN.lock().unwrap() = None;
    let config =
        EngineConfig { storage: Some(storage), data_dir, ..EngineConfig::new(windowed_root::<PersistenceProbe>()) };
    let mut app = Headless::start(config).unwrap();
    app.first_render().unwrap();
    app.wait_until("initial fake read finished", Duration::from_secs(3), |_| {
        OBSERVED.lock().unwrap().as_ref().is_some_and(|seen| seen.has_monitor && !seen.busy)
    })
    .unwrap();
    app
}

fn seen() -> Observation {
    OBSERVED.lock().unwrap().clone().unwrap()
}

fn sync() -> ModeSync {
    SYNC_SEEN.lock().unwrap().unwrap()
}

fn refresh(app: &mut Headless, fake: &FakeMonitor) -> Result<(), String> {
    let previous_reads = fake.reads.load(Ordering::Relaxed);
    app.press("id:refresh")?;
    app.wait_until("next fake read finished", Duration::from_secs(3), |_| {
        fake.reads.load(Ordering::Relaxed) > previous_reads && !seen().busy
    })
}

fn loaded(store: &FileProfileStore) -> Profiles {
    let LoadOutcome::Loaded(profiles) = store.load().unwrap() else {
        panic!("expected durable profiles");
    };
    profiles
}

fn seeded(fake: &FakeMonitor) -> Profiles {
    let user = fake.profile();
    let rts = imported();
    [
        ((MODEL, "user"), StoredProfile { profile: user, source: Source::FromMonitor }),
        ((MODEL, "rts"), StoredProfile { profile: rts, source: Source::Imported }),
    ]
    .into()
}

fn assert_disk_error(app: &Headless) {
    let text = app.screen().texts().join(" | ");
    assert!(text.contains("Couldn't save profiles:"), "{text}");
    assert!(!text.contains("storage is full"), "{text}");
}

#[test]
fn unwritable_writer_after_quota_acceptance_blocks_synced_and_retries_later() -> Result<(), String> {
    let _env = Environment::acquire();
    let dir = TestDir::new();
    let fake = FakeMonitor::new(true);
    let writer = QuotaAcceptingWriter::new(&dir.0);
    set_profile_store(writer.clone());
    let storage = memory(None, false);
    let mut app = start(storage.clone(), None);
    assert!(storage.entries().contains_key("quota_accepted"));
    assert!(fake.published.lock().unwrap().as_ref().unwrap().is_empty());
    assert_eq!(sync(), ModeSync::NotSaved);
    assert!(seen().user.is_none());
    assert!(!writer.file.path().exists());
    assert_disk_error(&app);
    refresh(&mut app, &fake)?;
    assert_eq!(app.screen().count(&format!("text:Couldn't save profiles: {DISK_ERROR}"))?, 1);
    app.press("id:restore")?;
    assert_eq!(*RESTORED.lock().unwrap(), Some(Err(PersistFailed)));
    assert!(seen().rts.is_none());
    writer.fail.store(false, Ordering::Relaxed);
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::Synced);
    assert_eq!(loaded(&writer.file)[&(MODEL, "user")].profile, fake.profile());
    app.press("id:restore")?;
    assert_eq!(*RESTORED.lock().unwrap(), Some(Ok(1)));
    assert_eq!(loaded(&writer.file)[&(MODEL, "rts")].profile, imported());
    let published = fake.published.lock().unwrap().clone().unwrap();
    assert_eq!(published[&(MODEL, "user")].profile, fake.profile());
    assert_eq!(published[&(MODEL, "rts")].profile, imported());
    // A recovered backup permits a later failure to report an error again.
    let failures_before = app.screen().count(&format!("text:Couldn't save profiles: {DISK_ERROR}"))?;
    writer.fail.store(true, Ordering::Relaxed);
    fake.brightness(42);
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::Saved);
    assert_ne!(seen().user.unwrap().profile, fake.profile());
    assert_eq!(app.screen().count(&format!("text:Couldn't save profiles: {DISK_ERROR}"))?, failures_before + 1);
    assert!(writer.attempts.load(Ordering::Relaxed) >= 6);
    assert_eq!(
        fake.published.lock().unwrap().as_ref().unwrap()[&(MODEL, "user")].profile,
        published[&(MODEL, "user")].profile
    );
    Ok(())
}

#[test]
fn file_store_unwritable_dir_blocks_synced_recovers_and_persists_across_restart() -> Result<(), String> {
    let _env = Environment::acquire();
    let dir = TestDir::new();
    let parent = dir.0.join("profiles");
    let file = Arc::new(FileProfileStore::in_dir(&parent));
    set_profile_store(file.clone());
    let fake = FakeMonitor::new(false);
    let mut app = start(memory(None, false), None);
    // The initial load found no file. Obstruct the parent before enabling live backups.
    fs::write(&parent, b"not a directory").unwrap();
    fake.backs_up.store(true, Ordering::Relaxed);
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::NotSaved);
    assert!(seen().user.is_none());
    assert_eq!(fs::read(&parent).unwrap(), b"not a directory");
    assert_disk_error(&app);
    fs::remove_file(&parent).unwrap();
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::Synced);
    app.press("id:restore")?;
    assert_eq!(*RESTORED.lock().unwrap(), Some(Ok(1)));
    let persisted = fs::read(file.path()).unwrap();
    drop(app);
    let restarted = Arc::new(FileProfileStore::in_dir(&parent));
    set_profile_store(restarted.clone());
    fake.backs_up.store(false, Ordering::Relaxed);
    let _app = start(memory(None, false), None);
    assert_eq!(seen().user.unwrap().profile, fake.profile());
    assert_eq!(seen().rts.unwrap().profile, imported());
    assert_eq!(fs::read(restarted.path()).unwrap(), persisted);
    Ok(())
}

#[cfg(unix)]
struct PermissionsGuard {
    path: PathBuf,
    original: fs::Permissions,
}

#[cfg(unix)]
impl PermissionsGuard {
    fn restrict(path: &Path, mode: u32) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let guard = Self { path: path.to_owned(), original: fs::metadata(path).unwrap().permissions() };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        guard
    }
}

#[cfg(unix)]
impl Drop for PermissionsGuard {
    fn drop(&mut self) {
        fs::set_permissions(&self.path, self.original.clone()).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn file_store_readonly_dir_preserves_existing_file_and_recovers() -> Result<(), String> {
    let _env = Environment::acquire();
    let dir = TestDir::new();
    let fake = FakeMonitor::new(false);
    let file = Arc::new(FileProfileStore::in_dir(&dir.0));
    let original_profiles = seeded(&fake);
    file.save(&original_profiles).unwrap();
    let original_bytes = fs::read(file.path()).unwrap();
    set_profile_store(file.clone());
    let mut app = start(memory(None, false), None);
    let permissions = PermissionsGuard::restrict(&dir.0, 0o500);
    let probe = dir.0.join("permission-probe");
    if fs::write(&probe, b"probe").is_ok() {
        fs::remove_file(probe).unwrap();
        eprintln!("skipping read-only-directory assertions: this user bypasses directory permissions");
        return Ok(());
    }
    fake.brightness(44);
    fake.backs_up.store(true, Ordering::Relaxed);
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::Saved);
    assert_eq!(fs::read(file.path()).unwrap(), original_bytes);
    app.press("id:restore")?;
    assert_eq!(*RESTORED.lock().unwrap(), Some(Err(PersistFailed)));
    assert_eq!(seen().rts.unwrap(), original_profiles[&(MODEL, "rts")]);
    assert_disk_error(&app);
    drop(permissions);
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::Synced);
    let restarted = FileProfileStore::in_dir(&dir.0);
    let saved = loaded(&restarted);
    assert_eq!(saved[&(MODEL, "user")].profile, fake.profile());
    assert_eq!(saved[&(MODEL, "rts")], original_profiles[&(MODEL, "rts")]);
    assert!(fs::read_dir(&dir.0).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
    Ok(())
}

#[test]
fn legacy_nsh_storage_migrates_once_and_clears_legacy_key() {
    let _env = Environment::acquire();
    let dir = TestDir::new();
    let fake = FakeMonitor::new(false);
    let original = seeded(&fake);
    let mut legacy_entries = serialize_entries(&original);
    legacy_entries
        .iter_mut()
        .find(|entry| entry["profile"]["mode"] == "rts")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("source");
    legacy_entries.push(serde_json::json!({ "profile": { "mode": "racing" } }));
    let storage = MemoryStorage::new([
        ("prefs_v1".to_owned(), r#"{"language":"en"}"#.to_owned()),
        (LEGACY_PROFILES_KEY.to_owned(), serde_json::to_string(&legacy_entries).unwrap()),
    ]);
    let file = Arc::new(FileProfileStore::in_dir(&dir.0));
    set_profile_store(file.clone());
    let app = start(storage.clone(), None);
    assert_eq!(loaded(&file), original);
    assert!(!storage.entries().contains_key(LEGACY_PROFILES_KEY));
    let bytes = fs::read(file.path()).unwrap();
    drop(app);
    // An NSH removal that did not reach disk can reappear at restart: the file wins.
    let stale_storage = memory(Some(&Profiles::new()), false);
    set_profile_store(Arc::new(FileProfileStore::in_dir(&dir.0)));
    let _app = start(stale_storage.clone(), None);
    assert_eq!(seen().rts.unwrap(), original[&(MODEL, "rts")]);
    assert!(!stale_storage.entries().contains_key(LEGACY_PROFILES_KEY));
    assert_eq!(fs::read(file.path()).unwrap(), bytes);
}

#[test]
fn failed_legacy_migration_preserves_legacy_key_and_completes_when_writable() -> Result<(), String> {
    let _env = Environment::acquire();
    let dir = TestDir::new();
    let fake = FakeMonitor::new(true);
    let original = seeded(&fake);
    let storage = memory(Some(&original), false);
    let legacy_text = storage.entries()[LEGACY_PROFILES_KEY].clone();
    let writer = QuotaAcceptingWriter::new(&dir.0);
    set_profile_store(writer.clone());
    let mut app = start(storage.clone(), None);
    assert_eq!(storage.entries()[LEGACY_PROFILES_KEY], legacy_text);
    assert!(!writer.file.path().exists());
    assert_eq!(seen().user.unwrap().profile, fake.profile());
    assert_eq!(sync(), ModeSync::Saved, "an identical live read is not durable yet");
    refresh(&mut app, &fake)?;
    assert_eq!(storage.entries()[LEGACY_PROFILES_KEY], legacy_text);
    writer.fail.store(false, Ordering::Relaxed);
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::Synced);
    assert!(!storage.entries().contains_key(LEGACY_PROFILES_KEY));
    let saved = loaded(&writer.file);
    assert_eq!(saved[&(MODEL, "user")].profile, fake.profile());
    assert_eq!(saved[&(MODEL, "rts")], original[&(MODEL, "rts")]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn unreadable_existing_profile_file_never_overwritten_on_live_read() -> Result<(), String> {
    let _env = Environment::acquire();
    let dir = TestDir::new();
    let fake = FakeMonitor::new(true);
    let file = Arc::new(FileProfileStore::in_dir(&dir.0));
    file.save(&seeded(&fake)).unwrap();
    let original = fs::read(file.path()).unwrap();
    let permissions = PermissionsGuard::restrict(file.path(), 0o000);
    if fs::read(file.path()).is_ok() {
        eprintln!("skipping unreadable-file assertions: this user can read mode 000");
        return Ok(());
    }
    set_profile_store(file.clone());
    let mut app = start(memory(None, false), None);
    assert_eq!(sync(), ModeSync::NotSaved);
    assert!(seen().user.is_none());
    assert_disk_error(&app);
    app.press("id:restore")?;
    assert_eq!(*RESTORED.lock().unwrap(), Some(Err(PersistFailed)));
    assert!(fake.published.lock().unwrap().is_none());
    drop(permissions);
    refresh(&mut app, &fake)?;
    assert_eq!(sync(), ModeSync::NotSaved, "the preserve-existing latch lasts until restart");
    assert_eq!(fs::read(file.path()).unwrap(), original);
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
fn ephemeral_test_marker_isolates_from_data_dir() -> Result<(), String> {
    let _env = Environment::acquire();
    let dir = TestDir::new();
    let fake = FakeMonitor::new(true);
    let file = FileProfileStore::in_dir(&dir.0);
    file.save(&seeded(&fake)).unwrap();
    let original = fs::read(file.path()).unwrap();
    fake.brightness(42);
    clear_profile_store();
    let storage = memory(None, true);
    let mut app = start(storage.clone(), Some(dir.0.clone()));
    assert!(seen().legacy_writer, "the marker must override the engine data directory");
    assert_eq!(seen().data_dir, Some(dir.0.clone()));
    assert_eq!(sync(), ModeSync::Synced);
    assert!(storage.entries().contains_key(LEGACY_PROFILES_KEY));
    assert_eq!(fs::read(dir.0.join(PROFILES_FILE_NAME)).unwrap(), original);
    // An explicit writer still has first priority, even in an ephemeral test.
    drop(app);
    let override_dir = TestDir::new();
    set_profile_store(Arc::new(FileProfileStore::in_dir(&override_dir.0)));
    app = start(memory(None, true), Some(dir.0.clone()));
    assert!(!seen().legacy_writer);
    assert!(override_dir.0.join(PROFILES_FILE_NAME).is_file());
    refresh(&mut app, &fake)?;
    assert_eq!(fs::read(file.path()).unwrap(), original);
    drop(app);
    // Without the marker or override, the same engine directory selects the native file.
    clear_profile_store();
    fake.backs_up.store(false, Ordering::Relaxed);
    let _app = start(memory(None, false), Some(dir.0.clone()));
    assert!(!seen().legacy_writer);
    assert_ne!(seen().user.unwrap().profile, fake.profile());
    assert_eq!(fs::read(file.path()).unwrap(), original);
    Ok(())
}
