//! Optional user-space `moncontrol` CLI installer (zero sudo / zero UAC).
//!
//! * **Unix (macOS / Linux)**: symlinks `$HOME/.local/bin/moncontrol` to the bundled CLI binary
//!   (copies it when the source is inside an ephemeral AppImage mount instead),
//!   using atomic no-clobber creation on fresh install, recording managed metadata in
//!   `$HOME/.local/share/moncontrol/cli-install.json`.
//! * **Windows**: copies `moncontrol.exe` into `%LOCALAPPDATA%\MonControl\bin\moncontrol.exe`,
//!   records a deterministic 128-bit FNV-1a hash and `added_to_path` ownership flag in
//!   `%LOCALAPPDATA%\MonControl\cli-install.json`, validates `HKCU\Environment\Path` registry
//!   type (`REG_SZ` / `REG_EXPAND_SZ` only) before mutation, and rolls back on failure.
//!
//! Never overwrites or removes foreign files or symlinks (`CliInstallStatus::Conflict` / `NotManaged`).

use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

/// Environment variable overriding bundled CLI binary discovery.
pub const ENV_CLI_BIN: &str = "MONCONTROL_CLI_BIN";

#[cfg(windows)]
const CLI_BIN_NAME: &str = "moncontrol.exe";
#[cfg(not(windows))]
const CLI_BIN_NAME: &str = "moncontrol";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliInstallStatus {
    NotInstalled {
        source: Option<PathBuf>,
        target: PathBuf,
    },
    Installed {
        source: PathBuf,
        target: PathBuf,
        on_path: bool,
    },
    /// A MonControl-managed copy that differs from the CLI bundled with this app (`source`);
    /// Update reinstalls it.
    UpdateAvailable {
        source: PathBuf,
        target: PathBuf,
        on_path: bool,
    },
    Conflict {
        target: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliInstallError {
    SourceMissing,
    Conflict { target: PathBuf },
    NotManaged { target: PathBuf },
    NoHomeDir,
    Io(String),
}

impl fmt::Display for CliInstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliInstallError::SourceMissing => write!(f, "bundled moncontrol CLI binary not found"),
            CliInstallError::Conflict { target } => {
                write!(
                    f,
                    "another file already exists at {} and was left untouched",
                    target.display()
                )
            }
            CliInstallError::NotManaged { target } => {
                write!(
                    f,
                    "{} is not managed by MonControl and was left untouched",
                    target.display()
                )
            }
            CliInstallError::NoHomeDir => write!(f, "could not locate user home directory"),
            CliInstallError::Io(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for CliInstallError {}

fn is_same_executable(candidate: &Path, current_exe: Option<&Path>) -> bool {
    let Some(cur) = current_exe else {
        return false;
    };

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(m1), Ok(m2)) = (std::fs::metadata(candidate), std::fs::metadata(cur))
            && m1.dev() == m2.dev()
            && m1.ino() == m2.ino()
        {
            return true;
        }
    }

    let c_cand = std::fs::canonicalize(candidate).unwrap_or_else(|_| candidate.to_path_buf());
    let c_cur = std::fs::canonicalize(cur).unwrap_or_else(|_| cur.to_path_buf());
    if c_cand == c_cur {
        return true;
    }

    #[cfg(any(target_os = "macos", windows))]
    {
        if c_cand
            .to_string_lossy()
            .eq_ignore_ascii_case(&c_cur.to_string_lossy())
        {
            return true;
        }
    }

    false
}

/// Locate the bundled `moncontrol` CLI executable, never returning `current_exe` itself.
pub fn find_cli_binary() -> Option<PathBuf> {
    let env_override = std::env::var_os(ENV_CLI_BIN);
    let current_exe = std::env::current_exe().ok();
    find_cli_binary_with(env_override.as_deref(), current_exe.as_deref())
}

pub fn find_cli_binary_with(
    env_override: Option<&OsStr>,
    current_exe: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(raw) = env_override
        && !raw.is_empty()
    {
        let p = PathBuf::from(raw);
        if p.is_file() && !is_same_executable(&p, current_exe) {
            return Some(p);
        }
    }

    let exe = current_exe?;
    if let Some(dir) = exe.parent() {
        let sibling = dir.join(CLI_BIN_NAME);
        if sibling.is_file() && !is_same_executable(&sibling, Some(exe)) {
            return Some(sibling);
        }
        // Windows uses bin/ to avoid the GUI/CLI case collision on NTFS.
        for sub in ["bin", "Helpers"] {
            let candidate = dir.join(sub).join(CLI_BIN_NAME);
            if candidate.is_file() && !is_same_executable(&candidate, Some(exe)) {
                return Some(candidate);
            }
        }
        // macOS app bundle: Contents/MacOS/moncontrol-app -> Contents/{Helpers,Resources}/moncontrol
        if let Some(contents) = dir.parent() {
            for sub in ["Helpers", "Resources"] {
                let candidate = contents.join(sub).join(CLI_BIN_NAME);
                if candidate.is_file() && !is_same_executable(&candidate, Some(exe)) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// The installer the Preferences page drives; tests replace it with a fake.
pub trait CliInstaller: Send + Sync {
    fn status(&self) -> CliInstallStatus;
    fn install(&self) -> Result<CliInstallStatus, CliInstallError>;
    fn uninstall(&self) -> Result<(), CliInstallError>;
}

static INSTALLER: RwLock<Option<Arc<dyn CliInstaller>>> = RwLock::new(None);

/// Replace the CLI installer for the whole process (tests use a fake one).
pub fn set_installer(installer: Arc<dyn CliInstaller>) {
    *INSTALLER.write().expect("installer lock") = Some(installer);
}

/// Remove a test override when its guard is dropped.
pub fn clear_installer() {
    *INSTALLER.write().expect("installer lock") = None;
}

fn installer_override() -> Option<Arc<dyn CliInstaller>> {
    INSTALLER.read().expect("installer lock").clone()
}

/// Inspect the current user-space CLI installation state.
pub fn status() -> CliInstallStatus {
    match installer_override() {
        Some(i) => i.status(),
        None => real_status(),
    }
}

/// Install the `moncontrol` CLI into the user-space bin directory.
pub fn install() -> Result<CliInstallStatus, CliInstallError> {
    match installer_override() {
        Some(i) => i.install(),
        None => real_install(),
    }
}

/// Remove a MonControl-managed CLI installation, refusing to touch foreign files.
pub fn uninstall() -> Result<(), CliInstallError> {
    match installer_override() {
        Some(i) => i.uninstall(),
        None => real_uninstall(),
    }
}

/// Whether an `UpdateAvailable` install is safe to refresh silently on app startup.
///
/// Windows managed installs are copies that become stale after an app upgrade.
/// Unix symlink installs already follow in-place upgrades; repointing a symlink
/// silently when another copy runs (e.g. from a mounted DMG, App Translocation, or
/// a dev build) would break the user's CLI once that temporary path disappears.
pub fn can_silent_update(status: &CliInstallStatus) -> bool {
    let CliInstallStatus::UpdateAvailable { target, .. } = status else {
        return false;
    };
    #[cfg(windows)]
    {
        let _ = target;
        true
    }
    #[cfg(unix)]
    {
        // Allow managed copies and test fakes with virtual targets, never symlinks.
        std::fs::symlink_metadata(target)
            .map(|metadata| !metadata.file_type().is_symlink())
            .unwrap_or(true)
    }
}

/// Refresh a stale managed copy on startup, without installing a new CLI or showing a toast.
pub fn maybe_silent_update_on_startup() {
    // A worktree build must never silently mutate the developer's real CLI installation.
    // Explicit installer overrides let headless tests exercise this same startup path.
    if cfg!(debug_assertions) && installer_override().is_none() {
        return;
    }
    if can_silent_update(&status()) {
        match install() {
            Ok(_) => log::info!("silently updated the managed moncontrol CLI"),
            Err(err) => log::warn!("could not update the managed moncontrol CLI: {err}"),
        }
    }
}

fn real_status() -> CliInstallStatus {
    let source = find_cli_binary();
    #[cfg(unix)]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let path_env = std::env::var_os("PATH");
        match home {
            Some(h) if !h.as_os_str().is_empty() => status_unix_with(
                source,
                &h,
                path_env.as_deref(),
                std::env::var_os("APPDIR").as_deref(),
            ),
            _ => CliInstallStatus::NotInstalled {
                source,
                target: PathBuf::from(".local/bin/moncontrol"),
            },
        }
    }
    #[cfg(windows)]
    {
        let local_app_data = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let path_env = windows_impl::RegUserPathStore
            .read_user_path()
            .ok()
            .flatten()
            .and_then(|(s, t)| validate_path_reg_type(t).ok().map(|_| s))
            .or_else(|| std::env::var("PATH").ok());
        match local_app_data {
            Some(dir) if !dir.as_os_str().is_empty() => {
                status_windows(source, &dir, path_env.as_deref())
            }
            _ => CliInstallStatus::NotInstalled {
                source,
                target: PathBuf::from(r"MonControl\bin\moncontrol.exe"),
            },
        }
    }
}

fn real_install() -> Result<CliInstallStatus, CliInstallError> {
    let source = find_cli_binary();
    #[cfg(unix)]
    {
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .ok_or(CliInstallError::NoHomeDir)?;
        let path_env = std::env::var_os("PATH");
        install_unix_with(
            source,
            &home,
            path_env.as_deref(),
            std::env::var_os("APPDIR").as_deref(),
        )
    }
    #[cfg(windows)]
    {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .ok_or(CliInstallError::NoHomeDir)?;
        install_windows_with_store(source, &local_app_data, &windows_impl::RegUserPathStore)
    }
}

fn real_uninstall() -> Result<(), CliInstallError> {
    #[cfg(unix)]
    {
        let home = std::env::var_os("HOME")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .ok_or(CliInstallError::NoHomeDir)?;
        let source = find_cli_binary();
        uninstall_unix(&home, source.as_deref())
    }
    #[cfg(windows)]
    {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .filter(|h| !h.is_empty())
            .map(PathBuf::from)
            .ok_or(CliInstallError::NoHomeDir)?;
        uninstall_windows_with_store(&local_app_data, &windows_impl::RegUserPathStore)
    }
}

/// Human-readable hint showing the bin directory to add to `PATH` when not yet present.
pub fn path_hint_dir(target: &Path) -> String {
    target
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| target.display().to_string())
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), CliInstallError> {
    static META_SEQ: AtomicU64 = AtomicU64::new(0);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| CliInstallError::Io(e.to_string()))?;
    }
    let data = serde_json::to_vec_pretty(value).map_err(|e| CliInstallError::Io(e.to_string()))?;
    let seq = META_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(
        ".cli-install.json.tmp.{}.{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(&tmp, &data).map_err(|e| CliInstallError::Io(e.to_string()))?;
    #[cfg(windows)]
    {
        // `std::fs::rename` does not overwrite an existing destination on Windows.
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
    }
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(CliInstallError::Io(err.to_string()));
    }
    Ok(())
}

// ---- Unix implementation ---------------------------------------------------------------

#[cfg(unix)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UnixInstallMeta {
    target: PathBuf,
    source: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exe_len: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exe_hash: Option<String>,
}

