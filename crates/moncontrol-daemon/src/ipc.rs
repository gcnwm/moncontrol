//! Local-only owner-private IPC server and client (Unix domain socket / Windows Named Pipe).
//!
//! Uses newline-delimited JSON (NDJSON) capped at [`MAX_FRAME_BYTES`] with explicit
//! protocol version negotiation so mismatched CLI/app builds fail loudly instead of
//! silently bypassing the running daemon.

use crate::service::ServiceSender;
use crate::wire::{
    DaemonError, Request, RequestEnvelope, Response, ResponseEnvelope, VersionHeader,
    MAX_FRAME_BYTES, PROTOCOL_VERSION,
};
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::path::PathBuf;

/// Environment variable overriding the default local IPC endpoint.
pub const ENV_IPC_ENDPOINT: &str = "MONCONTROL_IPC_ENDPOINT";

const MAX_CONCURRENT_CONNS: usize = 8;
const REQUEST_READ_DEADLINE: Duration = Duration::from_secs(10);
const REQUEST_EXEC_DEADLINE: Duration = Duration::from_secs(12);
const IDLE_CONN_DEADLINE: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(20);
const READ_SLICE_TIMEOUT: Duration = Duration::from_millis(50);

#[cfg(unix)]
const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;

/// Local IPC endpoint address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IpcEndpoint {
    #[cfg(unix)]
    UnixSocket(PathBuf),
    #[cfg(windows)]
    NamedPipe(String),
}

impl IpcEndpoint {
    #[cfg(unix)]
    pub fn unix_socket(path: impl Into<PathBuf>) -> Self {
        Self::UnixSocket(path.into())
    }

    #[cfg(windows)]
    pub fn named_pipe(name: impl Into<String>) -> Self {
        Self::NamedPipe(name.into())
    }

    pub fn from_env_value(value: &str) -> Self {
        #[cfg(unix)]
        {
            Self::UnixSocket(PathBuf::from(value))
        }
        #[cfg(windows)]
        {
            Self::NamedPipe(value.to_owned())
        }
    }
}

impl fmt::Display for IpcEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(unix)]
            IpcEndpoint::UnixSocket(p) => write!(f, "{}", p.display()),
            #[cfg(windows)]
            IpcEndpoint::NamedPipe(name) => f.write_str(name),
        }
    }
}

/// Resolve the default owner-private local IPC endpoint, honoring [`ENV_IPC_ENDPOINT`].
pub fn default_endpoint() -> IpcEndpoint {
    if let Some(raw) = std::env::var_os(ENV_IPC_ENDPOINT)
        && !raw.is_empty()
    {
        #[cfg(unix)]
        {
            return IpcEndpoint::UnixSocket(PathBuf::from(raw));
        }
        #[cfg(windows)]
        {
            return IpcEndpoint::NamedPipe(raw.to_string_lossy().into_owned());
        }
    }

    #[cfg(unix)]
    {
        IpcEndpoint::UnixSocket(moncontrol_hid::default_runtime_dir().join("daemon.sock"))
    }

    #[cfg(windows)]
    {
        IpcEndpoint::NamedPipe(windows_impl::default_pipe_name())
    }
}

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
                write!(
                    f,
                    "another MonControl daemon is already listening on this IPC endpoint"
                )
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

/// Error returned when connecting to a local daemon endpoint.
#[derive(Debug)]
pub enum IpcConnectError {
    /// No daemon is currently listening on the endpoint.
    NotRunning,
    Io(io::Error),
}

impl fmt::Display for IpcConnectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IpcConnectError::NotRunning => write!(f, "MonControl daemon is not running"),
            IpcConnectError::Io(e) => write!(f, "failed to connect to MonControl daemon: {e}"),
        }
    }
}

impl std::error::Error for IpcConnectError {}

/// Error returned by an [`IpcClient`] request roundtrip.
#[derive(Debug)]
pub enum IpcClientError {
    Daemon(DaemonError),
    Io(io::Error),
    Protocol(String),
}

impl fmt::Display for IpcClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IpcClientError::Daemon(e) => write!(f, "{e}"),
            IpcClientError::Io(e) => write!(f, "IPC transport error: {e}"),
            IpcClientError::Protocol(msg) => write!(f, "IPC protocol error: {msg}"),
        }
    }
}

impl std::error::Error for IpcClientError {}

enum ReadFrame {
    Eof,
    Line(Vec<u8>),
    TooLarge,
}

/// Bounded NDJSON line reader that preserves unread bytes across short timeout slices,
/// strictly enforces `max_bytes`, and rejects unterminated frames at EOF.
struct LineReader<R> {
    inner: R,
    pending: Vec<u8>,
    eof: bool,
}

