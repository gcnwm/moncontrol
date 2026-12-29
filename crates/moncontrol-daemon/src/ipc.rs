//! Local-only owner-private IPC server (Unix domain socket / Windows Named Pipe).
//!
//! Uses newline-delimited JSON (NDJSON) with 2 MiB requests and 256 KiB responses with explicit
//! protocol version negotiation so mismatched CLI/app builds fail loudly instead of
//! silently bypassing the running daemon.

use crate::service::ServiceSender;
pub use moncontrol_ipc::{
    ENV_IPC_ENDPOINT, IpcClient, IpcClientError, IpcConnectError, IpcEndpoint, default_endpoint, installed_endpoint,
};
use moncontrol_ipc::{LineReader, READ_SLICE_TIMEOUT, ReadFrame, write_envelope};
use moncontrol_ipc::{
    MAX_REQUEST_BYTES, PROTOCOL_VERSION, RemoteError, Request, RequestEnvelope, Response, ResponseEnvelope,
    VersionHeader,
};
#[cfg(unix)]
use moncontrol_runtime::MAX_UNIX_SOCKET_PATH_BYTES;
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::path::PathBuf;

const MAX_CONCURRENT_CONNS: usize = 8;
const REQUEST_READ_DEADLINE: Duration = Duration::from_secs(10);
const REQUEST_EXEC_DEADLINE: Duration = Duration::from_secs(12);
const IDLE_CONN_DEADLINE: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

/// Error returned when starting the local IPC listener.
#[derive(Debug)]
pub enum IpcStartError {
    /// Another live MonControl daemon is already listening on this endpoint.
    AlreadyRunning,
    Io(io::Error),
}

impl fmt::Display for IpcStartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IpcStartError::AlreadyRunning => {
                write!(f, "another MonControl daemon is already listening on this IPC endpoint")
            }
            IpcStartError::Io(e) => write!(f, "IPC server I/O error: {e}"),
        }
    }
}

impl std::error::Error for IpcStartError {}

impl From<io::Error> for IpcStartError {
    fn from(e: io::Error) -> Self {
        IpcStartError::Io(e)
    }
}
fn process_request_line(line: &[u8], sender: &ServiceSender, budget: impl FnMut(Duration)) -> ResponseEnvelope {
    let header: VersionHeader = match serde_json::from_slice(line) {
        Ok(h) => h,
        Err(err) => {
            return ResponseEnvelope::Err {
                protocol_version: PROTOCOL_VERSION,
                error: RemoteError::runtime("daemon_error", format!("invalid IPC request frame: {err}")),
            };
        }
    };

    if header.protocol_version != PROTOCOL_VERSION {
        return ResponseEnvelope::Err {
            protocol_version: PROTOCOL_VERSION,
            error: RemoteError::mismatch(PROTOCOL_VERSION, header.protocol_version),
        };
    }

    let envelope: RequestEnvelope = match serde_json::from_slice(line) {
        Ok(e) => e,
        Err(err) => {
            log::debug!("unsupported IPC request at line {} column {}", err.line(), err.column());
            return ResponseEnvelope::Err { protocol_version: PROTOCOL_VERSION, error: RemoteError::unsupported() };
        }
    };

    // UI-only activation and liveness must not wait behind active HID work.
    // Framing, peer authentication and version checks still precede dispatch.
    if matches!(envelope.request, Request::Ping {} | Request::Activate {}) {
        let response = if matches!(envelope.request, Request::Activate {}) {
            sender.emit_activate();
            Response::Activated
        } else {
            Response::Pong
        };
        return ResponseEnvelope::Ok { protocol_version: PROTOCOL_VERSION, response };
    }

    match crate::boundary::dispatch(envelope.request, sender, REQUEST_EXEC_DEADLINE, budget) {
        Ok(response) => ResponseEnvelope::Ok { protocol_version: PROTOCOL_VERSION, response },
        Err(error) => ResponseEnvelope::Err { protocol_version: PROTOCOL_VERSION, error },
    }
}

