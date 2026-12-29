//! Local-only owner-private IPC framing and client (Unix domain socket / Windows Named Pipe).
//!
//! Uses newline-delimited JSON (NDJSON) with 2 MiB requests and 256 KiB responses with explicit
//! protocol version negotiation so mismatched CLI/app builds fail loudly instead of
//! silently bypassing the running daemon.

pub mod wire;
use std::fmt;
use std::io::{self, Read, Write};
#[cfg(windows)]
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
pub use wire::*;

#[cfg(unix)]
use std::path::PathBuf;

/// Environment variable overriding the default local IPC endpoint.
pub const ENV_IPC_ENDPOINT: &str = "MONCONTROL_IPC_ENDPOINT";

const CLIENT_TIMEOUT: Duration = Duration::from_secs(20);
pub const READ_SLICE_TIMEOUT: Duration = Duration::from_millis(50);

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
    endpoint_override().unwrap_or_else(installed_endpoint)
}

/// Resolve only an explicit, nonempty override. Development hosts must opt in.
pub fn endpoint_override() -> Option<IpcEndpoint> {
    let raw = std::env::var_os(ENV_IPC_ENDPOINT).filter(|raw| !raw.is_empty())?;
    #[cfg(unix)]
    return Some(IpcEndpoint::UnixSocket(raw.into()));
    #[cfg(windows)]
    return Some(IpcEndpoint::NamedPipe(raw.to_string_lossy().into_owned()));
}

/// Standard application endpoint, ignoring development overrides.
pub fn installed_endpoint() -> IpcEndpoint {
    #[cfg(unix)]
    {
        IpcEndpoint::UnixSocket(moncontrol_runtime::default_runtime_dir().join("daemon.sock"))
    }

    #[cfg(windows)]
    {
        IpcEndpoint::NamedPipe(windows_impl::default_pipe_name())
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
    Daemon(RemoteError),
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

pub enum ReadFrame {
    Eof,
    Line(Vec<u8>),
    TooLarge,
}

/// Bounded NDJSON line reader that preserves unread bytes across short timeout slices,
/// strictly enforces `max_bytes`, and rejects unterminated frames at EOF.
pub struct LineReader<R> {
    inner: R,
    pending: Vec<u8>,
    eof: bool,
}

impl<R: Read> LineReader<R> {
    pub fn new(inner: R) -> Self {
        Self { inner, pending: Vec::new(), eof: false }
    }

    pub fn read_frame(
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
            return Err(io::Error::new(io::ErrorKind::InvalidData, "unterminated IPC frame at EOF"));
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
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC response read timed out"));
                }
            } else if let Some(started) = active_start {
                if started.elapsed() >= read_deadline {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC request read timed out"));
                }
            } else if let Some(idle) = idle_deadline
                && wait_start.elapsed() >= idle
            {
                return Ok(ReadFrame::Eof);
            }

            match self.inner.read(&mut chunk) {
                Ok(0) => {
                    self.eof = true;
                    if shutdown.is_some_and(|flag| flag.load(Ordering::Relaxed)) || self.pending.is_empty() {
                        self.pending.clear();
                        return Ok(ReadFrame::Eof);
                    }
                    self.pending.clear();
                    return Err(io::Error::new(io::ErrorKind::InvalidData, "unterminated IPC frame at EOF"));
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
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
    }
}

fn encode_frame(env: &impl serde::Serialize) -> serde_json::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(env)?;
    line.push(b'\n');
    Ok(line)
}

/// Write one complete NDJSON envelope, including the line terminator.
pub fn write_envelope<W: Write>(writer: &mut W, env: &impl serde::Serialize) -> io::Result<()> {
    let line = encode_frame(env).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if line.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "IPC response exceeds frame limit"));
    }
    writer.write_all(&line)?;
    writer.flush()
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
    pub fn connect_with_timeout(endpoint: &IpcEndpoint, timeout: Duration) -> Result<Self, IpcConnectError> {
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
        let env = RequestEnvelope { protocol_version, request };
        let line =
            encode_frame(&env).map_err(|e| IpcClientError::Protocol(format!("failed to encode IPC request: {e}")))?;
        if line.len() > MAX_REQUEST_BYTES {
            return Err(IpcClientError::Protocol(format!("request exceeds {MAX_REQUEST_BYTES} bytes")));
        }
        // A v17 peer can close a large GI request before reading its version.
        // Check the version on this connection before sending any oversized body.
        if line.len() > MAX_FRAME_BYTES && !matches!(self.request(Request::Ping {})?, Response::Pong) {
            return Err(IpcClientError::Protocol("unexpected response to version check".into()));
        }
        self.writer.write_all(&line).map_err(IpcClientError::Io)?;
        self.writer.flush().map_err(IpcClientError::Io)?;

        let mut timeout = self.timeout;
        let mut received_budget = false;
        loop {
            let frame = self.reader.read_frame(MAX_FRAME_BYTES, None, timeout, None).map_err(IpcClientError::Io)?;

            let raw = match frame {
                ReadFrame::Eof => {
                    return Err(IpcClientError::Io(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "daemon closed IPC connection before responding",
                    )));
                }
                ReadFrame::TooLarge => {
                    return Err(IpcClientError::Protocol(format!("daemon response exceeded {MAX_FRAME_BYTES} bytes")));
                }
                ReadFrame::Line(buf) => buf,
            };

            let header: VersionHeader = serde_json::from_slice(&raw)
                .map_err(|e| IpcClientError::Protocol(format!("malformed daemon response: {e}")))?;

            // Authoritative version check: if the daemon's protocol version differs from ours,
            // ALWAYS surface VersionMismatch rather than decoding a potentially incompatible error body.
            if header.protocol_version != PROTOCOL_VERSION {
                return Err(IpcClientError::Daemon(RemoteError::mismatch(header.protocol_version, PROTOCOL_VERSION)));
            }

            let response: ResponseEnvelope = serde_json::from_slice(&raw)
                .map_err(|e| IpcClientError::Protocol(format!("malformed daemon response: {e}")))?;
            match response {
                ResponseEnvelope::Budget { timeout_ms, .. } => {
                    if received_budget || timeout_ms == 0 {
                        return Err(IpcClientError::Protocol("invalid write budget".into()));
                    }
                    received_budget = true;
                    timeout = Duration::from_millis(timeout_ms);
                    continue;
                }
                ResponseEnvelope::Ok { response, .. } => return Ok(response),
                ResponseEnvelope::Err { error, .. } => return Err(IpcClientError::Daemon(error)),
            }
        }
    }
}

