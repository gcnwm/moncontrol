//! Runtime directory shared by the HID lock and local socket.
#![cfg(unix)]
use std::fs::{DirBuilder, Permissions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Keep `<runtime_dir>/daemon.sock` comfortably inside macOS `sun_path` (104 bytes).
pub const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;

pub fn current_uid() -> u32 {
    // SAFETY: `geteuid` is always safe to call and has no preconditions.
    unsafe { libc::geteuid() }
}

fn is_valid_owned_dir(path: &Path, uid: u32) -> bool {
    path.is_absolute()
        && std::fs::symlink_metadata(path)
            .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.file_type().is_dir() && meta.uid() == uid)
}

fn is_absent_or_valid_owned_dir(path: &Path, uid: u32) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => !meta.file_type().is_symlink() && meta.file_type().is_dir() && meta.uid() == uid,
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        Err(_) => false,
    }
}

fn fits_unix_socket_limit(runtime_dir: &Path) -> bool {
    runtime_dir.join("daemon.sock").as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES
}

pub fn home_dir_from_passwd(uid: u32) -> Option<PathBuf> {
    use std::ffi::{CStr, OsStr};

    // SAFETY: `sysconf(_SC_GETPW_R_SIZE_MAX)` has no preconditions.
    let initial_size = match unsafe { libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) } {
        n if n > 0 => (n as usize).clamp(1024, 16 * 1024),
        _ => 1024,
    };
    let mut buf_len = initial_size;
    const MAX_BUF_LEN: usize = 1024 * 1024;

    loop {
        let mut buf = vec![0u8; buf_len];
        let mut pwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: `pwd` and `result` are valid out-pointers and `buf` is valid for `buf.len()` bytes.
        let rc = unsafe {
            libc::getpwuid_r(uid, pwd.as_mut_ptr(), buf.as_mut_ptr().cast::<libc::c_char>(), buf.len(), &mut result)
        };
        if rc == 0 {
            if result.is_null() {
                return None;
            }
            // SAFETY: `getpwuid_r` succeeded with non-null `result`; `pwd` is initialized
            // and any non-null string pointers reference `buf`.
            let pwd = unsafe { pwd.assume_init() };
            if pwd.pw_dir.is_null() {
                return None;
            }
            // SAFETY: `pw_dir` is a valid NUL-terminated C string inside `buf`.
            let bytes = unsafe { CStr::from_ptr(pwd.pw_dir) }.to_bytes();
            if bytes.is_empty() {
                return None;
            }
            return Some(PathBuf::from(OsStr::from_bytes(bytes)));
        }
        if rc == libc::ERANGE && buf_len < MAX_BUF_LEN {
            buf_len = (buf_len * 2).min(MAX_BUF_LEN);
            continue;
        }
        return None;
    }
}

fn resolve_home_dir(uid: u32) -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home_dir_from_passwd(uid))
}

/// Resolve the stable per-user runtime directory shared by `moncontrol-hid` (`hid.lock`)
/// and `moncontrol-daemon` (`daemon.sock`).
///
/// Resolution order:
/// 1. `$XDG_RUNTIME_DIR/moncontrol` when `$XDG_RUNTIME_DIR` is set, absolute, points to a
///    non-symlink directory owned by `uid`, and keeps `daemon.sock` within `sun_path` limits.
/// 2. Under a validated user-owned `$HOME` (absolute, non-symlink directory owned by `uid`):
///    - On macOS: `$HOME/Library/Caches/moncontrol`.
///    - On other Unix platforms: `$HOME/.cache/moncontrol`.
///    - If the preferred cache directory cannot be used or overflows `sun_path`,
///      `$HOME/.moncontrol` when it fits `sun_path`.
/// 3. Last resort: `/tmp/moncontrol-<uid>`.
///
/// Deliberately ignores `$TMPDIR` (macOS LaunchServices GUI apps and Terminal shells
/// receive different ones) and `$XDG_CACHE_HOME` (often set only in shell rc files, not
/// in the desktop session), so the app and the CLI always pick the same directory.
pub fn resolve_runtime_dir(
    xdg_runtime_dir: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
    uid: u32,
) -> PathBuf {
    if let Some(xdg) = xdg_runtime_dir
        && !xdg.is_empty()
    {
        let xdg_dir = PathBuf::from(xdg);
        if is_valid_owned_dir(&xdg_dir, uid) {
            let runtime_dir = xdg_dir.join("moncontrol");
            if fits_unix_socket_limit(&runtime_dir) {
                return runtime_dir;
            }
        }
    }

    if let Some(home_raw) = home
        && !home_raw.is_empty()
    {
        let home_dir = PathBuf::from(home_raw);
        if is_valid_owned_dir(&home_dir, uid) {
            #[cfg(target_os = "macos")]
            {
                let library = home_dir.join("Library");
                let caches = library.join("Caches");
                let preferred = caches.join("moncontrol");
                if is_absent_or_valid_owned_dir(&library, uid)
                    && is_absent_or_valid_owned_dir(&caches, uid)
                    && fits_unix_socket_limit(&preferred)
                {
                    return preferred;
                }
            }

            #[cfg(not(target_os = "macos"))]
            {
                let cache = home_dir.join(".cache");
                let preferred = cache.join("moncontrol");
                if is_absent_or_valid_owned_dir(&cache, uid) && fits_unix_socket_limit(&preferred) {
                    return preferred;
                }
            }

            let short_fallback = home_dir.join(".moncontrol");
            if fits_unix_socket_limit(&short_fallback) {
                return short_fallback;
            }
        }
    }

    PathBuf::from(format!("/tmp/moncontrol-{uid}"))
}