#[cfg(unix)]
fn unix_meta_path(home: &Path) -> PathBuf {
    home.join(".local")
        .join("share")
        .join("moncontrol")
        .join("cli-install.json")
}

#[cfg(unix)]
fn read_unix_meta(home: &Path) -> Option<UnixInstallMeta> {
    let raw = std::fs::read_to_string(unix_meta_path(home)).ok()?;
    serde_json::from_str(&raw).ok()
}

#[cfg(unix)]
fn write_unix_meta(home: &Path, meta: &UnixInstallMeta) -> Result<(), CliInstallError> {
    write_json_atomic(&unix_meta_path(home), meta)
}

#[cfg(unix)]
fn remove_unix_meta(home: &Path) {
    let _ = std::fs::remove_file(unix_meta_path(home));
}

#[cfg(unix)]
fn is_dir_on_path_unix(dir: &Path, path_env: Option<&OsStr>) -> bool {
    let Some(path_env) = path_env else {
        return false;
    };
    let canonical_dir = std::fs::canonicalize(dir).ok();
    for entry in std::env::split_paths(path_env) {
        if entry == dir {
            return true;
        }
        if let Some(ref c_dir) = canonical_dir
            && let Ok(c_entry) = std::fs::canonicalize(&entry)
            && &c_entry == c_dir
        {
            return true;
        }
    }
    false
}

#[cfg(unix)]
fn resolve_link_target(link_path: &Path, raw_dest: &Path) -> PathBuf {
    if raw_dest.is_absolute() {
        raw_dest.to_path_buf()
    } else if let Some(parent) = link_path.parent() {
        parent.join(raw_dest)
    } else {
        raw_dest.to_path_buf()
    }
}

#[cfg(unix)]
fn paths_match_unix(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b))
        && ca == cb
    {
        return true;
    }
    false
}

/// Returns `true` ONLY when `target` (a symlink pointing to `raw_dest`) matches the exact
/// recorded managed source in `$HOME/.local/share/moncontrol/cli-install.json`, or—when no
/// metadata file exists yet—matches the exact currently discovered bundled CLI source.
#[cfg(unix)]
fn is_managed_unix_symlink(
    target: &Path,
    raw_dest: &Path,
    home: &Path,
    discovered_source: Option<&Path>,
) -> bool {
    let resolved = resolve_link_target(target, raw_dest);
    if let Some(meta) = read_unix_meta(home) {
        return meta.exe_len.is_none()
            && meta.exe_hash.is_none()
            && paths_match_unix(&meta.target, target)
            && paths_match_unix(&resolved, &meta.source);
    }
    discovered_source.is_some_and(|src| paths_match_unix(&resolved, src))
}

#[cfg(unix)]
fn should_copy_unix(source: &Path, appdir: Option<&OsStr>) -> bool {
    let Some(appdir) = appdir.filter(|p| !p.is_empty()) else {
        return false;
    };
    // Canonical paths prevent a sibling prefix or a symlink escaping APPDIR from matching.
    match (std::fs::canonicalize(source), std::fs::canonicalize(appdir)) {
        (Ok(source), Ok(appdir)) => source.starts_with(appdir),
        _ => false,
    }
}

#[cfg(unix)]
fn is_managed_unix_copy(target: &Path, home: &Path) -> bool {
    let Some(meta) = read_unix_meta(home) else {
        return false;
    };
    if !paths_match_unix(&meta.target, target)
        || !std::fs::symlink_metadata(target).is_ok_and(|m| m.file_type().is_file())
    {
        return false;
    }
    match (meta.exe_len, meta.exe_hash, fnv1a_128_file(target)) {
        (Some(len), Some(hash), Ok(actual)) => actual == (len, hash),
        _ => false,
    }
}

#[cfg(unix)]
pub fn status_unix(
    source: Option<PathBuf>,
    home: &Path,
    path_env: Option<&OsStr>,
) -> CliInstallStatus {
    status_unix_with(source, home, path_env, None)
}

#[cfg(unix)]
pub fn status_unix_with(
    source: Option<PathBuf>,
    home: &Path,
    path_env: Option<&OsStr>,
    appdir: Option<&OsStr>,
) -> CliInstallStatus {
    let bin_dir = home.join(".local").join("bin");
    let target = bin_dir.join("moncontrol");
    match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            CliInstallStatus::NotInstalled { source, target }
        }
        Err(_) => CliInstallStatus::Conflict { target },
        Ok(meta) if meta.file_type().is_file() => {
            if !is_managed_unix_copy(&target, home) {
                return CliInstallStatus::Conflict { target };
            }
            let on_path = is_dir_on_path_unix(&bin_dir, path_env);
            match source.filter(|s| s.is_file()) {
                Some(source) if differs_from_bundled(&target, &source) => {
                    CliInstallStatus::UpdateAvailable { source, target, on_path }
                }
                source => CliInstallStatus::Installed {
                    source: source
                        .or_else(|| read_unix_meta(home).map(|m| m.source))
                        .unwrap_or_else(|| target.clone()),
                    target,
                    on_path,
                },
            }
        }
        Ok(meta) => {
            if !meta.file_type().is_symlink() {
                return CliInstallStatus::Conflict { target };
            }
            let Ok(raw_dest) = std::fs::read_link(&target) else {
                return CliInstallStatus::Conflict { target };
            };
            if !is_managed_unix_symlink(&target, &raw_dest, home, source.as_deref()) {
                return CliInstallStatus::Conflict { target };
            }
            let resolved = resolve_link_target(&target, &raw_dest);
            if !resolved.is_file() {
                // Dangling managed symlink: offer reinstall to repair it atomically.
                return CliInstallStatus::NotInstalled { source, target };
            }
            let on_path = is_dir_on_path_unix(&bin_dir, path_env);
            match source.filter(|s| s.is_file()) {
                Some(source)
                    if should_copy_unix(&resolved, appdir)
                        || (!paths_match_unix(&resolved, &source)
                            && differs_from_bundled(&resolved, &source)) =>
                {
                    CliInstallStatus::UpdateAvailable { source, target, on_path }
                }
                _ => CliInstallStatus::Installed { source: resolved, target, on_path },
            }
        }
    }
}