fn handle_connection<R: Read, W: Write>(
    reader_stream: R,
    mut writer_stream: W,
    sender: &ServiceSender,
    shutdown: &AtomicBool,
) {
    let mut reader = LineReader::new(reader_stream);
    loop {
        match reader.read_frame(MAX_REQUEST_BYTES, Some(shutdown), REQUEST_READ_DEADLINE, Some(IDLE_CONN_DEADLINE)) {
            Ok(ReadFrame::Eof) => break,
            Ok(ReadFrame::TooLarge) => {
                let err_env = ResponseEnvelope::Err {
                    protocol_version: PROTOCOL_VERSION,
                    error: RemoteError::runtime(
                        "daemon_error",
                        format!("IPC request exceeds maximum frame size of {MAX_REQUEST_BYTES} bytes"),
                    ),
                };
                let _ = write_envelope(&mut writer_stream, &err_env);
                break;
            }
            Ok(ReadFrame::Line(line)) => {
                let response = process_request_line(&line, sender, |duration| {
                    let budget = ResponseEnvelope::Budget {
                        protocol_version: PROTOCOL_VERSION,
                        timeout_ms: duration.as_millis() as u64,
                    };
                    if let Err(err) = write_envelope(&mut writer_stream, &budget) {
                        log::debug!("IPC client disconnected before write result: {err}");
                    }
                });
                if let Err(err) = write_envelope(&mut writer_stream, &response) {
                    log::debug!("IPC response write failed: {err}");
                    break;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                let err_env = ResponseEnvelope::Err {
                    protocol_version: PROTOCOL_VERSION,
                    error: RemoteError::runtime("daemon_error", err.to_string()),
                };
                let _ = write_envelope(&mut writer_stream, &err_env);
                break;
            }
            Err(err) => {
                log::debug!("IPC connection read ended with error: {err}");
                break;
            }
        }
    }
}

struct ActiveConnTracker {
    state: Arc<(Mutex<usize>, Condvar)>,
}

impl ActiveConnTracker {
    fn new() -> Self {
        Self { state: Arc::new((Mutex::new(0), Condvar::new())) }
    }

    fn try_acquire(&self) -> Option<ActiveConnGuard> {
        let mut count = self.state.0.lock().unwrap_or_else(|p| p.into_inner());
        if *count >= MAX_CONCURRENT_CONNS {
            return None;
        }
        *count += 1;
        Some(ActiveConnGuard { state: Arc::clone(&self.state) })
    }

    fn wait_all(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut count = self.state.0.lock().unwrap_or_else(|p| p.into_inner());
        while *count > 0 {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (guard, res) = self.state.1.wait_timeout(count, rem).unwrap_or_else(|p| p.into_inner());
            count = guard;
            if res.timed_out() {
                break;
            }
        }
    }
}

struct ActiveConnGuard {
    state: Arc<(Mutex<usize>, Condvar)>,
}

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        let mut count = self.state.0.lock().unwrap_or_else(|p| p.into_inner());
        *count = count.saturating_sub(1);
        self.state.1.notify_all();
    }
}

fn reap_finished_handles(handles: &Mutex<Vec<JoinHandle<()>>>) {
    let finished: Vec<JoinHandle<()>> = {
        let mut guard = handles.lock().unwrap_or_else(|p| p.into_inner());
        let mut done = Vec::new();
        let mut i = 0;
        while i < guard.len() {
            if guard[i].is_finished() {
                done.push(guard.swap_remove(i));
            } else {
                i += 1;
            }
        }
        done
    };
    for h in finished {
        let _ = h.join();
    }
}

fn join_all_handles(handles: &Mutex<Vec<JoinHandle<()>>>) {
    let all: Vec<JoinHandle<()>> = {
        let mut guard = handles.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::take(&mut *guard)
    };
    for h in all {
        let _ = h.join();
    }
}

/// Running local IPC server owned by [`crate::DaemonHost`].
pub(crate) struct IpcServer {
    endpoint: IpcEndpoint,
    #[cfg(unix)]
    platform: Option<unix_impl::UnixServerState>,
    #[cfg(windows)]
    platform: Option<windows_impl::WindowsServerState>,
}

impl IpcServer {
    pub(crate) fn start(endpoint: IpcEndpoint, sender: ServiceSender) -> Result<Self, IpcStartError> {
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let tracker = Arc::new(ActiveConnTracker::new());

        #[cfg(unix)]
        let platform = unix_impl::start_server(&endpoint, sender, shutdown_flag, tracker)?;

        #[cfg(windows)]
        let platform = windows_impl::start_server(&endpoint, sender, shutdown_flag, tracker)?;

        Ok(Self { endpoint, platform: Some(platform) })
    }

    pub(crate) fn endpoint(&self) -> &IpcEndpoint {
        &self.endpoint
    }