/// Return the default owner-private per-user runtime directory on Unix.
pub fn default_runtime_dir() -> PathBuf {
    let uid = current_uid();
    let home = resolve_home_dir(uid);
    resolve_runtime_dir(std::env::var_os("XDG_RUNTIME_DIR").as_deref(), home.as_deref().map(Path::as_os_str), uid)
}

/// Create any missing intermediate ancestor directories with mode `0o700` and verify
/// every newly created directory is a non-symlink directory owned by `uid` without
/// group/world write bits. Existing ancestors are left untouched.
fn ensure_missing_ancestors(parent: &Path, uid: u32) -> io::Result<()> {
    let mut missing = Vec::new();
    for ancestor in parent.ancestors() {
        if ancestor.as_os_str().is_empty() {
            break;
        }
        match std::fs::symlink_metadata(ancestor) {
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::NotFound => missing.push(ancestor),
            Err(e) => return Err(e),
        }
    }
    for ancestor in missing.into_iter().rev() {
        match DirBuilder::new().mode(0o700).create(ancestor) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
        let meta = std::fs::symlink_metadata(ancestor)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "runtime ancestor path must be a directory and not a symlink",
            ));
        }
        if meta.uid() != uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "runtime ancestor directory is not owned by the current user",
            ));
        }
        if meta.mode() & 0o022 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "runtime ancestor directory has unsafe group/world write permissions",
            ));
        }
    }
    Ok(())
}

/// Prepare the directory for a lock file or socket.
///
/// * If we create the directory ourselves (or it is our dedicated default runtime dir),
///   enforce mode `0o700`. Missing intermediate parent directories are created safely with
///   mode `0o700` and verified to be non-symlink directories owned by `uid`.
/// * If the directory already existed and is NOT our dedicated runtime directory (e.g.
///   an override via `MONCONTROL_IPC_ENDPOINT`), NEVER silently `chmod` it; instead verify
///   it is a non-symlink directory owned by `uid` and not group/world-writable
///   (`mode & 0o022 == 0`), rejecting unsuitable parents with `PermissionDenied`.
pub fn prepare_directory(parent: &Path, uid: u32, managed: bool) -> io::Result<()> {
    let created = match DirBuilder::new().mode(0o700).create(parent) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let Some(grandparent) = parent.parent() else {
                return Err(e);
            };
            ensure_missing_ancestors(grandparent, uid)?;
            match DirBuilder::new().mode(0o700).create(parent) {
                Ok(()) => true,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
                Err(e) => return Err(e),
            }
        }
        Err(e) => return Err(e),
    };
    let meta = std::fs::symlink_metadata(parent)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "runtime directory must be a directory and not a symlink",
        ));
    }
    if meta.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "runtime directory is not owned by the current user",
        ));
    }
    let mode = meta.mode() & 0o777;
    if created || managed {
        if mode != 0o700 {
            std::fs::set_permissions(parent, Permissions::from_mode(0o700))?;
        }
    } else if mode & 0o022 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("runtime directory {:?} has unsafe mode {:04o} (group/world writable)", parent, mode),
        ));
    }
    Ok(())
}