#[cfg(unix)]
pub fn install_unix(
    source: Option<PathBuf>,
    home: &Path,
    path_env: Option<&OsStr>,
) -> Result<CliInstallStatus, CliInstallError> {
    install_unix_with(source, home, path_env, None)
}

/// Create a new entry without clobbering anything. Remove only a copy we actually created
/// if copying, permissions, or hashing fails.
#[cfg(unix)]
fn create_unix_entry(
    source: &Path,
    target: &Path,
    copy: bool,
) -> Result<Option<(u64, String)>, CliInstallError> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};

    let conflict_or_io = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::AlreadyExists {
            CliInstallError::Conflict { target: target.to_path_buf() }
        } else {
            CliInstallError::Io(e.to_string())
        }
    };
    if !copy {
        symlink(source, target).map_err(conflict_or_io)?;
        return Ok(None);
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o755)
        .open(target)
        .map_err(conflict_or_io)?;
    let result = (|| {
        let mut input = std::fs::File::open(source)?;
        std::io::copy(&mut input, &mut file)?;
        file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        file.sync_all()
    })();
    let result = result
        .map_err(|e: std::io::Error| CliInstallError::Io(e.to_string()))
        .and_then(|()| fnv1a_128_file(target).map(Some));
    if result.is_err() {
        let _ = std::fs::remove_file(target);
    }
    result
}

#[cfg(unix)]
pub fn install_unix_with(
    source: Option<PathBuf>,
    home: &Path,
    path_env: Option<&OsStr>,
    appdir: Option<&OsStr>,
) -> Result<CliInstallStatus, CliInstallError> {
    install_unix_using(source, home, path_env, appdir, write_unix_meta)
}

#[cfg(unix)]
fn install_unix_using(
    source: Option<PathBuf>,
    home: &Path,
    path_env: Option<&OsStr>,
    appdir: Option<&OsStr>,
    write_meta: impl Fn(&Path, &UnixInstallMeta) -> Result<(), CliInstallError>,
) -> Result<CliInstallStatus, CliInstallError> {
    use std::os::unix::fs::symlink;
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    let Some(source) = source.filter(|p| p.is_file()) else {
        return Err(CliInstallError::SourceMissing);
    };
    let source = std::fs::canonicalize(&source).unwrap_or(source);
    let bin_dir = home.join(".local").join("bin");
    let target = bin_dir.join("moncontrol");

    std::fs::create_dir_all(&bin_dir).map_err(|e| CliInstallError::Io(e.to_string()))?;

    let is_fresh = match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => return Err(CliInstallError::Io(e.to_string())),
        Ok(meta) => {
            let managed = is_managed_unix_copy(&target, home)
                || (meta.file_type().is_symlink()
                && std::fs::read_link(&target)
                    .ok()
                    .is_some_and(|dest| is_managed_unix_symlink(&target, &dest, home, Some(&source))));
            if !managed {
                return Err(CliInstallError::Conflict { target });
            }
            false
        }
    };

    let copy = should_copy_unix(&source, appdir);
    let mut meta = UnixInstallMeta {
        target: target.clone(),
        source: source.clone(),
        exe_len: None,
        exe_hash: None,
    };

    if is_fresh {
        // Atomic no-clobber creation on fresh install so a concurrent foreign file is never overwritten.
        if let Some((len, hash)) = create_unix_entry(&source, &target, copy)? {
            meta.exe_len = Some(len);
            meta.exe_hash = Some(hash);
        }
        if let Err(err) = write_meta(home, &meta) {
            let _ = std::fs::remove_file(&target);
            return Err(err);
        }
    } else {
        // Stage the new entry and retain the original inode/link for metadata rollback.
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = bin_dir.join(format!(".moncontrol.tmp.{}.{seq}", std::process::id()));
        let backup = bin_dir.join(format!(".moncontrol.backup.{}.{seq}", std::process::id()));
        if let Some((len, hash)) = create_unix_entry(&source, &tmp, copy)? {
            meta.exe_len = Some(len);
            meta.exe_hash = Some(hash);
        }
        let saved = if let Ok(raw_dest) = std::fs::read_link(&target) {
            symlink(raw_dest, &backup)
        } else {
            std::fs::hard_link(&target, &backup)
        };
        if let Err(err) = saved {
            let _ = std::fs::remove_file(&tmp);
            return Err(CliInstallError::Io(err.to_string()));
        }
        if let Err(err) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            let _ = std::fs::remove_file(&backup);
            return Err(CliInstallError::Io(err.to_string()));
        }
        if let Err(err) = write_meta(home, &meta) {
            if let Err(restore) = std::fs::rename(&backup, &target) {
                return Err(CliInstallError::Io(format!(
                    "{err}; restoring CLI failed: {restore}; backup retained at {}",
                    backup.display()
                )));
            }
            return Err(err);
        }
        let _ = std::fs::remove_file(&backup);
    }

    Ok(CliInstallStatus::Installed {
        source,
        target,
        on_path: is_dir_on_path_unix(&bin_dir, path_env),
    })
}

#[cfg(unix)]
pub fn uninstall_unix(home: &Path, discovered_source: Option<&Path>) -> Result<(), CliInstallError> {
    let target = home.join(".local").join("bin").join("moncontrol");
    match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            remove_unix_meta(home);
            Ok(())
        }
        Err(e) => Err(CliInstallError::Io(e.to_string())),
        Ok(meta) => {
            let managed = is_managed_unix_copy(&target, home)
                || (meta.file_type().is_symlink()
                && std::fs::read_link(&target).ok().is_some_and(|dest| {
                    is_managed_unix_symlink(&target, &dest, home, discovered_source)
                }));
            if !managed {
                return Err(CliInstallError::NotManaged { target });
            }
            std::fs::remove_file(&target).map_err(|e| CliInstallError::Io(e.to_string()))?;
            remove_unix_meta(home);
            Ok(())
        }
    }
}