    pub(crate) fn shutdown(&mut self) {
        if let Some(platform) = self.platform.take() {
            platform.shutdown();
        }
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::OsStr;
    use std::fs::{File, OpenOptions, Permissions, TryLockError};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::sync::LazyLock;
    use std::thread;

    static ACTIVE_INSTANCE_LOCKS: LazyLock<Mutex<HashSet<(u64, u64)>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

    use moncontrol_ipc::unix_impl::peer_uid;
    pub(super) use moncontrol_runtime::current_uid;
    #[cfg(test)]
    pub(super) fn resolve_unix_socket_path(xdg_runtime_dir: Option<&OsStr>, home: Option<&OsStr>, uid: u32) -> PathBuf {
        moncontrol_runtime::resolve_runtime_dir(xdg_runtime_dir, home, uid).join("daemon.sock")
    }

    fn set_fd_cloexec_nonblock(fd: &OwnedFd) -> io::Result<()> {
        let raw = fd.as_raw_fd();
        // SAFETY: `raw` is a valid open pipe fd owned by `fd`.
        let fl = unsafe { libc::fcntl(raw, libc::F_GETFL) };
        if fl < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(raw, libc::F_SETFL, fl | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let fd_flags = unsafe { libc::fcntl(raw, libc::F_GETFD) };
        if fd_flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(raw, libc::F_SETFD, fd_flags | libc::FD_CLOEXEC) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn create_wake_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
        let mut fds = [-1i32; 2];
        // SAFETY: `fds` is a valid 2-element array for `pipe(2)`.
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `pipe(2)` succeeded and returned two newly opened owned file descriptors.
        let read_fd = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        let write_fd = unsafe { OwnedFd::from_raw_fd(fds[1]) };
        set_fd_cloexec_nonblock(&read_fd)?;
        set_fd_cloexec_nonblock(&write_fd)?;
        Ok((read_fd, write_fd))
    }

    struct UnixInstanceLock {
        file: File,
        key: (u64, u64),
    }

    impl UnixInstanceLock {
        fn acquire(socket_path: &Path, uid: u32) -> Result<Self, IpcStartError> {
            let parent = socket_path.parent().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "IPC socket path has no parent directory")
            })?;
            let stem =
                socket_path.file_stem().or_else(|| socket_path.file_name()).unwrap_or_else(|| OsStr::new("daemon"));
            let mut lock_name = stem.to_os_string();
            lock_name.push(".lock");
            let lock_path = parent.join(lock_name);

            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&lock_path)?;
            let meta = file.metadata()?;
            if !meta.file_type().is_file() || meta.uid() != uid {
                return Err(IpcStartError::Io(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "IPC instance lock file must be a regular file owned by the current user",
                )));
            }
            if meta.mode() & 0o777 != 0o600 {
                file.set_permissions(Permissions::from_mode(0o600))?;
            }
            let key = (meta.dev(), meta.ino());

            // In-process guard prevents two threads inside the same process from racing.
            {
                let mut active = ACTIVE_INSTANCE_LOCKS.lock().unwrap_or_else(|p| p.into_inner());
                if !active.insert(key) {
                    return Err(IpcStartError::AlreadyRunning);
                }
            }

            // Cross-process exclusive OS lock prevents concurrent starters from racing on
            // stale-socket probe/unlink or shutdown cleanup.
            match file.try_lock() {
                Ok(()) => Ok(Self { file, key }),
                Err(TryLockError::WouldBlock) => {
                    ACTIVE_INSTANCE_LOCKS.lock().unwrap_or_else(|p| p.into_inner()).remove(&key);
                    Err(IpcStartError::AlreadyRunning)
                }
                Err(TryLockError::Error(e)) => {
                    ACTIVE_INSTANCE_LOCKS.lock().unwrap_or_else(|p| p.into_inner()).remove(&key);
                    Err(IpcStartError::Io(e))
                }
            }
        }
    }

    impl Drop for UnixInstanceLock {
        fn drop(&mut self) {
            let _ = self.file.unlock();
            ACTIVE_INSTANCE_LOCKS.lock().unwrap_or_else(|p| p.into_inner()).remove(&self.key);
        }
    }

    fn probe_live_daemon(path: &Path) -> Result<bool, io::Error> {
        match UnixStream::connect(path) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                if let Ok(mut writer) = stream.try_clone() {
                    let env = RequestEnvelope { protocol_version: PROTOCOL_VERSION, request: Request::Ping {} };
                    // A successful connection already proves the socket is live, even
                    // if this best-effort ping fails or the other version cannot reply.
                    if write_envelope(&mut writer, &env).is_ok() {
                        let mut reader = LineReader::new(stream);
                        let _ =
                            reader.read_frame(moncontrol_ipc::MAX_FRAME_BYTES, None, Duration::from_millis(500), None);
                    }
                }
                Ok(true)
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub(super) struct UnixServerState {
        path: PathBuf,
        bound_id: (u64, u64),
        shutdown_flag: Arc<AtomicBool>,
        tracker: Arc<ActiveConnTracker>,
        wake_write: OwnedFd,
        accept_thread: Option<JoinHandle<()>>,
        conn_handles: Arc<Mutex<Vec<JoinHandle<()>>>>,
        // Held until AFTER inode-checked unlink of `self.path` on shutdown.
        _instance_lock: UnixInstanceLock,
    }

    impl UnixServerState {
        pub(super) fn shutdown(mut self) {
            self.shutdown_flag.store(true, Ordering::SeqCst);
            // Wake `poll(2)` via the self-pipe — never connects to the socket pathname.
            let byte = *b"x";
            // SAFETY: `wake_write` is a valid non-blocking pipe write fd; 1-byte buffer is valid.
            let _ = unsafe { libc::write(self.wake_write.as_raw_fd(), byte.as_ptr().cast::<libc::c_void>(), 1) };
            if let Some(handle) = self.accept_thread.take() {
                let _ = handle.join();
            }
            self.tracker.wait_all(Duration::from_secs(2));
            join_all_handles(&self.conn_handles);

            // Unlink only if `self.path` still refers to the exact bound socket inode.
            if let Ok(meta) = std::fs::symlink_metadata(&self.path)
                && !meta.file_type().is_symlink()
                && meta.file_type().is_socket()
                && (meta.dev(), meta.ino()) == self.bound_id
            {
                let _ = std::fs::remove_file(&self.path);
            }
            // `_instance_lock` drops here, strictly AFTER unlink completes.
        }
    }

    pub(super) fn start_server(
        endpoint: &IpcEndpoint,
        sender: ServiceSender,
        shutdown_flag: Arc<AtomicBool>,
        tracker: Arc<ActiveConnTracker>,
    ) -> Result<UnixServerState, IpcStartError> {
        let IpcEndpoint::UnixSocket(path) = endpoint;
        if path.as_os_str().as_bytes().len() >= MAX_UNIX_SOCKET_PATH_BYTES {
            return Err(IpcStartError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "IPC Unix socket path exceeds platform sun_path length limit",
            )));
        }
        let uid = current_uid();
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "IPC socket path has no parent directory"))?;
        moncontrol_runtime::prepare_directory(parent, uid, parent == moncontrol_runtime::default_runtime_dir())?;

        // Acquire the instance lock BEFORE probing or unlinking any existing socket.
        let instance_lock = UnixInstanceLock::acquire(path, uid)?;

        match std::fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
                    return Err(IpcStartError::Io(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "existing path at IPC socket location is not a Unix domain socket",
                    )));
                }
                if meta.uid() != uid {
                    return Err(IpcStartError::Io(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "existing IPC socket is not owned by the current user",
                    )));
                }
                if probe_live_daemon(path)? {
                    return Err(IpcStartError::AlreadyRunning);
                }
                // Safe to unlink: holding instance lock + verified user-owned dead socket.
                std::fs::remove_file(path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(IpcStartError::Io(e)),
        }

        let listener = UnixListener::bind(path)?;
        if let Err(err) = std::fs::set_permissions(path, Permissions::from_mode(0o600)) {
            drop(listener);
            let _ = std::fs::remove_file(path);
            return Err(IpcStartError::Io(err));
        }
        let bound_meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(err) => {
                drop(listener);
                let _ = std::fs::remove_file(path);
                return Err(IpcStartError::Io(err));
            }
        };
        let bound_id = (bound_meta.dev(), bound_meta.ino());
        if let Err(err) = listener.set_nonblocking(true) {
            drop(listener);
            let _ = std::fs::remove_file(path);
            return Err(IpcStartError::Io(err));
        }

        let (wake_read, wake_write) = match create_wake_pipe() {
            Ok(pair) => pair,
            Err(err) => {
                drop(listener);
                let _ = std::fs::remove_file(path);
                return Err(IpcStartError::Io(err));
            }
        };

        let conn_handles = Arc::new(Mutex::new(Vec::<JoinHandle<()>>::new()));
        let accept_conn_handles = Arc::clone(&conn_handles);
        let accept_shutdown = Arc::clone(&shutdown_flag);
        let accept_tracker = Arc::clone(&tracker);

        let accept_thread = thread::Builder::new().name("moncontrol-ipc-accept".into()).spawn(move || {
            let mut fds = [
                libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: wake_read.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            loop {
                if accept_shutdown.load(Ordering::SeqCst) {
                    break;
                }
                fds[0].revents = 0;
                fds[1].revents = 0;
                // SAFETY: `fds` contains two valid open fds owned by this thread.
                let rc = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
                if rc < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    log::warn!("IPC poll error: {err}");
                    break;
                }
                if accept_shutdown.load(Ordering::SeqCst)
                    || (fds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR)) != 0
                {
                    break;
                }
                if (fds[0].revents & libc::POLLIN) == 0 {
                    continue;
                }
                loop {
                    if accept_shutdown.load(Ordering::SeqCst) {
                        break;
                    }
                    let stream = match listener.accept() {
                        Ok((s, _)) => s,
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            log::warn!("IPC accept error: {e}");
                            break;
                        }
                    };
                    // Accepted sockets may inherit O_NONBLOCK from listener on BSD/macOS.
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(READ_SLICE_TIMEOUT));
                    let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));

                    // Server-side peer credential check (defense in depth).
                    match peer_uid(&stream) {
                        Ok(puid) if puid == uid => {}
                        Ok(puid) => {
                            log::warn!("rejecting IPC client with mismatched UID {puid}");
                            continue;
                        }
                        Err(err) => {
                            log::warn!("rejecting IPC client after peer UID check failed: {err}");
                            continue;
                        }
                    }

                    reap_finished_handles(&accept_conn_handles);

                    let Some(conn_guard) = accept_tracker.try_acquire() else {
                        let mut writer = stream;
                        let busy = ResponseEnvelope::Err {
                            protocol_version: PROTOCOL_VERSION,
                            error: RemoteError::runtime("busy", "too many concurrent IPC clients"),
                        };
                        let _ = write_envelope(&mut writer, &busy);
                        continue;
                    };

                    let writer = match stream.try_clone() {
                        Ok(w) => w,
                        Err(e) => {
                            log::warn!("IPC stream clone failed: {e}");
                            drop(conn_guard);
                            continue;
                        }
                    };

                    let sender_clone = sender.clone();
                    let shutdown_clone = Arc::clone(&accept_shutdown);
                    match thread::Builder::new().name("moncontrol-ipc-conn".into()).spawn(move || {
                        let _guard = conn_guard;
                        handle_connection(stream, writer, &sender_clone, &shutdown_clone);
                    }) {
                        Ok(h) => {
                            accept_conn_handles.lock().unwrap_or_else(|p| p.into_inner()).push(h);
                        }
                        Err(e) => {
                            log::warn!("failed to spawn IPC handler thread: {e}");
                        }
                    }
                }
            }
        })?;

        Ok(UnixServerState {
            path: path.clone(),
            bound_id,
            shutdown_flag,
            tracker,
            wake_write,
            accept_thread: Some(accept_thread),
            conn_handles,
            _instance_lock: instance_lock,
        })
    }
}
#[cfg(windows)]
mod windows_impl {
    use super::*;
    use moncontrol_ipc::windows_impl::*;
    use std::ptr;
    use std::thread;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, LocalFree,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::INFINITE;