#[cfg(unix)]
pub mod unix_impl {
    use super::*;
    use moncontrol_runtime::current_uid;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::os::unix::net::UnixStream;
    use std::path::Path;
    pub fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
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
            let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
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
                return Err(io::Error::new(io::ErrorKind::InvalidData, "truncated SO_PEERCRED response"));
            }
            Ok(cred.uid)
        }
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
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => IpcConnectError::NotRunning,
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

        stream.set_read_timeout(Some(READ_SLICE_TIMEOUT.min(timeout))).map_err(IpcConnectError::Io)?;
        stream.set_write_timeout(Some(timeout)).map_err(IpcConnectError::Io)?;
        let writer = stream.try_clone().map_err(IpcConnectError::Io)?;
        Ok(IpcClient { timeout, reader: LineReader::new(stream), writer })
    }
}

#[cfg(windows)]
pub mod windows_impl {
    use super::*;
    use std::ffi::c_void;
    use std::ptr;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_INSUFFICIENT_BUFFER, ERROR_IO_PENDING, ERROR_NO_DATA,
        ERROR_OPERATION_ABORTED, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_TYPE_PIPE, GetFileType, OPEN_EXISTING, ReadFile,
        SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Pipes::{DisconnectNamedPipe, WaitNamedPipeW};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, OpenProcessToken, SetEvent, WaitForMultipleObjects,
    };

    pub fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn validate_local_pipe_name(name: &str) -> io::Result<()> {
        let Some(rest) = name.strip_prefix(r"\\.\pipe\") else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                r"Windows IPC endpoint must be a local named pipe (\\.\pipe\...)",
            ));
        };
        if rest.is_empty() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Windows IPC named pipe name must not be empty"));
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
        let ok = unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as *mut c_void, needed, &mut needed) };
        // SAFETY: `token` was opened by OpenProcessToken.
        unsafe { CloseHandle(token) };
        if ok == 0 {
            return None;
        }
        Some(buf)
    }

    pub fn current_user_sid() -> Option<String> {
        let buf = current_user_token_buf()?;
        // SAFETY: `buf` contains a valid TOKEN_USER populated by GetTokenInformation.
        let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
        let mut str_sid: *mut u16 = ptr::null_mut();
        // SAFETY: `user.User.Sid` is valid for the lifetime of `buf`.
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut str_sid) } == 0 || str_sid.is_null() {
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
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
            .collect();
        format!(r"\\.\pipe\moncontrol-{user}")
    }

    pub struct OwnedEvent(HANDLE);

    // SAFETY: Win32 event handles can be signaled and waited on from any thread.
    unsafe impl Send for OwnedEvent {}
    unsafe impl Sync for OwnedEvent {}

    impl OwnedEvent {
        pub fn new_manual_reset() -> io::Result<Self> {
            // SAFETY: null attributes and unnamed manual-reset initially-unsignaled event.
            let h = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Self(h))
        }

        pub fn signal(&self) {
            // SAFETY: `self.0` is a valid event handle owned by `self`.
            let _ = unsafe { SetEvent(self.0) };
        }

        pub fn raw(&self) -> HANDLE {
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

    pub struct PipeHandle {
        handle: HANDLE,
        is_server: bool,
    }

    // SAFETY: Overlapped Win32 named-pipe handles support concurrent I/O with distinct OVERLAPPED structs.
    unsafe impl Send for PipeHandle {}
    unsafe impl Sync for PipeHandle {}

    impl PipeHandle {
        /// # Safety
        /// Transfer exclusive ownership of a connected overlapped server pipe.
        pub unsafe fn from_server(handle: HANDLE) -> Self {
            Self { handle, is_server: true }
        }
    }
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

    /// # Safety
    /// The handles and overlapped state must remain valid until the pending operation completes.
    pub unsafe fn wait_overlapped(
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
            return Err(io::Error::new(io::ErrorKind::TimedOut, "IPC pipe operation timed out"));
        }
        if shutdown_event.is_some() && wait_rc == WAIT_OBJECT_0 + 1 {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "IPC server shutting down"));
        }
        Err(err)
    }

    pub struct OverlappedPipeReader {
        pub pipe: Arc<PipeHandle>,
        pub shutdown: Option<Arc<OwnedEvent>>,
        pub read_timeout: Duration,
    }

    impl Read for OverlappedPipeReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let io_event = OwnedEvent::new_manual_reset()?;
            let mut ov = OVERLAPPED { hEvent: io_event.raw(), ..OVERLAPPED::default() };
            let to_read = buf.len().min(u32::MAX as usize) as u32;
            let mut read_bytes: u32 = 0;
            // SAFETY: `buf` and `ov` stay valid until either immediate completion or `wait_overlapped` completes/cancels.
            let ok = unsafe { ReadFile(self.pipe.handle, buf.as_mut_ptr(), to_read, &mut read_bytes, &mut ov) };
            if ok != 0 {
                return Ok(read_bytes as usize);
            }
            let code = unsafe { GetLastError() };
            match code {
                ERROR_BROKEN_PIPE | ERROR_NO_DATA => Ok(0),
                ERROR_IO_PENDING => {
                    let timeout_ms = self.read_timeout.as_millis().min(u32::MAX as u128) as u32;
                    match unsafe {
                        wait_overlapped(
                            self.pipe.handle,
                            &mut ov,
                            io_event.raw(),
                            self.shutdown.as_ref().map(|e| e.raw()),
                            timeout_ms,
                        )
                    } {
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
                                Err(io::Error::new(io::ErrorKind::TimedOut, "IPC pipe read cancelled"))
                            }
                        }
                        Err(e) => Err(e),
                    }
                }
                other => Err(io::Error::from_raw_os_error(other as i32)),
            }
        }
    }

    pub struct OverlappedPipeWriter {
        pub pipe: Arc<PipeHandle>,
        pub shutdown: Option<Arc<OwnedEvent>>,
        pub write_timeout: Duration,
    }

    impl Write for OverlappedPipeWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let io_event = OwnedEvent::new_manual_reset()?;
            let mut ov = OVERLAPPED { hEvent: io_event.raw(), ..OVERLAPPED::default() };
            let to_write = buf.len().min(u32::MAX as usize) as u32;
            let mut written: u32 = 0;
            // SAFETY: `buf` and `ov` stay valid until either immediate completion or `wait_overlapped` completes/cancels.
            let ok = unsafe { WriteFile(self.pipe.handle, buf.as_ptr(), to_write, &mut written, &mut ov) };
            if ok != 0 {
                return Ok(written as usize);
            }
            let code = unsafe { GetLastError() };
            if code != ERROR_IO_PENDING {
                return Err(io::Error::from_raw_os_error(code as i32));
            }
            let timeout_ms = self.write_timeout.as_millis().min(u32::MAX as u128) as u32;
            unsafe {
                wait_overlapped(
                    self.pipe.handle,
                    &mut ov,
                    io_event.raw(),
                    self.shutdown.as_ref().map(|e| e.raw()),
                    timeout_ms,
                )
            }
            .map(|n| n as usize)
        }

        fn flush(&mut self) -> io::Result<()> {
            // Never call blocking `FlushFileBuffers` on a named pipe writer.
            Ok(())
        }
    }

    fn verify_pipe_owner(handle: HANDLE) -> io::Result<()> {
        let token_buf = current_user_token_buf().ok_or_else(|| {
            io::Error::new(io::ErrorKind::PermissionDenied, "unable to query current user SID for IPC verification")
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

        let pipe = Arc::new(PipeHandle { handle, is_server: false });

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
        let writer = OverlappedPipeWriter { pipe, shutdown: None, write_timeout: timeout };
        Ok(IpcClient { timeout, reader: LineReader::new(reader), writer })
    }
}