impl<R: Read> LineReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            pending: Vec::new(),
            eof: false,
        }
    }

    fn read_frame(
        &mut self,
        max_bytes: usize,
        shutdown: Option<&AtomicBool>,
        read_deadline: Duration,
        idle_deadline: Option<Duration>,
    ) -> io::Result<ReadFrame> {
        if let Some(pos) = self.pending.iter().position(|&b| b == b'\n') {
            if pos + 1 > max_bytes {
                self.pending.clear();
                return Ok(ReadFrame::TooLarge);
            }
            let line: Vec<u8> = self.pending.drain(..=pos).collect();
            return Ok(ReadFrame::Line(line));
        }
        if self.pending.len() > max_bytes {
            self.pending.clear();
            return Ok(ReadFrame::TooLarge);
        }
        if self.eof {
            if self.pending.is_empty() {
                return Ok(ReadFrame::Eof);
            }
            self.pending.clear();
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unterminated IPC frame at EOF",
            ));
        }

        let wait_start = Instant::now();
        let mut active_start: Option<Instant> = (!self.pending.is_empty()).then(Instant::now);
        let mut chunk = [0u8; 4096];

        loop {
            if shutdown.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Ok(ReadFrame::Eof);
            }
            if shutdown.is_none() {
                // A client's timeout covers the whole response, not a fresh timeout
                // starting when a slow peer finally sends its first byte.
                if wait_start.elapsed() >= read_deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "IPC response read timed out",
                    ));
                }
            } else if let Some(started) = active_start {
                if started.elapsed() >= read_deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "IPC request read timed out",
                    ));
                }
            } else if let Some(idle) = idle_deadline
                && wait_start.elapsed() >= idle
            {
                return Ok(ReadFrame::Eof);
            }

            match self.inner.read(&mut chunk) {
                Ok(0) => {
                    self.eof = true;
                    if shutdown.is_some_and(|flag| flag.load(Ordering::Relaxed))
                        || self.pending.is_empty()
                    {
                        self.pending.clear();
                        return Ok(ReadFrame::Eof);
                    }
                    self.pending.clear();
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unterminated IPC frame at EOF",
                    ));
                }
                Ok(n) => {
                    if active_start.is_none() {
                        active_start = Some(Instant::now());
                    }
                    let slice = &chunk[..n];
                    if let Some(idx) = slice.iter().position(|&b| b == b'\n') {
                        if self.pending.len() + idx + 1 > max_bytes {
                            self.pending.clear();
                            return Ok(ReadFrame::TooLarge);
                        }
                        let mut line = std::mem::take(&mut self.pending);
                        line.extend_from_slice(&slice[..=idx]);
                        if idx + 1 < n {
                            self.pending.extend_from_slice(&slice[idx + 1..]);
                        }
                        return Ok(ReadFrame::Line(line));
                    }
                    if self.pending.len() + n > max_bytes {
                        self.pending.clear();
                        return Ok(ReadFrame::TooLarge);
                    }
                    self.pending.extend_from_slice(slice);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

fn write_envelope<W: Write>(writer: &mut W, env: &ResponseEnvelope) -> io::Result<()> {
    let mut line = serde_json::to_vec(env)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    line.push(b'\n');
    writer.write_all(&line)?;
    writer.flush()
}

fn process_request_line(line: &[u8], sender: &ServiceSender) -> ResponseEnvelope {
    let header: VersionHeader = match serde_json::from_slice(line) {
        Ok(h) => h,
        Err(err) => {
            return ResponseEnvelope::Err {
                protocol_version: PROTOCOL_VERSION,
                error: DaemonError::InvalidRequest {
                    message: format!("invalid IPC request frame: {err}"),
                },
            };
        }
    };

    if header.protocol_version != PROTOCOL_VERSION {
        return ResponseEnvelope::Err {
            protocol_version: PROTOCOL_VERSION,
            error: DaemonError::VersionMismatch {
                daemon: PROTOCOL_VERSION,
                client: header.protocol_version,
            },
        };
    }

    let envelope: RequestEnvelope = match serde_json::from_slice(line) {
        Ok(e) => e,
        Err(err) => {
            return ResponseEnvelope::Err {
                protocol_version: PROTOCOL_VERSION,
                error: DaemonError::InvalidRequest {
                    message: format!("invalid IPC request payload: {err}"),
                },
            };
        }
    };

    // UI-only activation and liveness must not wait behind active HID work.
    // Framing, peer authentication and version checks still precede dispatch.
    if matches!(envelope.request, Request::Ping | Request::Activate) {
        let response = if matches!(envelope.request, Request::Activate) {
            sender.emit_activate();
            Response::Activated
        } else {
            Response::Pong
        };
        return ResponseEnvelope::Ok {
            protocol_version: PROTOCOL_VERSION,
            response,
        };
    }

    let deadline = Instant::now() + REQUEST_EXEC_DEADLINE;
    match sender.send_request_with_deadline(envelope.request, Some(deadline)) {
        Ok(response) => ResponseEnvelope::Ok {
            protocol_version: PROTOCOL_VERSION,
            response,
        },
        Err(error) => ResponseEnvelope::Err {
            protocol_version: PROTOCOL_VERSION,
            error,
        },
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
        match reader.read_frame(
            MAX_FRAME_BYTES,
            Some(shutdown),
            REQUEST_READ_DEADLINE,
            Some(IDLE_CONN_DEADLINE),
        ) {
            Ok(ReadFrame::Eof) => break,
            Ok(ReadFrame::TooLarge) => {
                let err_env = ResponseEnvelope::Err {
                    protocol_version: PROTOCOL_VERSION,
                    error: DaemonError::InvalidRequest {
                        message: format!(
                            "IPC request exceeds maximum frame size of {MAX_FRAME_BYTES} bytes"
                        ),
                    },
                };
                let _ = write_envelope(&mut writer_stream, &err_env);
                break;
            }
            Ok(ReadFrame::Line(line)) => {
                let response = process_request_line(&line, sender);
                if write_envelope(&mut writer_stream, &response).is_err() {
                    break;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                let err_env = ResponseEnvelope::Err {
                    protocol_version: PROTOCOL_VERSION,
                    error: DaemonError::InvalidRequest {
                        message: err.to_string(),
                    },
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
        Self {
            state: Arc::new((Mutex::new(0), Condvar::new())),
        }
    }

    fn try_acquire(&self) -> Option<ActiveConnGuard> {
        let mut count = self.state.0.lock().unwrap_or_else(|p| p.into_inner());
        if *count >= MAX_CONCURRENT_CONNS {
            return None;
        }
        *count += 1;
        Some(ActiveConnGuard {
            state: Arc::clone(&self.state),
        })
    }

    fn wait_all(&self, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut count = self.state.0.lock().unwrap_or_else(|p| p.into_inner());
        while *count > 0 {
            let Some(rem) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let (guard, res) = self
                .state
                .1
                .wait_timeout(count, rem)
                .unwrap_or_else(|p| p.into_inner());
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
    pub(crate) fn start(
        endpoint: IpcEndpoint,
        sender: ServiceSender,
    ) -> Result<Self, IpcStartError> {
        let shutdown_flag = Arc::new(AtomicBool::new(false));
        let tracker = Arc::new(ActiveConnTracker::new());

        #[cfg(unix)]
        let platform = unix_impl::start_server(&endpoint, sender, shutdown_flag, tracker)?;

        #[cfg(windows)]
        let platform = windows_impl::start_server(&endpoint, sender, shutdown_flag, tracker)?;

        Ok(Self {
            endpoint,
            platform: Some(platform),
        })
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

/// Synchronous local IPC client used by `moncontrol-cli` and tests.
pub struct IpcClient {
    timeout: Duration,
    #[cfg(unix)]
    reader: LineReader<std::os::unix::net::UnixStream>,
    #[cfg(unix)]
    writer: std::os::unix::net::UnixStream,
    #[cfg(windows)]
    reader: LineReader<windows_impl::OverlappedPipeReader>,
    #[cfg(windows)]
    writer: windows_impl::OverlappedPipeWriter,
}

impl IpcClient {
    /// Connect to an explicit local IPC endpoint.
    pub fn connect(endpoint: &IpcEndpoint) -> Result<Self, IpcConnectError> {
        Self::connect_with_timeout(endpoint, CLIENT_TIMEOUT)
    }

    /// Connect with bounded transport reads/writes and response-frame waits.
    pub fn connect_with_timeout(
        endpoint: &IpcEndpoint,
        timeout: Duration,
    ) -> Result<Self, IpcConnectError> {
        if timeout.is_zero() {
            return Err(IpcConnectError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "IPC client timeout must be positive",
            )));
        }
        #[cfg(unix)]
        {
            let IpcEndpoint::UnixSocket(path) = endpoint;
            unix_impl::connect_client(path, timeout)
        }
        #[cfg(windows)]
        {
            let IpcEndpoint::NamedPipe(name) = endpoint;
            windows_impl::connect_client(name, timeout)
        }
    }

    /// Send one request with [`PROTOCOL_VERSION`] and wait for its structured response.
    pub fn request(&mut self, request: Request) -> Result<Response, IpcClientError> {
        self.request_with_version(PROTOCOL_VERSION, request)
    }

    /// Send one request with an explicit `protocol_version` (useful for version negotiation tests).
    pub fn request_with_version(
        &mut self,
        protocol_version: u32,
        request: Request,
    ) -> Result<Response, IpcClientError> {
        let env = RequestEnvelope {
            protocol_version,
            request,
        };
        let mut line = serde_json::to_vec(&env)
            .map_err(|e| IpcClientError::Protocol(format!("failed to encode IPC request: {e}")))?;
        line.push(b'\n');
        self.writer
            .write_all(&line)
            .map_err(IpcClientError::Io)?;
        self.writer.flush().map_err(IpcClientError::Io)?;

        let frame = self
            .reader
            .read_frame(MAX_FRAME_BYTES, None, self.timeout, None)
            .map_err(IpcClientError::Io)?;

        let raw = match frame {
            ReadFrame::Eof => {
                return Err(IpcClientError::Io(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "daemon closed IPC connection before responding",
                )));
            }
            ReadFrame::TooLarge => {
                return Err(IpcClientError::Protocol(format!(
                    "daemon response exceeded {MAX_FRAME_BYTES} bytes"
                )));
            }
            ReadFrame::Line(buf) => buf,
        };

        let header: VersionHeader = serde_json::from_slice(&raw)
            .map_err(|e| IpcClientError::Protocol(format!("malformed daemon response: {e}")))?;

        // Authoritative version check: if the daemon's protocol version differs from ours,
        // ALWAYS surface VersionMismatch rather than decoding a potentially incompatible error body.
        if header.protocol_version != PROTOCOL_VERSION {
            return Err(IpcClientError::Daemon(DaemonError::VersionMismatch {
                daemon: header.protocol_version,
                client: PROTOCOL_VERSION,
            }));
        }

        let response: ResponseEnvelope = serde_json::from_slice(&raw)
            .map_err(|e| IpcClientError::Protocol(format!("malformed daemon response: {e}")))?;
        match response {
            ResponseEnvelope::Ok { response, .. } => Ok(response),
            ResponseEnvelope::Err { error, .. } => Err(IpcClientError::Daemon(error)),
        }
    }
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::OsStr;
    use std::fs::{DirBuilder, File, OpenOptions, Permissions, TryLockError};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{
        DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt,
    };
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::Path;
    use std::sync::LazyLock;
    use std::thread;

    static ACTIVE_INSTANCE_LOCKS: LazyLock<Mutex<HashSet<(u64, u64)>>> =
        LazyLock::new(|| Mutex::new(HashSet::new()));

    pub(super) fn current_uid() -> u32 {
        // SAFETY: `geteuid` has no preconditions and is always safe to call.
        unsafe { libc::geteuid() }
    }

    #[cfg(test)]
    pub(super) fn resolve_unix_socket_path(
        xdg_runtime_dir: Option<&OsStr>,
        xdg_cache_home: Option<&OsStr>,
        home: Option<&OsStr>,
        uid: u32,
    ) -> PathBuf {
        moncontrol_hid::resolve_runtime_dir(xdg_runtime_dir, xdg_cache_home, home, uid)
            .join("daemon.sock")
    }

    fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
        #[cfg(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        {
            let mut euid: libc::uid_t = 0;
            let mut egid: libc::gid_t = 0;
            // SAFETY: `stream.as_raw_fd()` is a live Unix domain socket fd; out pointers are valid.
            let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut euid, &mut egid) };
            if rc != 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(euid)
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let mut cred = libc::ucred {
                pid: 0,
                uid: 0,
                gid: 0,
            };
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            // SAFETY: `stream.as_raw_fd()` is a live Unix domain socket fd; buffer holds `ucred`.
            let rc = unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    (&mut cred as *mut libc::ucred).cast::<libc::c_void>(),
                    &mut len,
                )
            };
            if rc != 0 {
                return Err(io::Error::last_os_error());
            }
            if (len as usize) < std::mem::size_of::<libc::ucred>() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "truncated SO_PEERCRED response",
                ));
            }
            Ok(cred.uid)
        }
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
                    "IPC socket ancestor path must be a directory and not a symlink",
                ));
            }
            if meta.uid() != uid {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "IPC socket ancestor directory is not owned by the current user",
                ));
            }
            if meta.mode() & 0o022 != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "IPC socket ancestor directory has unsafe group/world write permissions",
                ));
            }
        }
        Ok(())
    }

    /// Prepare the socket parent directory safely.
    ///
    /// * If we create the directory ourselves (or it is our dedicated default runtime dir),
    ///   enforce mode `0o700`. Missing intermediate parent directories are created safely with
    ///   mode `0o700` and verified to be non-symlink directories owned by `uid`.
    /// * If the directory already existed and is NOT our dedicated runtime directory (e.g.
    ///   an override via `MONCONTROL_IPC_ENDPOINT`), NEVER silently `chmod` it; instead verify
    ///   it is a non-symlink directory owned by `uid` and not group/world-writable
    ///   (`mode & 0o022 == 0`), rejecting unsuitable parents with `PermissionDenied`.
    fn prepare_socket_parent(parent: &Path, uid: u32) -> io::Result<()> {
        let is_managed_runtime_dir = parent == moncontrol_hid::default_runtime_dir();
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
                "IPC socket parent must be a directory and not a symlink",
            ));
        }
        if meta.uid() != uid {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC socket parent directory is not owned by the current user",
            ));
        }
        let mode = meta.mode() & 0o777;
        if created || is_managed_runtime_dir {
            if mode != 0o700 {
                std::fs::set_permissions(parent, Permissions::from_mode(0o700))?;
            }
        } else if mode & 0o022 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "IPC socket parent directory {:?} has unsafe mode {:04o} (group/world writable)",
                    parent, mode
                ),
            ));
        }
        Ok(())
    }

    struct UnixInstanceLock {
        file: File,
        key: (u64, u64),
    }

    impl UnixInstanceLock {
        fn acquire(socket_path: &Path, uid: u32) -> Result<Self, IpcStartError> {
            let parent = socket_path.parent().ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "IPC socket path has no parent directory",
                )
            })?;
            let stem = socket_path
                .file_stem()
                .or_else(|| socket_path.file_name())
                .unwrap_or_else(|| OsStr::new("daemon"));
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
                let mut active = ACTIVE_INSTANCE_LOCKS
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                if !active.insert(key) {
                    return Err(IpcStartError::AlreadyRunning);
                }
            }

            // Cross-process exclusive OS lock prevents concurrent starters from racing on
            // stale-socket probe/unlink or shutdown cleanup.
            match file.try_lock() {
                Ok(()) => Ok(Self { file, key }),
                Err(TryLockError::WouldBlock) => {
                    ACTIVE_INSTANCE_LOCKS
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .remove(&key);
                    Err(IpcStartError::AlreadyRunning)
                }
                Err(TryLockError::Error(e)) => {
                    ACTIVE_INSTANCE_LOCKS
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .remove(&key);
                    Err(IpcStartError::Io(e))
                }
            }
        }
    }

    impl Drop for UnixInstanceLock {
        fn drop(&mut self) {
            let _ = self.file.unlock();
            ACTIVE_INSTANCE_LOCKS
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&self.key);
        }
    }

    fn probe_live_daemon(path: &Path) -> Result<bool, io::Error> {
        match UnixStream::connect(path) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                if let Ok(mut writer) = stream.try_clone() {
                    let env = RequestEnvelope {
                        protocol_version: PROTOCOL_VERSION,
                        request: Request::Ping,
                    };
                    if let Ok(mut bytes) = serde_json::to_vec(&env) {
                        bytes.push(b'\n');
                        let _ = writer.write_all(&bytes);
                        let _ = writer.flush();
                        let mut reader = LineReader::new(stream);
                        let _ = reader.read_frame(
                            MAX_FRAME_BYTES,
                            None,
                            Duration::from_millis(500),
                            None,
                        );
                    }
                }
                Ok(true)
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                ) =>
            {
                Ok(false)
            }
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
            let _ = unsafe {
                libc::write(
                    self.wake_write.as_raw_fd(),
                    byte.as_ptr().cast::<libc::c_void>(),
                    1,
                )
            };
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
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "IPC socket path has no parent directory",
            )
        })?;
        prepare_socket_parent(parent, uid)?;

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

        let accept_thread = thread::Builder::new()
            .name("moncontrol-ipc-accept".into())
            .spawn(move || {
                let mut fds = [
                    libc::pollfd {
                        fd: listener.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: wake_read.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    },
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
                                error: DaemonError::Busy {
                                    message: "too many concurrent IPC clients".into(),
                                },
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
                        match thread::Builder::new()
                            .name("moncontrol-ipc-conn".into())
                            .spawn(move || {
                                let _guard = conn_guard;
                                handle_connection(stream, writer, &sender_clone, &shutdown_clone);
                            }) {
                            Ok(h) => {
                                accept_conn_handles
                                    .lock()
                                    .unwrap_or_else(|p| p.into_inner())
                                    .push(h);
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

    pub(super) fn connect_client(path: &Path, timeout: Duration) -> Result<IpcClient, IpcConnectError> {
        let uid = current_uid();
        match std::fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
                    return Err(IpcConnectError::Io(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "IPC endpoint is not a Unix domain socket",
                    )));
                }
                if meta.uid() != uid {
                    return Err(IpcConnectError::Io(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "IPC socket is not owned by the current user",
                    )));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(IpcConnectError::NotRunning);
            }
            Err(e) => return Err(IpcConnectError::Io(e)),
        }

        let stream = UnixStream::connect(path).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
                IpcConnectError::NotRunning
            }
            _ => IpcConnectError::Io(e),
        })?;

        // Authenticate the listening daemon's UID before transmitting any request bytes.
        let puid = peer_uid(&stream).map_err(IpcConnectError::Io)?;
        if puid != uid {
            return Err(IpcConnectError::Io(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("IPC daemon peer UID {puid} does not match current user UID {uid}"),
            )));
        }

        stream
            .set_read_timeout(Some(READ_SLICE_TIMEOUT.min(timeout)))
            .map_err(IpcConnectError::Io)?;
        stream
            .set_write_timeout(Some(timeout))
            .map_err(IpcConnectError::Io)?;
        let writer = stream.try_clone().map_err(IpcConnectError::Io)?;
        Ok(IpcClient {
            timeout,
            reader: LineReader::new(stream),
            writer,
        })
    }
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;
    use std::thread;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE,
        ERROR_INSUFFICIENT_BUFFER, ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
        ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
    };
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileType, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE,
        FILE_FLAG_OVERLAPPED, FILE_TYPE_PIPE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
        SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
        PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, OpenProcessToken, SetEvent, WaitForMultipleObjects,
        INFINITE,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn validate_local_pipe_name(name: &str) -> io::Result<()> {
        let Some(rest) = name.strip_prefix(r"\\.\pipe\") else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                r"Windows IPC endpoint must be a local named pipe (\\.\pipe\...)",
            ));
        };
        if rest.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Windows IPC named pipe name must not be empty",
            ));
        }
        Ok(())
    }

    fn current_user_token_buf() -> Option<Vec<u8>> {
        let mut token: HANDLE = ptr::null_mut();
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle valid for the calling process.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let mut needed: u32 = 0;
        // SAFETY: probing required buffer size with null buffer and zero length.
        let _ = unsafe { GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed) };
        if needed == 0 || unsafe { GetLastError() } != ERROR_INSUFFICIENT_BUFFER {
            // SAFETY: `token` was opened by OpenProcessToken.
            unsafe { CloseHandle(token) };
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        // SAFETY: `buf` has length `needed`, validly sized for TOKEN_USER.
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr() as *mut c_void,
                needed,
                &mut needed,
            )
        };
        // SAFETY: `token` was opened by OpenProcessToken.
        unsafe { CloseHandle(token) };
        if ok == 0 {
            return None;
        }
        Some(buf)
    }

    fn current_user_sid() -> Option<String> {
        let buf = current_user_token_buf()?;
        // SAFETY: `buf` contains a valid TOKEN_USER populated by GetTokenInformation.
        let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
        let mut str_sid: *mut u16 = ptr::null_mut();
        // SAFETY: `user.User.Sid` is valid for the lifetime of `buf`.
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut str_sid) } == 0 || str_sid.is_null()
        {
            return None;
        }
        // SAFETY: `str_sid` is a NUL-terminated UTF-16 string allocated by Windows.
        let mut len = 0usize;
        while unsafe { *str_sid.add(len) } != 0 {
            len += 1;
        }
        let slice = unsafe { std::slice::from_raw_parts(str_sid, len) };
        let sid = String::from_utf16_lossy(slice);
        // SAFETY: `str_sid` was allocated by ConvertSidToStringSidW and must be freed via LocalFree.
        unsafe { LocalFree(str_sid as *mut c_void) };
        Some(sid)
    }

    /// Stable pipe discovery name without a protocol-version suffix so future protocol
    /// upgrades meet at the same endpoint and cleanly surface `VersionMismatch`.
    pub(super) fn default_pipe_name() -> String {
        if let Some(sid) = current_user_sid() {
            return format!(r"\\.\pipe\moncontrol-{sid}");
        }
        let user: String = std::env::var("USERNAME")
            .unwrap_or_else(|_| "user".into())
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        format!(r"\\.\pipe\moncontrol-{user}")
    }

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

    struct OwnedEvent(HANDLE);

    // SAFETY: Win32 event handles can be signaled and waited on from any thread.
    unsafe impl Send for OwnedEvent {}
    unsafe impl Sync for OwnedEvent {}

    impl OwnedEvent {
        fn new_manual_reset() -> io::Result<Self> {
            // SAFETY: null attributes and unnamed manual-reset initially-unsignaled event.
            let h = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(h))
        }

        fn signal(&self) {
            // SAFETY: `self.0` is a valid event handle owned by `self`.
            let _ = unsafe { SetEvent(self.0) };
        }

        fn raw(&self) -> HANDLE {
            self.0
        }
    }

    impl Drop for OwnedEvent {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` was created by CreateEventW and is closed once on drop.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    pub(super) struct PipeHandle {
        handle: HANDLE,
        is_server: bool,
    }

    // SAFETY: Overlapped Win32 named-pipe handles support concurrent I/O with distinct OVERLAPPED structs.
    unsafe impl Send for PipeHandle {}
    unsafe impl Sync for PipeHandle {}

    impl Drop for PipeHandle {
        fn drop(&mut self) {
            // Never call blocking `FlushFileBuffers` on drop: an idle or dead client would hang shutdown.
            if self.is_server {
                // SAFETY: `self.handle` is a valid server-side named pipe handle.
                unsafe { DisconnectNamedPipe(self.handle) };
            }
            // SAFETY: `self.handle` is an owned Win32 handle closed once here.
            unsafe { CloseHandle(self.handle) };
        }
    }

    fn wait_overlapped(
        handle: HANDLE,
        ov: &mut OVERLAPPED,
        io_event: HANDLE,
        shutdown_event: Option<HANDLE>,
        timeout_ms: u32,
    ) -> io::Result<u32> {
        let mut handles = [io_event, ptr::null_mut()];
        let count = if let Some(sh) = shutdown_event {
            handles[1] = sh;
            2
        } else {
            1
        };

        // SAFETY: `handles[..count]` are valid event handles alive for the duration of the call.
        let wait_rc = unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, timeout_ms) };
        if wait_rc == WAIT_OBJECT_0 {
            let mut transferred: u32 = 0;
            // SAFETY: `ov` completed because `io_event` was signaled.
            if unsafe { GetOverlappedResult(handle, ov, &mut transferred, 0) } != 0 {
                return Ok(transferred);
            }
            return Err(io::Error::last_os_error());
        }

        // Cancel pending I/O and synchronously wait for kernel completion before `ov` and any
        // caller buffer leave the stack!
        // SAFETY: `handle` and `ov` are still valid and live on this stack frame.
        unsafe { CancelIoEx(handle, ov) };
        let mut transferred: u32 = 0;
        // SAFETY: `bWait = 1` guarantees the kernel finishes touching `ov` and buffer before return.
        if unsafe { GetOverlappedResult(handle, ov, &mut transferred, 1) } != 0 {
            return Ok(transferred);
        }
        let err = io::Error::last_os_error();
        if wait_rc == WAIT_TIMEOUT {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "IPC pipe operation timed out",
            ));
        }
        if shutdown_event.is_some() && wait_rc == WAIT_OBJECT_0 + 1 {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "IPC server shutting down",
            ));
        }
        Err(err)
    }

    pub(super) struct OverlappedPipeReader {
        pipe: Arc<PipeHandle>,
        shutdown: Option<Arc<OwnedEvent>>,
        read_timeout: Duration,
    }

    impl Read for OverlappedPipeReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let io_event = OwnedEvent::new_manual_reset()?;
            let mut ov = OVERLAPPED {
                hEvent: io_event.raw(),
                ..OVERLAPPED::default()
            };
            let to_read = buf.len().min(u32::MAX as usize) as u32;
            let mut read_bytes: u32 = 0;
            // SAFETY: `buf` and `ov` stay valid until either immediate completion or `wait_overlapped` completes/cancels.
            let ok = unsafe {
                ReadFile(
                    self.pipe.handle,
                    buf.as_mut_ptr(),
                    to_read,
                    &mut read_bytes,
                    &mut ov,
                )
            };
            if ok != 0 {
                return Ok(read_bytes as usize);
            }
            let code = unsafe { GetLastError() };
            match code {
                ERROR_BROKEN_PIPE | ERROR_NO_DATA => Ok(0),
                ERROR_IO_PENDING => {
                    let timeout_ms = self.read_timeout.as_millis().min(u32::MAX as u128) as u32;
                    match wait_overlapped(
                        self.pipe.handle,
                        &mut ov,
                        io_event.raw(),
                        self.shutdown.as_ref().map(|e| e.raw()),
                        timeout_ms,
                    ) {
                        Ok(n) => Ok(n as usize),
                        Err(e)
                            if matches!(
                                e.raw_os_error(),
                                Some(c) if c == ERROR_BROKEN_PIPE as i32 || c == ERROR_NO_DATA as i32
                            ) =>
                        {
                            Ok(0)
                        }
                        Err(e)
                            if e.kind() == io::ErrorKind::Interrupted
                                || e.raw_os_error() == Some(ERROR_OPERATION_ABORTED as i32) =>
                        {
                            if self.shutdown.is_some() {
                                Ok(0)
                            } else {
                                Err(io::Error::new(
                                    io::ErrorKind::TimedOut,
                                    "IPC pipe read cancelled",
                                ))
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                other => Err(io::Error::from_raw_os_error(other as i32)),
            }
        }
    }

    pub(super) struct OverlappedPipeWriter {
        pipe: Arc<PipeHandle>,
        shutdown: Option<Arc<OwnedEvent>>,
        write_timeout: Duration,
    }

    impl Write for OverlappedPipeWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let io_event = OwnedEvent::new_manual_reset()?;
            let mut ov = OVERLAPPED {
                hEvent: io_event.raw(),
                ..OVERLAPPED::default()
            };
            let to_write = buf.len().min(u32::MAX as usize) as u32;
            let mut written: u32 = 0;
            // SAFETY: `buf` and `ov` stay valid until either immediate completion or `wait_overlapped` completes/cancels.
            let ok = unsafe {
                WriteFile(
                    self.pipe.handle,
                    buf.as_ptr(),
                    to_write,
                    &mut written,
                    &mut ov,
                )
            };
            if ok != 0 {
                return Ok(written as usize);
            }
            let code = unsafe { GetLastError() };
            if code != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(code as i32));
            }
            let timeout_ms = self.write_timeout.as_millis().min(u32::MAX as u128) as u32;
            wait_overlapped(
                self.pipe.handle,
                &mut ov,
                io_event.raw(),
                self.shutdown.as_ref().map(|e| e.raw()),
                timeout_ms,
            )
            .map(|n| n as usize)
        }

        fn flush(&mut self) -> io::Result<()> {
            // Never call blocking `FlushFileBuffers` on a named pipe writer.
            Ok(())
        }
    }

    fn verify_pipe_owner(handle: HANDLE) -> io::Result<()> {
        let token_buf = current_user_token_buf().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "unable to query current user SID for IPC verification",
            )
        })?;
        // SAFETY: `token_buf` holds a valid `TOKEN_USER` for the lifetime of this function.
        let expected_sid = unsafe { (*(token_buf.as_ptr() as *const TOKEN_USER)).User.Sid };
        let mut owner_sid: PSID = ptr::null_mut();
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `handle` is an open pipe handle; out pointers are valid.
        let status = unsafe {
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut owner_sid,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut sd,
            )
        };
        struct SdGuard(PSECURITY_DESCRIPTOR);
        impl Drop for SdGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    // SAFETY: `sd` was allocated by GetSecurityInfo and must be freed via LocalFree.
                    unsafe { LocalFree(self.0) };
                }
            }
        }
        let _sd_guard = SdGuard(sd);
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        // SAFETY: `owner_sid` points into `sd` (alive via `_sd_guard`); `expected_sid` points into `token_buf`.
        if owner_sid.is_null() || unsafe { EqualSid(owner_sid, expected_sid) } == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC named pipe is not owned by the current user",
            ));
        }
        Ok(())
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
        let pipe_mode =
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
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
        let mut ov = OVERLAPPED {
            hEvent: io_event.raw(),
            ..OVERLAPPED::default()
        };
        // SAFETY: `handle` is an overlapped server-side pipe handle; `ov` stays alive through wait/cancel.
        let ok = unsafe { ConnectNamedPipe(handle, &mut ov) };
        if ok != 0 {
            return Ok(true);
        }
        let code = unsafe { GetLastError() };
        match code {
            ERROR_PIPE_CONNECTED => Ok(true),
            ERROR_IO_PENDING => {
                match wait_overlapped(
                    handle,
                    &mut ov,
                    io_event.raw(),
                    Some(shutdown_event),
                    INFINITE,
                ) {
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

        let accept_thread = thread::Builder::new()
            .name("moncontrol-ipc-accept".into())
            .spawn(move || {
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

                    let pipe = Arc::new(PipeHandle {
                        handle: current_handle,
                        is_server: true,
                    });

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
                            error: DaemonError::Busy {
                                message: "too many concurrent IPC clients".into(),
                            },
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
                    match thread::Builder::new()
                        .name("moncontrol-ipc-conn".into())
                        .spawn(move || {
                            let _guard = conn_guard;
                            handle_connection(reader, writer, &sender_clone, &shutdown_clone);
                        }) {
                        Ok(h) => {
                            accept_conn_handles
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .push(h);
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

    pub(super) fn connect_client(name: &str, timeout: Duration) -> Result<IpcClient, IpcConnectError> {
        validate_local_pipe_name(name).map_err(IpcConnectError::Io)?;
        let wide = to_wide(name);
        let flags = FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION;
        let start = Instant::now();
        let handle = loop {
            // SAFETY: `wide` is NUL-terminated; flags request overlapped local pipe open with identification QoS.
            let h = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ | GENERIC_WRITE,
                    0,
                    ptr::null(),
                    OPEN_EXISTING,
                    flags,
                    ptr::null_mut(),
                )
            };
            if h != INVALID_HANDLE_VALUE {
                break h;
            }
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::NotFound {
                return Err(IpcConnectError::NotRunning);
            }
            if err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) {
                if start.elapsed() >= timeout {
                    return Err(IpcConnectError::Io(err));
                }
                let wait_ms = timeout.saturating_sub(start.elapsed()).as_millis().clamp(1, 200) as u32;
                // SAFETY: `wide` is NUL-terminated.
                let _ = unsafe { WaitNamedPipeW(wide.as_ptr(), wait_ms) };
                continue;
            }
            return Err(IpcConnectError::Io(err));
        };

        let pipe = Arc::new(PipeHandle {
            handle,
            is_server: false,
        });

        // Verify the opened handle is genuinely a named pipe and owned by the current user
        // BEFORE sending any bytes.
        // SAFETY: `pipe.handle` is a valid open handle.
        if unsafe { GetFileType(pipe.handle) } != FILE_TYPE_PIPE {
            return Err(IpcConnectError::Io(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "IPC endpoint handle is not a named pipe",
            )));
        }
        verify_pipe_owner(pipe.handle).map_err(IpcConnectError::Io)?;

        let reader = OverlappedPipeReader {
            pipe: Arc::clone(&pipe),
            shutdown: None,
            read_timeout: READ_SLICE_TIMEOUT.min(timeout),
        };
        let writer = OverlappedPipeWriter {
            pipe,
            shutdown: None,
            write_timeout: timeout,
        };
        Ok(IpcClient {
            timeout,
            reader: LineReader::new(reader),
            writer,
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

        let p = resolve_unix_socket_path(Some(xdg.as_os_str()), None, Some(home.as_os_str()), uid);
        assert_eq!(p, xdg.join("moncontrol").join("daemon.sock"));
        assert!(p.as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES);

        #[cfg(target_os = "macos")]
        let expected_home_cache = home
            .join("Library")
            .join("Caches")
            .join("moncontrol")
            .join("daemon.sock");
        #[cfg(not(target_os = "macos"))]
        let expected_home_cache = home.join(".cache").join("moncontrol").join("daemon.sock");

        // Symlink XDG_RUNTIME_DIR must be rejected in favor of user-owned home cache.
        let link = base.join("xdg-link");
        symlink(&xdg, &link).expect("create symlink");
        let p_link =
            resolve_unix_socket_path(Some(link.as_os_str()), None, Some(home.as_os_str()), uid);
        assert_eq!(p_link, expected_home_cache);

        // Unset XDG_RUNTIME_DIR uses user-owned home cache (never $TMPDIR or /tmp when HOME is valid).
        let p_none = resolve_unix_socket_path(None, None, Some(home.as_os_str()), uid);
        assert_eq!(p_none, expected_home_cache);
        assert!(p_none.as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES);

        // Unset XDG_RUNTIME_DIR with no valid HOME falls back to /tmp/moncontrol-<uid>/daemon.sock.
        let p_no_home = resolve_unix_socket_path(None, None, None, uid);
        assert_eq!(
            p_no_home,
            PathBuf::from(format!("/tmp/moncontrol-{uid}/daemon.sock"))
        );
        assert!(p_no_home.as_os_str().as_bytes().len() < MAX_UNIX_SOCKET_PATH_BYTES);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unix_ipc_server_starts_and_connects_in_home_cache_fallback_with_0700() {
        use crate::service::ServiceWorker;
        use crate::transport::{
            HardwareTransport, PlanTxError, PlanTxOutcome, RawDeviceRead, RawReportsRead,
        };
        use crate::DaemonConfig;
        use moncontrol_hid::{DeviceInfo, HidError, ReminderReplyOutcome};
        use moncontrol_protocol::model::ModelId;
        use moncontrol_protocol::plan::{Plan, Refusal};
        use moncontrol_protocol::reminder::{ReminderEvent, ReminderReply};
        use std::os::unix::fs::MetadataExt;

        struct StubTransport;

        impl HardwareTransport for StubTransport {
            type ReminderHandle = ();

            fn list(&self) -> Result<Vec<DeviceInfo>, HidError> {
                Ok(Vec::new())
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
                F: FnOnce(ModelId, &[u8], &[u8], Option<bool>) -> Result<Plan, Refusal>,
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

            fn poll_reminder(
                &self,
                _path: &str,
            ) -> Result<(Vec<u8>, Self::ReminderHandle), HidError> {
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

        let socket_path = resolve_unix_socket_path(None, None, Some(home.as_os_str()), uid);
        assert!(
            socket_path.starts_with(&home),
            "fallback socket must reside under HOME, got {socket_path:?}"
        );
        let runtime_dir = socket_path.parent().expect("socket parent").to_path_buf();
        let endpoint = IpcEndpoint::unix_socket(&socket_path);

        let (mut worker, sender) =
            ServiceWorker::spawn(StubTransport, &DaemonConfig::default(), |_| {})
                .expect("spawn stub worker");
        let mut server = IpcServer::start(endpoint.clone(), sender)
            .expect("start IPC server in nested home cache fallback");

        let dir_meta = std::fs::symlink_metadata(&runtime_dir).expect("runtime dir metadata");
        assert_eq!(dir_meta.mode() & 0o777, 0o700);
        assert_eq!(dir_meta.uid(), uid);

        let mut client = IpcClient::connect(&endpoint).expect("connect to fallback sock");
        let resp = client.request(Request::Ping).expect("ping roundtrip");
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
            .read_frame(
                MAX_FRAME_BYTES,
                None,
                Duration::from_secs(1),
                None,
            )
            .err()
            .expect("unterminated frame at EOF must error");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }
}