    struct OwnedSecurityDescriptor {
        sd: PSECURITY_DESCRIPTOR,
    }

    impl OwnedSecurityDescriptor {
        fn owner_only() -> io::Result<Self> {
            let sddl = match current_user_sid() {
                Some(sid) => format!("D:(A;;GA;;;{sid})"),
                None => "D:(A;;GA;;;OW)".to_owned(),
            };
            let wide = to_wide(&sddl);
            let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
            // SAFETY: `wide` is NUL-terminated; `sd` receives a LocalAlloc security descriptor.
            let ok = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    wide.as_ptr(),
                    SDDL_REVISION_1,
                    &mut sd,
                    ptr::null_mut(),
                )
            };
            if ok == 0 || sd.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self { sd })
        }

        fn attributes(&self) -> SECURITY_ATTRIBUTES {
            SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.sd,
                bInheritHandle: 0,
            }
        }
    }

    impl Drop for OwnedSecurityDescriptor {
        fn drop(&mut self) {
            if !self.sd.is_null() {
                // SAFETY: `self.sd` was allocated by ConvertStringSecurityDescriptorToSecurityDescriptorW.
                unsafe { LocalFree(self.sd) };
            }
        }
    }

    fn create_pipe_instance(pipe_name: &str, first: bool) -> Result<HANDLE, IpcStartError> {
        validate_local_pipe_name(pipe_name)?;
        let wide = to_wide(pipe_name);
        let sd = OwnedSecurityDescriptor::owner_only()?;
        let sa = sd.attributes();
        let open_mode = if first {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED
        };
        let pipe_mode = PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
        // SAFETY: `wide` is NUL-terminated and `sa` points to a valid security descriptor for the call.
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                open_mode,
                pipe_mode,
                PIPE_UNLIMITED_INSTANCES,
                64 * 1024,
                64 * 1024,
                10_000,
                &sa,
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            let err = io::Error::last_os_error();
            if first && err.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                return Err(IpcStartError::AlreadyRunning);
            }
            return Err(IpcStartError::Io(err));
        }
        Ok(handle)
    }

    fn connect_pipe_overlapped(handle: HANDLE, shutdown_event: HANDLE) -> io::Result<bool> {
        let io_event = OwnedEvent::new_manual_reset()?;
        let mut ov = OVERLAPPED { hEvent: io_event.raw(), ..OVERLAPPED::default() };
        // SAFETY: `handle` is an overlapped server-side pipe handle; `ov` stays alive through wait/cancel.
        let ok = unsafe { ConnectNamedPipe(handle, &mut ov) };
        if ok != 0 {
            return Ok(true);
        }
        let code = unsafe { GetLastError() };
        match code {
            ERROR_PIPE_CONNECTED => Ok(true),
            ERROR_IO_PENDING => {
                // SAFETY: the connection and both events live until completion.
                match unsafe { wait_overlapped(handle, &mut ov, io_event.raw(), Some(shutdown_event), INFINITE) } {
                    Ok(_) => Ok(true),
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => Ok(false),
                    Err(e) => Err(e),
                }
            }
            other => Err(io::Error::from_raw_os_error(other as i32)),
        }
    }

    pub(super) struct WindowsServerState {
        shutdown_flag: Arc<AtomicBool>,
        shutdown_event: Arc<OwnedEvent>,
        tracker: Arc<ActiveConnTracker>,
        accept_thread: Option<JoinHandle<()>>,
        conn_handles: Arc<Mutex<Vec<JoinHandle<()>>>>,
    }

    impl WindowsServerState {
        pub(super) fn shutdown(mut self) {
            self.shutdown_flag.store(true, Ordering::SeqCst);
            self.shutdown_event.signal();
            if let Some(handle) = self.accept_thread.take() {
                let _ = handle.join();
            }
            self.tracker.wait_all(Duration::from_secs(2));
            join_all_handles(&self.conn_handles);
        }
    }

    struct UnconnectedPipe(HANDLE);

    // SAFETY: An unconnected server pipe handle can be moved to the accept thread before use.
    unsafe impl Send for UnconnectedPipe {}

    impl UnconnectedPipe {
        fn into_raw(mut self) -> HANDLE {
            let h = self.0;
            self.0 = ptr::null_mut();
            h
        }
    }

    impl Drop for UnconnectedPipe {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned unconnected pipe handle not yet closed.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub(super) fn start_server(
        endpoint: &IpcEndpoint,
        sender: ServiceSender,
        shutdown_flag: Arc<AtomicBool>,
        tracker: Arc<ActiveConnTracker>,
    ) -> Result<WindowsServerState, IpcStartError> {
        let IpcEndpoint::NamedPipe(name) = endpoint;
        let first_pipe = UnconnectedPipe(create_pipe_instance(name, true)?);
        let shutdown_event = Arc::new(OwnedEvent::new_manual_reset()?);
        let pipe_name = name.clone();
        let conn_handles = Arc::new(Mutex::new(Vec::<JoinHandle<()>>::new()));

        let accept_conn_handles = Arc::clone(&conn_handles);
        let accept_shutdown_flag = Arc::clone(&shutdown_flag);
        let accept_shutdown_event = Arc::clone(&shutdown_event);
        let accept_tracker = Arc::clone(&tracker);

        let accept_thread = thread::Builder::new().name("moncontrol-ipc-accept".into()).spawn(move || {
            let mut current_handle = first_pipe.into_raw();
            loop {
                if accept_shutdown_flag.load(Ordering::SeqCst) {
                    // SAFETY: `current_handle` is an open server pipe handle.
                    unsafe { CloseHandle(current_handle) };
                    break;
                }
                match connect_pipe_overlapped(current_handle, accept_shutdown_event.raw()) {
                    Ok(true) => {}
                    Ok(false) => {
                        // SAFETY: shutdown signaled before connection completed.
                        unsafe { CloseHandle(current_handle) };
                        break;
                    }
                    Err(err) => {
                        // SAFETY: failed accept; close handle and recreate unless shutting down.
                        unsafe { CloseHandle(current_handle) };
                        if accept_shutdown_flag.load(Ordering::SeqCst) {
                            break;
                        }
                        log::warn!("Windows named pipe connect error: {err}");
                        match create_pipe_instance(&pipe_name, false) {
                            Ok(next) => {
                                current_handle = next;
                                continue;
                            }
                            Err(e) => {
                                log::warn!("failed to recreate Windows named pipe: {e}");
                                break;
                            }
                        }
                    }
                }

                // SAFETY: successful connection transfers the sole owned pipe handle.
                let pipe = Arc::new(unsafe { PipeHandle::from_server(current_handle) });

                if accept_shutdown_flag.load(Ordering::SeqCst) {
                    drop(pipe);
                    break;
                }

                let next_handle = match create_pipe_instance(&pipe_name, false) {
                    Ok(h) => h,
                    Err(e) => {
                        log::warn!("failed to create next Windows named pipe instance: {e}");
                        drop(pipe);
                        break;
                    }
                };
                current_handle = next_handle;

                reap_finished_handles(&accept_conn_handles);

                let Some(conn_guard) = accept_tracker.try_acquire() else {
                    let mut writer = OverlappedPipeWriter {
                        pipe,
                        shutdown: Some(Arc::clone(&accept_shutdown_event)),
                        write_timeout: Duration::from_millis(200),
                    };
                    let busy = ResponseEnvelope::Err {
                        protocol_version: PROTOCOL_VERSION,
                        error: RemoteError::runtime("busy", "too many concurrent IPC clients"),
                    };
                    let _ = write_envelope(&mut writer, &busy);
                    continue;
                };

                let reader = OverlappedPipeReader {
                    pipe: Arc::clone(&pipe),
                    shutdown: Some(Arc::clone(&accept_shutdown_event)),
                    read_timeout: READ_SLICE_TIMEOUT,
                };
                let writer = OverlappedPipeWriter {
                    pipe,
                    shutdown: Some(Arc::clone(&accept_shutdown_event)),
                    write_timeout: WRITE_TIMEOUT,
                };

                let sender_clone = sender.clone();
                let shutdown_clone = Arc::clone(&accept_shutdown_flag);
                match thread::Builder::new().name("moncontrol-ipc-conn".into()).spawn(move || {
                    let _guard = conn_guard;
                    handle_connection(reader, writer, &sender_clone, &shutdown_clone);
                }) {
                    Ok(h) => {
                        accept_conn_handles.lock().unwrap_or_else(|p| p.into_inner()).push(h);
                    }
                    Err(e) => {
                        log::warn!("failed to spawn IPC handler thread: {e}");
                    }
                }
            }
        })?;

        Ok(WindowsServerState {
            shutdown_flag,
            shutdown_event,
            tracker,
            accept_thread: Some(accept_thread),
            conn_handles,
        })
    }
}
#[cfg(all(test, unix))]
mod tests {
    use super::unix_impl::resolve_unix_socket_path;
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    #[test]
    fn unix_endpoint_prefers_valid_xdg_then_home_cache_and_enforces_sun_path_limit() {
        let uid = unix_impl::current_uid();
        let base = PathBuf::from(format!("/tmp/mc-xdg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let xdg = base.join("xdg");
        let home = base.join("h");
        std::fs::create_dir_all(&xdg).expect("create xdg dir");
        std::fs::create_dir_all(&home).expect("create home dir");

        let p = resolve_unix_socket_path(Some(xdg.as_os_str()), Some(home.as_os_str()), uid);
        assert_eq!(p, xdg.join("moncontrol").join("daemon.sock"));
        assert!(p.as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES);

        #[cfg(target_os = "macos")]
        let expected_home_cache = home.join("Library").join("Caches").join("moncontrol").join("daemon.sock");
        #[cfg(not(target_os = "macos"))]
        let expected_home_cache = home.join(".cache").join("moncontrol").join("daemon.sock");

        // Symlink XDG_RUNTIME_DIR must be rejected in favor of user-owned home cache.
        let link = base.join("xdg-link");
        symlink(&xdg, &link).expect("create symlink");
        let p_link = resolve_unix_socket_path(Some(link.as_os_str()), Some(home.as_os_str()), uid);
        assert_eq!(p_link, expected_home_cache);

        // Unset XDG_RUNTIME_DIR uses user-owned home cache (never $TMPDIR or /tmp when HOME is valid).
        let p_none = resolve_unix_socket_path(None, Some(home.as_os_str()), uid);
        assert_eq!(p_none, expected_home_cache);
        assert!(p_none.as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES);

        // Unset XDG_RUNTIME_DIR with no valid HOME falls back to /tmp/moncontrol-<uid>/daemon.sock.
        let p_no_home = resolve_unix_socket_path(None, None, uid);
        assert_eq!(p_no_home, PathBuf::from(format!("/tmp/moncontrol-{uid}/daemon.sock")));
        assert!(p_no_home.as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unix_ipc_server_starts_and_connects_in_home_cache_fallback_with_0700() {
        use crate::DaemonConfig;
        use crate::service::ServiceWorker;
        use crate::transport::{HardwareTransport, PlanTxError, PlanTxOutcome, RawDeviceRead, RawReportsRead};
        use moncontrol_hid::{DeviceInfo, HidError, ReminderReplyOutcome};
        use moncontrol_protocol::model::ModelId;
        use moncontrol_protocol::plan::{ExecutablePlan, Refusal};
        use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
        use std::os::unix::fs::MetadataExt;

        struct StubTransport;

        impl HardwareTransport for StubTransport {
            type ReminderHandle = ();

            fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
                Ok(Vec::new())
            }

            fn identify(&self, device: &DeviceInfo) -> Result<ModelId, HidError> {
                Ok(device.model)
            }

            fn read_device(&self, _path: &str) -> Result<RawDeviceRead, HidError> {
                Err(HidError::Unsupported)
            }

            fn read_reports(&self, _path: &str) -> Result<RawReportsRead, HidError> {
                Err(HidError::Unsupported)
            }

            fn execute_plan_tx<F>(
                &self,
                _path: &str,
                _expected_serial: Option<&str>,
                _apply: bool,
                _deadline: Option<Instant>,
                _plan_fn: F,
            ) -> Result<PlanTxOutcome, PlanTxError>
            where
                F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<ExecutablePlan, Refusal>,
            {
                Err(PlanTxError::Hid(HidError::Unsupported))
            }

            fn panel_protect_short(
                &self,
                _path: &str,
                _expected_serial: Option<&str>,
            ) -> Result<Option<Vec<u8>>, HidError> {
                Err(HidError::Unsupported)
            }

            fn poll_reminder(&self, _path: &str) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
                Err(HidError::Unsupported)
            }

            fn send_reminder_reply_on(
                &self,
                _handle: Self::ReminderHandle,
                _event: ReminderEvent,
                _reply: ReminderReply,
            ) -> Result<ReminderReplyOutcome, HidError> {
                Err(HidError::Unsupported)
            }
        }

        let uid = unix_impl::current_uid();
        let home = PathBuf::from(format!("/tmp/mc-ipc-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("create temp home");

        let socket_path = resolve_unix_socket_path(None, Some(home.as_os_str()), uid);
        assert!(socket_path.starts_with(&home), "fallback socket must reside under HOME, got {socket_path:?}");
        let runtime_dir = socket_path.parent().expect("socket parent").to_path_buf();
        let endpoint = IpcEndpoint::unix_socket(&socket_path);

        let (mut worker, sender) =
            ServiceWorker::spawn(StubTransport, &DaemonConfig::default(), |_| {}).expect("spawn stub worker");
        let mut server =
            IpcServer::start(endpoint.clone(), sender).expect("start IPC server in nested home cache fallback");

        let dir_meta = std::fs::symlink_metadata(&runtime_dir).expect("runtime dir metadata");
        assert_eq!(dir_meta.mode() & 0o777, 0o700);
        assert_eq!(dir_meta.uid(), uid);

        let mut client = IpcClient::connect(&endpoint).expect("connect to fallback sock");
        let resp = client.request(Request::Ping {}).expect("ping roundtrip");
        assert!(matches!(resp, Response::Pong), "expected Pong, got {resp:?}");

        drop(client);
        server.shutdown();
        worker.shutdown();
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn line_reader_rejects_unterminated_frame_at_eof() {
        let partial = br#"{"protocol_version":1,"request":{"op":"ping"}}"#;
        let mut reader = LineReader::new(&partial[..]);
        let err = reader
            .read_frame(moncontrol_ipc::MAX_FRAME_BYTES, None, Duration::from_secs(1), None)
            .err()
            .expect("unterminated frame at EOF must error");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