// ---- Windows pure helpers (compiled & unit-tested on all platforms) --------------------

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct WindowsInstallMeta {
    target: PathBuf,
    source: PathBuf,
    exe_len: u64,
    exe_hash: String,
    added_to_path: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RegPathType {
    Sz,
    ExpandSz,
    Other(u32),
}

#[cfg_attr(not(windows), allow(dead_code))]
trait WindowsPathStore {
    fn read_user_path(&self) -> Result<Option<(String, RegPathType)>, CliInstallError>;
    fn write_user_path(&self, value: &str, reg_type: RegPathType) -> Result<(), CliInstallError>;
}

#[cfg_attr(not(windows), allow(dead_code))]
fn validate_path_reg_type(reg_type: RegPathType) -> Result<RegPathType, CliInstallError> {
    match reg_type {
        RegPathType::Sz | RegPathType::ExpandSz => Ok(reg_type),
        RegPathType::Other(raw) => Err(CliInstallError::Io(format!(
            "HKCU\\Environment\\Path has unsupported registry value type ({raw}); refusing to modify PATH"
        ))),
    }
}

/// Whether `installed` is a different file from `bundled`: lengths first, contents (hash) only
/// when the lengths match. An unreadable bundled file can't be told apart, so it is not different.
fn differs_from_bundled(installed: &Path, bundled: &Path) -> bool {
    let (Ok(a), Ok(b)) = (std::fs::metadata(installed), std::fs::metadata(bundled)) else {
        return false;
    };
    if a.len() != b.len() {
        return true;
    }
    match (fnv1a_128_file(installed), fnv1a_128_file(bundled)) {
        (Ok(x), Ok(y)) => x != y,
        (Err(_), Ok(_)) => true,
        _ => false,
    }
}

fn fnv1a_128_file(path: &Path) -> Result<(u64, String), CliInstallError> {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut file = std::fs::File::open(path).map_err(|e| CliInstallError::Io(e.to_string()))?;
    let mut hash = OFFSET_BASIS;
    let mut total_len: u64 = 0;
    let mut buf = [0u8; 16 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| CliInstallError::Io(e.to_string()))?;
        if n == 0 {
            break;
        }
        total_len += n as u64;
        for &b in &buf[..n] {
            hash ^= u128::from(b);
            hash = hash.wrapping_mul(PRIME);
        }
    }
    Ok((total_len, format!("{hash:032x}")))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn windows_meta_path(local_app_data: &Path) -> PathBuf {
    local_app_data.join("MonControl").join("cli-install.json")
}

#[cfg_attr(not(windows), allow(dead_code))]
fn read_windows_meta(local_app_data: &Path) -> Option<WindowsInstallMeta> {
    let raw = std::fs::read_to_string(windows_meta_path(local_app_data)).ok()?;
    serde_json::from_str(&raw).ok()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn write_windows_meta(
    local_app_data: &Path,
    meta: &WindowsInstallMeta,
) -> Result<(), CliInstallError> {
    write_json_atomic(&windows_meta_path(local_app_data), meta)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn remove_windows_meta(local_app_data: &Path) {
    let _ = std::fs::remove_file(windows_meta_path(local_app_data));
}

#[cfg_attr(not(windows), allow(dead_code))]
fn normalize_windows_dir(s: &str) -> String {
    s.trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn is_dir_on_windows_path(dir: &str, path_env: Option<&str>) -> bool {
    let Some(path_env) = path_env else {
        return false;
    };
    let needle = normalize_windows_dir(dir);
    if needle.is_empty() {
        return false;
    }
    path_env
        .split(';')
        .any(|part| !part.trim().is_empty() && normalize_windows_dir(part) == needle)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn add_windows_path_entry(current: &str, dir: &str) -> (String, bool) {
    if is_dir_on_windows_path(dir, Some(current)) {
        return (current.to_owned(), false);
    }
    let trimmed = current.trim_end_matches(';');
    let updated = if trimmed.is_empty() {
        dir.to_owned()
    } else {
        format!("{trimmed};{dir}")
    };
    (updated, true)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn remove_windows_path_entry(current: &str, dir: &str) -> (String, bool) {
    let needle = normalize_windows_dir(dir);
    let mut removed = false;
    let kept: Vec<&str> = current
        .split(';')
        .filter(|part| {
            if !part.trim().is_empty() && normalize_windows_dir(part) == needle {
                removed = true;
                false
            } else {
                !part.is_empty()
            }
        })
        .collect();
    (kept.join(";"), removed)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn is_managed_windows_exe(target: &Path, meta: &WindowsInstallMeta) -> bool {
    let Ok(fs_meta) = std::fs::symlink_metadata(target) else {
        return false;
    };
    if !fs_meta.file_type().is_file() {
        return false;
    }
    if normalize_windows_dir(&meta.target.to_string_lossy())
        != normalize_windows_dir(&target.to_string_lossy())
    {
        return false;
    }
    matches!(
        fnv1a_128_file(target),
        Ok((len, hash)) if len == meta.exe_len && hash == meta.exe_hash
    )
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn status_windows(
    source: Option<PathBuf>,
    local_app_data: &Path,
    path_env: Option<&str>,
) -> CliInstallStatus {
    let bin_dir = local_app_data.join("MonControl").join("bin");
    let target = bin_dir.join("moncontrol.exe");
    match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            CliInstallStatus::NotInstalled { source, target }
        }
        Err(_) => CliInstallStatus::Conflict { target },
        Ok(fs_meta) => {
            if !fs_meta.file_type().is_file() {
                return CliInstallStatus::Conflict { target };
            }
            let Some(meta) = read_windows_meta(local_app_data) else {
                return CliInstallStatus::Conflict { target };
            };
            if !is_managed_windows_exe(&target, &meta) {
                return CliInstallStatus::Conflict { target };
            }
            let on_path = is_dir_on_windows_path(&bin_dir.to_string_lossy(), path_env);
            match source.filter(|s| s.is_file()) {
                Some(source) if differs_from_bundled(&target, &source) => {
                    CliInstallStatus::UpdateAvailable { source, target, on_path }
                }
                _ => CliInstallStatus::Installed { source: meta.source, target, on_path },
            }
        }
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn copy_exe_no_clobber(source: &Path, target: &Path) -> Result<(), CliInstallError> {
    use std::fs::OpenOptions;
    let mut src = std::fs::File::open(source).map_err(|e| CliInstallError::Io(e.to_string()))?;
    let mut dst = match OpenOptions::new().write(true).create_new(true).open(target) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(CliInstallError::Conflict {
                target: target.to_path_buf(),
            });
        }
        Err(e) => return Err(CliInstallError::Io(e.to_string())),
    };
    if let Err(err) = std::io::copy(&mut src, &mut dst) {
        drop(dst);
        let _ = std::fs::remove_file(target);
        return Err(CliInstallError::Io(err.to_string()));
    }
    Ok(())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn install_windows_with_store<S: WindowsPathStore>(
    source: Option<PathBuf>,
    local_app_data: &Path,
    path_store: &S,
) -> Result<CliInstallStatus, CliInstallError> {
    let Some(source) = source.filter(|p| p.is_file()) else {
        return Err(CliInstallError::SourceMissing);
    };
    let source = std::fs::canonicalize(&source).unwrap_or(source);
    let bin_dir = local_app_data.join("MonControl").join("bin");
    let target = bin_dir.join("moncontrol.exe");

    let prev_meta = read_windows_meta(local_app_data);
    let is_fresh = match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => return Err(CliInstallError::Io(e.to_string())),
        Ok(fs_meta) => {
            let managed = fs_meta.file_type().is_file()
                && prev_meta
                    .as_ref()
                    .is_some_and(|m| is_managed_windows_exe(&target, m));
            if !managed {
                return Err(CliInstallError::Conflict { target });
            }
            false
        }
    };

    // Validate HKCU\Environment\Path registry type BEFORE mutating disk or registry.
    let (current_path, reg_type) = match path_store.read_user_path()? {
        Some((val, raw_type)) => (val, validate_path_reg_type(raw_type)?),
        None => (String::new(), RegPathType::ExpandSz),
    };
    let dir_str = bin_dir.to_string_lossy();
    let (updated_path, need_path_write) = add_windows_path_entry(&current_path, &dir_str);
    let added_to_path =
        need_path_write || prev_meta.as_ref().is_some_and(|m| m.added_to_path);

    std::fs::create_dir_all(&bin_dir).map_err(|e| CliInstallError::Io(e.to_string()))?;

    let backup_bytes = if is_fresh {
        copy_exe_no_clobber(&source, &target)?;
        None
    } else {
        let old = std::fs::read(&target).map_err(|e| CliInstallError::Io(e.to_string()))?;
        std::fs::copy(&source, &target).map_err(|e| CliInstallError::Io(e.to_string()))?;
        Some(old)
    };

    let rollback_exe = |backup: Option<&[u8]>| {
        if let Some(old) = backup {
            let _ = std::fs::write(&target, old);
        } else {
            let _ = std::fs::remove_file(&target);
        }
    };

    let (exe_len, exe_hash) = match fnv1a_128_file(&target) {
        Ok(pair) => pair,
        Err(err) => {
            rollback_exe(backup_bytes.as_deref());
            return Err(err);
        }
    };

    if need_path_write
        && let Err(err) = path_store.write_user_path(&updated_path, reg_type)
    {
        rollback_exe(backup_bytes.as_deref());
        return Err(err);
    }

    let meta = WindowsInstallMeta {
        target: target.clone(),
        source: source.clone(),
        exe_len,
        exe_hash,
        added_to_path,
    };
    if let Err(err) = write_windows_meta(local_app_data, &meta) {
        if need_path_write {
            let _ = path_store.write_user_path(&current_path, reg_type);
        }
        rollback_exe(backup_bytes.as_deref());
        return Err(err);
    }

    Ok(CliInstallStatus::Installed {
        source,
        target,
        on_path: true,
    })
}

#[cfg_attr(not(windows), allow(dead_code))]
fn uninstall_windows_with_store<S: WindowsPathStore>(
    local_app_data: &Path,
    path_store: &S,
) -> Result<(), CliInstallError> {
    let bin_dir = local_app_data.join("MonControl").join("bin");
    let target = bin_dir.join("moncontrol.exe");
    let meta = read_windows_meta(local_app_data);

    let exe_exists = match std::fs::symlink_metadata(&target) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => return Err(CliInstallError::Io(e.to_string())),
        Ok(fs_meta) => {
            let managed = fs_meta.file_type().is_file()
                && meta
                    .as_ref()
                    .is_some_and(|m| is_managed_windows_exe(&target, m));
            if !managed {
                return Err(CliInstallError::NotManaged { target });
            }
            true
        }
    };

    // Only remove `%LOCALAPPDATA%\MonControl\bin` from PATH when MonControl added it.
    // Validate & update PATH BEFORE removing the managed exe so failures stay cleanly retryable.
    if meta.as_ref().is_some_and(|m| m.added_to_path)
        && let Some((current_path, raw_type)) = path_store.read_user_path()?
    {
        let reg_type = validate_path_reg_type(raw_type)?;
        let (updated, changed) =
            remove_windows_path_entry(&current_path, &bin_dir.to_string_lossy());
        if changed {
            path_store.write_user_path(&updated, reg_type)?;
        }
    }

    if exe_exists {
        std::fs::remove_file(&target).map_err(|e| CliInstallError::Io(e.to_string()))?;
    }
    remove_windows_meta(local_app_data);
    Ok(())
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    pub(super) struct RegUserPathStore;

    fn to_wide_nul(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    struct RegKeyGuard(HKEY);
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            // SAFETY: handle was returned by RegOpenKeyExW.
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }

    fn open_env_key(access: u32) -> Result<RegKeyGuard, CliInstallError> {
        let subkey = to_wide_nul("Environment");
        let mut hkey: HKEY = std::ptr::null_mut();
        // SAFETY: valid HKEY_CURRENT_USER and nul-terminated UTF-16 subkey.
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, access, &mut hkey) };
        if rc != ERROR_SUCCESS {
            return Err(CliInstallError::Io(format!(
                "RegOpenKeyExW(HKCU\\Environment) failed with error {rc}"
            )));
        }
        Ok(RegKeyGuard(hkey))
    }

    fn broadcast_env_change() {
        let env_wide = to_wide_nul("Environment");
        let mut result: usize = 0;
        // SAFETY: broadcasting standard WM_SETTINGCHANGE with nul-terminated "Environment".
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                env_wide.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                5000,
                &mut result,
            );
        }
    }

    impl WindowsPathStore for RegUserPathStore {
        fn read_user_path(&self) -> Result<Option<(String, RegPathType)>, CliInstallError> {
            let key = open_env_key(KEY_READ)?;
            let name = to_wide_nul("Path");
            let mut reg_type: REG_VALUE_TYPE = 0;
            let mut byte_len: u32 = 0;
            // SAFETY: querying required buffer size for HKCU\Environment\Path.
            let rc = unsafe {
                RegQueryValueExW(
                    key.0,
                    name.as_ptr(),
                    std::ptr::null_mut(),
                    &mut reg_type,
                    std::ptr::null_mut(),
                    &mut byte_len,
                )
            };
            if rc == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            if rc != ERROR_SUCCESS {
                return Err(CliInstallError::Io(format!(
                    "RegQueryValueExW(Path) failed with error {rc}"
                )));
            }
            let mapped_type = match reg_type {
                REG_SZ => RegPathType::Sz,
                REG_EXPAND_SZ => RegPathType::ExpandSz,
                other => return Ok(Some((String::new(), RegPathType::Other(other)))),
            };
            let mut buf = vec![0u8; byte_len as usize];
            // SAFETY: buffer is sized to byte_len.
            let rc = unsafe {
                RegQueryValueExW(
                    key.0,
                    name.as_ptr(),
                    std::ptr::null_mut(),
                    &mut reg_type,
                    buf.as_mut_ptr(),
                    &mut byte_len,
                )
            };
            if rc != ERROR_SUCCESS {
                return Err(CliInstallError::Io(format!(
                    "RegQueryValueExW(Path) data read failed with error {rc}"
                )));
            }
            let words: Vec<u16> = buf[..byte_len as usize]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let trimmed = match words.iter().position(|&w| w == 0) {
                Some(pos) => &words[..pos],
                None => &words,
            };
            Ok(Some((String::from_utf16_lossy(trimmed), mapped_type)))
        }

        fn write_user_path(&self, value: &str, reg_type: RegPathType) -> Result<(), CliInstallError> {
            let win_type = match validate_path_reg_type(reg_type)? {
                RegPathType::Sz => REG_SZ,
                RegPathType::ExpandSz => REG_EXPAND_SZ,
                RegPathType::Other(_) => unreachable!("validated above"),
            };
            let key = open_env_key(KEY_WRITE)?;
            let name = to_wide_nul("Path");
            let wide = to_wide_nul(value);
            let byte_len = (wide.len() * std::mem::size_of::<u16>()) as u32;
            // SAFETY: valid nul-terminated UTF-16 buffer and matching byte length.
            let rc = unsafe {
                RegSetValueExW(
                    key.0,
                    name.as_ptr(),
                    0,
                    win_type,
                    wide.as_ptr().cast::<u8>(),
                    byte_len,
                )
            };
            if rc != ERROR_SUCCESS {
                return Err(CliInstallError::Io(format!(
                    "RegSetValueExW(Path) failed with error {rc}"
                )));
            }
            broadcast_env_change();
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct TestDir(PathBuf);

    impl TestDir {
        fn new(tag: &str) -> Self {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let id = SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "moncontrol-cli-install-{tag}-{}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn source_discovery_windows_bin_subdir_and_linux_appdir() {
        let dir = TestDir::new("packaged-discovery");
        let app = dir.0.join("MonControl");
        std::fs::create_dir_all(app.join("bin")).unwrap();
        std::fs::create_dir_all(app.join("Helpers")).unwrap();
        let exe = app.join(if cfg!(windows) { "MonControl.exe" } else { "MonControl" });
        std::fs::write(&exe, b"gui").unwrap();
        let cli = app.join("bin").join(CLI_BIN_NAME);
        let helper = app.join("Helpers").join(CLI_BIN_NAME);
        std::fs::write(&cli, b"cli").unwrap();
        std::fs::write(&helper, b"helper").unwrap();
        assert_eq!(find_cli_binary_with(None, Some(&exe)), Some(cli.clone()));

        // Every new candidate must reject the app itself, including hard links.
        std::fs::remove_file(&cli).unwrap();
        std::fs::hard_link(&exe, &cli).unwrap();
        #[cfg(unix)]
        assert_eq!(find_cli_binary_with(None, Some(&exe)), Some(helper.clone()));
        std::fs::remove_file(&cli).unwrap();
        assert_eq!(find_cli_binary_with(None, Some(&exe)), Some(helper));

        let appdir_bin = dir.0.join("MonControl.AppDir/usr/bin");
        std::fs::create_dir_all(&appdir_bin).unwrap();
        // Use a non-colliding test name on case-insensitive macOS/Windows test volumes.
        let gui = appdir_bin.join(if cfg!(target_os = "linux") {
            "MonControl"
        } else {
            "moncontrol-app"
        });
        let cli = appdir_bin.join(CLI_BIN_NAME);
        std::fs::write(&gui, b"gui").unwrap();
        std::fs::write(&cli, b"cli").unwrap();
        assert_eq!(find_cli_binary_with(None, Some(&gui)), Some(cli));
    }

    #[cfg(unix)]
    #[test]
    fn unix_appimage_copy_install_survives_unmount_updates_and_protects_foreign_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let dir = TestDir::new("appimage");
        let home = dir.0.join("home");
        let mount = dir.0.join("mount");
        let source = mount.join("usr/bin/moncontrol");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, b"v1").unwrap();
        let target = home.join(".local/bin/moncontrol");
        let appdir = Some(mount.as_os_str());
        let path = home.join(".local/bin");
        let path_env = Some(path.as_os_str());
        assert!(should_copy_unix(&source, appdir));
        assert!(!should_copy_unix(&source, None));
        let outside = dir.0.join("mount-other/moncontrol");
        std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
        std::fs::write(&outside, b"outside").unwrap();
        assert!(!should_copy_unix(&outside, appdir));
        let escape = mount.join("escape");
        symlink(&outside, &escape).unwrap();
        assert!(!should_copy_unix(&escape, appdir));

        assert!(matches!(
            install_unix_with(Some(source.clone()), &home, path_env, appdir).unwrap(),
            CliInstallStatus::Installed { on_path: true, .. }
        ));
        assert!(!std::fs::symlink_metadata(&target).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o755);
        assert!(is_managed_unix_copy(&target, &home));
        std::fs::remove_dir_all(&mount).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"v1");
        assert!(matches!(
            status_unix_with(None, &home, path_env, None),
            CliInstallStatus::Installed { .. }
        ));

        // A different mount and same-length replacement exercise hashing, not just size.
        let mount2 = dir.0.join("mount2");
        let source2 = mount2.join("usr/bin/moncontrol");
        std::fs::create_dir_all(source2.parent().unwrap()).unwrap();
        std::fs::write(&source2, b"v2").unwrap();
        let appdir2 = Some(mount2.as_os_str());
        assert!(matches!(
            status_unix_with(Some(source2.clone()), &home, path_env, appdir2),
            CliInstallStatus::UpdateAvailable { .. }
        ));
        install_unix_with(Some(source2.clone()), &home, path_env, appdir2).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"v2");

        // copy -> symlink, then a legacy metadata record -> copy migration.
        install_unix(Some(outside.clone()), &home, path_env).unwrap();
        assert!(std::fs::symlink_metadata(&target).unwrap().file_type().is_symlink());
        install_unix(Some(source2.clone()), &home, path_env).unwrap();
        let legacy = serde_json::json!({ "source": source2, "target": target });
        std::fs::write(unix_meta_path(&home), serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert!(matches!(
            status_unix_with(Some(source2.clone()), &home, path_env, appdir2),
            CliInstallStatus::UpdateAvailable { .. }
        ));
        install_unix_with(Some(source2.clone()), &home, path_env, appdir2).unwrap();
        assert!(is_managed_unix_copy(&target, &home));

        std::fs::write(&target, b"xx").unwrap();
        assert_eq!(
            status_unix_with(Some(source2.clone()), &home, path_env, appdir2),
            CliInstallStatus::Conflict { target: target.clone() }
        );
        assert_eq!(
            install_unix_with(Some(source2.clone()), &home, path_env, appdir2),
            Err(CliInstallError::Conflict { target: target.clone() })
        );
        assert_eq!(
            uninstall_unix(&home, Some(&source2)),
            Err(CliInstallError::NotManaged { target: target.clone() })
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"xx");

        std::fs::remove_file(&target).unwrap();
        remove_unix_meta(&home);
        std::fs::write(&target, b"foreign").unwrap();
        assert!(matches!(
            install_unix_with(Some(source2.clone()), &home, path_env, appdir2),
            Err(CliInstallError::Conflict { .. })
        ));
        assert!(matches!(uninstall_unix(&home, None), Err(CliInstallError::NotManaged { .. })));
        assert_eq!(std::fs::read(&target).unwrap(), b"foreign");
        std::fs::remove_file(&target).unwrap();

        install_unix_with(Some(source2), &home, path_env, appdir2).unwrap();
        std::fs::remove_dir_all(&mount2).unwrap();
        uninstall_unix(&home, None).unwrap();
        assert!(!target.exists());

        // Metadata failure must roll back even a successfully copied fresh executable.
        let broken_home = dir.0.join("broken-home");
        std::fs::create_dir_all(broken_home.join(".local/share")).unwrap();
        std::fs::write(broken_home.join(".local/share/moncontrol"), b"not a directory").unwrap();
        assert!(install_unix_with(
            Some(outside.clone()), &broken_home, None, Some(dir.0.as_os_str())
        ).is_err());
        assert!(!broken_home.join(".local/bin/moncontrol").exists());
    }

    #[cfg(unix)]
    #[test]
    fn unix_managed_updates_restore_the_original_entry_when_metadata_fails() {
        for (old_copy, new_copy) in [(false, true), (true, true), (true, false)] {
            let dir = TestDir::new("unix-rollback");
            let home = dir.0.join("home");
            let mount = dir.0.join("mount");
            std::fs::create_dir_all(&mount).unwrap();
            let old = mount.join("v1");
            let new = mount.join("v2");
            std::fs::write(&old, b"original").unwrap();
            std::fs::write(&new, b"replacement").unwrap();
            install_unix_with(
                Some(old.clone()), &home, None, old_copy.then_some(mount.as_os_str()),
            ).unwrap();
            let target = home.join(".local/bin/moncontrol");
            let before = std::fs::read(unix_meta_path(&home)).unwrap();
            let expected = CliInstallError::Io("injected metadata failure".into());
            assert_eq!(
                install_unix_using(
                    Some(new), &home, None, new_copy.then_some(mount.as_os_str()),
                    |_, _| Err(expected.clone()),
                ),
                Err(expected)
            );
            assert_eq!(std::fs::read(&target).unwrap(), b"original");
            assert_eq!(std::fs::read(unix_meta_path(&home)).unwrap(), before);
            assert_eq!(
                std::fs::symlink_metadata(&target).unwrap().file_type().is_file(),
                old_copy
            );
            if old_copy {
                assert!(is_managed_unix_copy(&target, &home));
            } else {
                assert!(paths_match_unix(&std::fs::read_link(&target).unwrap(), &old));
            }
            assert_eq!(std::fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
        }
    }

    #[test]
    fn source_discovery_env_sibling_bundle_and_excludes_current_exe() {
        let dir = TestDir::new("discover");

        // 1. Env override wins over sibling.
        let env_bin = dir.0.join("override").join(CLI_BIN_NAME);
        std::fs::create_dir_all(env_bin.parent().unwrap()).unwrap();
        std::fs::write(&env_bin, b"env").unwrap();

        let sibling_dir = dir.0.join("app");
        std::fs::create_dir_all(&sibling_dir).unwrap();
        let fake_exe = sibling_dir.join("moncontrol-app");
        let sibling_bin = sibling_dir.join(CLI_BIN_NAME);
        std::fs::write(&sibling_bin, b"sibling").unwrap();

        assert_eq!(
            find_cli_binary_with(Some(env_bin.as_os_str()), Some(&fake_exe)),
            Some(env_bin.clone())
        );
        assert_eq!(
            find_cli_binary_with(None, Some(&fake_exe)),
            Some(sibling_bin.clone())
        );

        // 2. Excludes current_exe itself (both direct match and via env override).
        assert_eq!(find_cli_binary_with(None, Some(&sibling_bin)), None);
        assert_eq!(
            find_cli_binary_with(Some(sibling_bin.as_os_str()), Some(&sibling_bin)),
            None
        );

        // 3. On case-insensitive macOS/Windows, a differently-cased current_exe (e.g. MonControl)
        //    must NOT match itself as sibling `moncontrol`, and falls through to Helpers.
        let bundle_macos = dir.0.join("MonControl.app/Contents/MacOS");
        let bundle_helpers = dir.0.join("MonControl.app/Contents/Helpers");
        let bundle_resources = dir.0.join("MonControl.app/Contents/Resources");
        std::fs::create_dir_all(&bundle_macos).unwrap();
        std::fs::create_dir_all(&bundle_resources).unwrap();
        let bundle_exe = bundle_macos.join("MonControl");
        std::fs::write(&bundle_exe, b"gui-app-binary").unwrap();
        let res_bin = bundle_resources.join(CLI_BIN_NAME);
        std::fs::write(&res_bin, b"res").unwrap();
        assert_eq!(
            find_cli_binary_with(None, Some(&bundle_exe)),
            Some(res_bin)
        );

        std::fs::create_dir_all(&bundle_helpers).unwrap();
        let helper_bin = bundle_helpers.join(CLI_BIN_NAME);
        std::fs::write(&helper_bin, b"helper").unwrap();
        assert_eq!(
            find_cli_binary_with(None, Some(&bundle_exe)),
            Some(helper_bin)
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_install_metadata_foreign_symlink_protection_and_uninstall() {
        use std::ffi::OsString;
        use std::os::unix::fs::symlink;

        let dir = TestDir::new("unix");
        let home = dir.0.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let bin_dir = home.join(".local/bin");
        let target = bin_dir.join("moncontrol");

        let src_v1 = dir.0.join("v1/moncontrol");
        let src_v2 = dir.0.join("v2/moncontrol");
        let foreign_cli = dir.0.join("homebrew/bin/moncontrol");
        std::fs::create_dir_all(src_v1.parent().unwrap()).unwrap();
        std::fs::create_dir_all(src_v2.parent().unwrap()).unwrap();
        std::fs::create_dir_all(foreign_cli.parent().unwrap()).unwrap();
        std::fs::write(&src_v1, b"v1").unwrap();
        std::fs::write(&src_v2, b"v2").unwrap();
        std::fs::write(&foreign_cli, b"foreign-moncontrol").unwrap();

        // Missing source is cleanly refused.
        assert_eq!(
            install_unix(None, &home, None),
            Err(CliInstallError::SourceMissing)
        );

        // Initial status: NotInstalled.
        assert_eq!(
            status_unix(Some(src_v1.clone()), &home, None),
            CliInstallStatus::NotInstalled {
                source: Some(src_v1.clone()),
                target: target.clone(),
            }
        );

        // Fresh no-clobber install writes symlink + cli-install.json metadata.
        let installed = install_unix(Some(src_v1.clone()), &home, Some(OsStr::new("/usr/bin")))
            .expect("install v1");
        let canon_v1 = std::fs::canonicalize(&src_v1).unwrap();
        assert_eq!(
            installed,
            CliInstallStatus::Installed {
                source: canon_v1.clone(),
                target: target.clone(),
                on_path: false,
            }
        );
        assert!(unix_meta_path(&home).is_file());

        // With ~/.local/bin in PATH -> on_path: true.
        let path_with_bin = OsString::from(format!("/usr/bin:{}", bin_dir.display()));
        assert_eq!(
            status_unix(Some(src_v1.clone()), &home, Some(path_with_bin.as_os_str())),
            CliInstallStatus::Installed {
                source: canon_v1.clone(),
                target: target.clone(),
                on_path: true,
            }
        );

        // Managed reinstall pointing to v2 atomically replaces verified managed symlink and updates metadata.
        let reinstalled =
            install_unix(Some(src_v2.clone()), &home, Some(path_with_bin.as_os_str()))
                .expect("reinstall v2");
        let canon_v2 = std::fs::canonicalize(&src_v2).unwrap();
        assert_eq!(
            reinstalled,
            CliInstallStatus::Installed {
                source: canon_v2.clone(),
                target: target.clone(),
                on_path: true,
            }
        );
        assert_eq!(std::fs::read_link(&target).unwrap(), canon_v2);
        assert_eq!(read_unix_meta(&home).unwrap().source, canon_v2);

        // If v2 is deleted (dangling managed symlink), status reports NotInstalled and install repairs it.
        std::fs::remove_file(&src_v2).unwrap();
        assert_eq!(
            status_unix(Some(src_v1.clone()), &home, Some(path_with_bin.as_os_str())),
            CliInstallStatus::NotInstalled {
                source: Some(src_v1.clone()),
                target: target.clone(),
            }
        );
        install_unix(Some(src_v1.clone()), &home, Some(path_with_bin.as_os_str()))
            .expect("repair dangling managed symlink");
        assert_eq!(std::fs::read_link(&target).unwrap(), canon_v1);

        // Verified uninstall removes managed symlink + metadata and is idempotent.
        uninstall_unix(&home, Some(&src_v1)).expect("uninstall managed symlink");
        assert!(!target.exists());
        assert!(!unix_meta_path(&home).exists());
        uninstall_unix(&home, Some(&src_v1)).expect("second uninstall is a no-op");

        // Foreign symlink ALSO named `moncontrol` (e.g. Homebrew / custom build) MUST be
        // treated as Conflict / NotManaged and left untouched!
        symlink(&foreign_cli, &target).unwrap();
        assert_eq!(
            status_unix(Some(src_v1.clone()), &home, Some(path_with_bin.as_os_str())),
            CliInstallStatus::Conflict {
                target: target.clone(),
            }
        );
        assert_eq!(
            install_unix(Some(src_v1.clone()), &home, Some(path_with_bin.as_os_str())),
            Err(CliInstallError::Conflict {
                target: target.clone(),
            })
        );
        assert_eq!(
            uninstall_unix(&home, Some(&src_v1)),
            Err(CliInstallError::NotManaged {
                target: target.clone(),
            })
        );
        assert_eq!(std::fs::read_link(&target).unwrap(), foreign_cli);

        // Foreign regular file -> Conflict; install & uninstall MUST leave it untouched!
        std::fs::remove_file(&target).unwrap();
        std::fs::write(&target, b"foreign-binary").unwrap();
        assert_eq!(
            status_unix(Some(src_v1.clone()), &home, Some(path_with_bin.as_os_str())),
            CliInstallStatus::Conflict {
                target: target.clone(),
            }
        );
        assert_eq!(
            install_unix(Some(src_v1.clone()), &home, Some(path_with_bin.as_os_str())),
            Err(CliInstallError::Conflict {
                target: target.clone(),
            })
        );
        assert_eq!(
            uninstall_unix(&home, Some(&src_v1)),
            Err(CliInstallError::NotManaged {
                target: target.clone(),
            })
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"foreign-binary");
    }

    struct MockWindowsPathStore {
        entry: RefCell<Option<(String, RegPathType)>>,
        writes: RefCell<Vec<(String, RegPathType)>>,
        fail_writes: RefCell<bool>,
    }

    impl MockWindowsPathStore {
        fn new(initial: Option<(&str, RegPathType)>) -> Self {
            Self {
                entry: RefCell::new(initial.map(|(s, t)| (s.to_owned(), t))),
                writes: RefCell::new(Vec::new()),
                fail_writes: RefCell::new(false),
            }
        }
    }

    impl WindowsPathStore for MockWindowsPathStore {
        fn read_user_path(&self) -> Result<Option<(String, RegPathType)>, CliInstallError> {
            Ok(self.entry.borrow().clone())
        }

        fn write_user_path(&self, value: &str, reg_type: RegPathType) -> Result<(), CliInstallError> {
            if *self.fail_writes.borrow() {
                return Err(CliInstallError::Io("simulated registry write failure".into()));
            }
            self.writes.borrow_mut().push((value.to_owned(), reg_type));
            *self.entry.borrow_mut() = Some((value.to_owned(), reg_type));
            Ok(())
        }
    }

    #[test]
    fn windows_stale_managed_copy_is_an_update_until_reinstalled() {
        let dir = TestDir::new("win-update");
        let local_app_data = dir.0.join("LocalAppData");
        let target = local_app_data.join("MonControl").join("bin").join("moncontrol.exe");
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.0.join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let src_v1 = write("v1.exe", b"MZ-moncontrol-cli-v1");
        let src_v2 = write("v2.exe", b"MZ-moncontrol-cli-v2-updated");
        let src_same_len = write("same-len.exe", b"MZ-moncontrol-cli-v9");
        let store = MockWindowsPathStore::new(Some((r"C:\Windows\System32", RegPathType::Sz)));
        install_windows_with_store(Some(src_v1.clone()), &local_app_data, &store).expect("install v1");
        let path = store.entry.borrow().clone().unwrap().0;

        assert!(matches!(
            status_windows(Some(src_v1.clone()), &local_app_data, Some(&path)),
            CliInstallStatus::Installed { on_path: true, .. }
        ));
        for src in [&src_v2, &src_same_len] {
            assert_eq!(
                status_windows(Some(src.clone()), &local_app_data, Some(&path)),
                CliInstallStatus::UpdateAvailable { source: src.clone(), target: target.clone(), on_path: true }
            );
        }
        assert!(matches!(
            status_windows(None, &local_app_data, Some(&path)),
            CliInstallStatus::Installed { .. }
        ));

        install_windows_with_store(Some(src_v2.clone()), &local_app_data, &store).expect("update");
        assert_eq!(std::fs::read(&target).unwrap(), b"MZ-moncontrol-cli-v2-updated");
        assert!(matches!(
            status_windows(Some(src_v2), &local_app_data, Some(&path)),
            CliInstallStatus::Installed { .. }
        ));

        std::fs::write(&target, b"USER-CUSTOM-BINARY").unwrap();
        assert_eq!(
            status_windows(Some(src_v1), &local_app_data, Some(&path)),
            CliInstallStatus::Conflict { target }
        );
    }

    #[test]
    fn windows_stale_managed_copy_can_be_uninstalled() {
        let dir = TestDir::new("win-stale-uninstall");
        let local_app_data = dir.0.join("LocalAppData");
        let bin_dir = local_app_data.join("MonControl").join("bin");
        let target = bin_dir.join("moncontrol.exe");
        let src_v1 = dir.0.join("v1.exe");
        let src_v2 = dir.0.join("v2.exe");
        std::fs::write(&src_v1, b"MZ-moncontrol-cli-v1").unwrap();
        std::fs::write(&src_v2, b"MZ-moncontrol-cli-v2-updated").unwrap();
        let store = MockWindowsPathStore::new(Some((r"C:\Windows\System32", RegPathType::Sz)));
        install_windows_with_store(Some(src_v1), &local_app_data, &store).expect("install v1");
        let path = store.entry.borrow().clone().unwrap().0;
        assert!(is_dir_on_windows_path(&bin_dir.to_string_lossy(), Some(&path)));
        assert!(matches!(
            status_windows(Some(src_v2.clone()), &local_app_data, Some(&path)),
            CliInstallStatus::UpdateAvailable { .. }
        ));

        uninstall_windows_with_store(&local_app_data, &store).expect("uninstall stale copy");
        assert!(!target.exists());
        assert!(!windows_meta_path(&local_app_data).exists());
        let path = store.entry.borrow().clone().unwrap().0;
        assert!(!is_dir_on_windows_path(&bin_dir.to_string_lossy(), Some(&path)));
        assert!(path.contains(r"C:\Windows\System32"));
        assert!(matches!(
            status_windows(Some(src_v2), &local_app_data, Some(&path)),
            CliInstallStatus::NotInstalled { .. }
        ));
    }

    #[cfg(unix)]
    #[test]
    fn unix_stale_managed_link_can_be_uninstalled() {
        let dir = TestDir::new("unix-stale-uninstall");
        let home = dir.0.join("home");
        let target = home.join(".local/bin/moncontrol");
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.0.join(name).join("moncontrol");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let old_bundle = write("old", b"cli-v1");
        let new_bundle = write("new", b"cli-v2-updated");
        install_unix(Some(old_bundle), &home, None).expect("install old");
        assert!(matches!(
            status_unix(Some(new_bundle.clone()), &home, None),
            CliInstallStatus::UpdateAvailable { .. }
        ));

        uninstall_unix(&home, Some(&new_bundle)).expect("uninstall stale link");
        assert!(std::fs::symlink_metadata(&target).is_err());
        assert!(matches!(
            status_unix(Some(new_bundle), &home, None),
            CliInstallStatus::NotInstalled { .. }
        ));
    }

    #[cfg(unix)]
    #[test]
    fn unix_link_to_an_old_bundle_is_an_update_until_repointed() {
        let dir = TestDir::new("unix-update");
        let home = dir.0.join("home");
        let target = home.join(".local/bin/moncontrol");
        let write = |name: &str, bytes: &[u8]| {
            let p = dir.0.join(name).join("moncontrol");
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, bytes).unwrap();
            p
        };
        let old_bundle = write("old", b"cli-v1");
        let new_bundle = write("new", b"cli-v2-updated");
        let copy_of_old = write("copy", b"cli-v1");
        install_unix(Some(old_bundle.clone()), &home, None).expect("install old");

        assert_eq!(
            status_unix(Some(new_bundle.clone()), &home, None),
            CliInstallStatus::UpdateAvailable { source: new_bundle.clone(), target: target.clone(), on_path: false }
        );
        assert!(matches!(
            status_unix(Some(copy_of_old), &home, None),
            CliInstallStatus::Installed { .. }
        ));
        assert!(matches!(
            status_unix(Some(old_bundle), &home, None),
            CliInstallStatus::Installed { .. }
        ));

        install_unix(Some(new_bundle.clone()), &home, None).expect("repoint");
        assert_eq!(
            std::fs::canonicalize(&target).unwrap(),
            std::fs::canonicalize(&new_bundle).unwrap()
        );
        assert!(matches!(
            status_unix(Some(new_bundle), &home, None),
            CliInstallStatus::Installed { .. }
        ));
    }

    #[test]
    fn windows_exe_copy_hash_ownership_path_honesty_and_rollback() {
        let dir = TestDir::new("win");
        let local_app_data = dir.0.join("LocalAppData");
        let bin_dir = local_app_data.join("MonControl").join("bin");
        let target = bin_dir.join("moncontrol.exe");

        // Paths containing `%TEMP%` work seamlessly because we copy the real exe instead of a batch shim!
        let src_dir = dir.0.join("dir_%TEMP%_space");
        std::fs::create_dir_all(&src_dir).unwrap();
        let src_v1 = src_dir.join("moncontrol.exe");
        let src_v2 = src_dir.join("moncontrol-v2.exe");
        std::fs::write(&src_v1, b"MZ-moncontrol-cli-v1").unwrap();
        std::fs::write(&src_v2, b"MZ-moncontrol-cli-v2-updated").unwrap();

        // 1. Unexpected registry type is rejected BEFORE modifying disk or registry.
        let bad_reg = MockWindowsPathStore::new(Some(("binary-garbage", RegPathType::Other(3))));
        let err = install_windows_with_store(Some(src_v1.clone()), &local_app_data, &bad_reg)
            .expect_err("must reject REG_BINARY");
        assert!(matches!(err, CliInstallError::Io(ref m) if m.contains("unsupported registry value type")));
        assert!(!target.exists(), "must not create exe before registry type check");
        assert!(bad_reg.writes.borrow().is_empty());

        // 2. Registry write failure rolls back the newly copied exe so retry never hits Conflict!
        let failing_reg = MockWindowsPathStore::new(Some((r"C:\Windows\System32", RegPathType::Sz)));
        *failing_reg.fail_writes.borrow_mut() = true;
        assert!(
            install_windows_with_store(Some(src_v1.clone()), &local_app_data, &failing_reg)
                .is_err()
        );
        assert!(!target.exists(), "copied exe must be rolled back on registry write failure");
        assert!(!windows_meta_path(&local_app_data).exists());

        // Retry succeeds cleanly once registry writes succeed, preserving REG_SZ!
        *failing_reg.fail_writes.borrow_mut() = false;
        let installed =
            install_windows_with_store(Some(src_v1.clone()), &local_app_data, &failing_reg)
                .expect("retry install");
        let canon_v1 = std::fs::canonicalize(&src_v1).unwrap();
        assert_eq!(
            installed,
            CliInstallStatus::Installed {
                source: canon_v1.clone(),
                target: target.clone(),
                on_path: true,
            }
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"MZ-moncontrol-cli-v1");
        let (path_val, path_type) = failing_reg.entry.borrow().clone().unwrap();
        assert_eq!(path_type, RegPathType::Sz, "must preserve REG_SZ");
        assert!(is_dir_on_windows_path(&bin_dir.to_string_lossy(), Some(&path_val)));
        let meta = read_windows_meta(&local_app_data).expect("metadata written");
        assert!(meta.added_to_path);

        // Status recognizes managed exe by hash.
        assert_eq!(
            status_windows(Some(src_v1.clone()), &local_app_data, Some(&path_val)),
            CliInstallStatus::Installed {
                source: canon_v1,
                target: target.clone(),
                on_path: true,
            }
        );

        // Managed upgrade to v2 preserves added_to_path == true and updates hash.
        let upgraded =
            install_windows_with_store(Some(src_v2.clone()), &local_app_data, &failing_reg)
                .expect("upgrade to v2");
        assert!(matches!(upgraded, CliInstallStatus::Installed { on_path: true, .. }));
        assert_eq!(std::fs::read(&target).unwrap(), b"MZ-moncontrol-cli-v2-updated");
        assert!(read_windows_meta(&local_app_data).unwrap().added_to_path);

        // Managed uninstall removes exe, metadata, AND removes our PATH entry because added_to_path == true.
        uninstall_windows_with_store(&local_app_data, &failing_reg).expect("uninstall");
        assert!(!target.exists());
        assert!(!windows_meta_path(&local_app_data).exists());
        assert_eq!(
            failing_reg.entry.borrow().as_ref().unwrap().0,
            r"C:\Windows\System32"
        );

        // 3. When bin_dir was ALREADY on PATH before install, added_to_path is false and
        //    uninstall MUST preserve the pre-existing PATH entry!
        let preexisting_path = format!(r"C:\Tools;{}", bin_dir.display());
        let pre_store = MockWindowsPathStore::new(Some((&preexisting_path, RegPathType::ExpandSz)));
        install_windows_with_store(Some(src_v1.clone()), &local_app_data, &pre_store)
            .expect("install with preexisting PATH");
        assert!(pre_store.writes.borrow().is_empty());
        assert!(!read_windows_meta(&local_app_data).unwrap().added_to_path);

        uninstall_windows_with_store(&local_app_data, &pre_store)
            .expect("uninstall preserves preexisting PATH");
        assert!(!target.exists());
        assert!(pre_store.writes.borrow().is_empty());
        assert_eq!(pre_store.entry.borrow().as_ref().unwrap().0, preexisting_path);

        // 4. Foreign / user-modified moncontrol.exe (hash mismatch) -> Conflict / NotManaged & untouched!
        install_windows_with_store(Some(src_v1.clone()), &local_app_data, &pre_store)
            .expect("install before foreign overwrite");
        std::fs::write(&target, b"USER-CUSTOM-BINARY").unwrap();
        assert_eq!(
            status_windows(Some(src_v1.clone()), &local_app_data, Some(&preexisting_path)),
            CliInstallStatus::Conflict {
                target: target.clone(),
            }
        );
        assert_eq!(
            install_windows_with_store(Some(src_v1), &local_app_data, &pre_store),
            Err(CliInstallError::Conflict {
                target: target.clone(),
            })
        );
        assert_eq!(
            uninstall_windows_with_store(&local_app_data, &pre_store),
            Err(CliInstallError::NotManaged {
                target: target.clone(),
            })
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"USER-CUSTOM-BINARY");
    }
}
