//! HID transport for the MSI MPG 322UR QD-OLED X24.
//!
//! Device: USB 1462:3FA4, interface 0 (`MI_00`). Two exchanges are used:
//! * Feature report 0x11, 257 bytes: combined values/status reads and the combined write.
//! * Output/Input report 0x01, 64 bytes: standard single-command reads (only the HDR read).
//!
//! Every exchange holds the same named mutex as the vendor DLL (`USB_HID`, Windows) so we
//! never interleave with a running Gaming Intelligence instance.

use std::time::{Duration, Instant};
use x24_protocol::codec::{self, Payload, PAYLOAD_LEN, REPORT_ID, STATUS_HEADER, STATUS_QUERY, VALUES_HEADER, VALUES_QUERY};

pub const VID: u16 = 0x1462;
pub const PID: u16 = 0x3FA4;
pub const INTERFACE: i32 = 0;
const FEATURE_LEN: usize = 1 + PAYLOAD_LEN;
const SHORT_LEN: usize = 64;

/// Standard HDR read, CommandType 83 (`5800190\r`); answer `5b00190XXX\r`.
const HDR_QUERY: &[u8] = b"5800190\r";
const HDR_ANSWER_PREFIX: &[u8] = b"5b00190";

#[derive(Debug)]
pub enum HidError {
    NotFound,
    Hid(hidapi::HidError),
    /// No matching response within the deadline.
    Timeout { what: &'static str },
    BadResponse { what: &'static str, raw: Vec<u8> },
    /// Another process (normally Gaming Intelligence) holds the device lock.
    Busy,
}

impl std::fmt::Display for HidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HidError::NotFound => write!(f, "MSI X24 (1462:3FA4 interface 0) not found"),
            HidError::Hid(e) => write!(f, "HID error: {e}"),
            HidError::Timeout { what } => write!(f, "timed out waiting for {what}"),
            HidError::BadResponse { what, raw } => write!(f, "unexpected {what} response: {:02X?}", &raw[..raw.len().min(16)]),
            HidError::Busy => write!(f, "device is in use by another program (close MSI Gaming Intelligence)"),
        }
    }
}
impl std::error::Error for HidError {}
impl From<hidapi::HidError> for HidError {
    fn from(e: hidapi::HidError) -> Self {
        HidError::Hid(e)
    }
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub path: String,
    pub serial: Option<String>,
    pub product: Option<String>,
}

pub fn list() -> Result<Vec<DeviceInfo>, HidError> {
    let api = hidapi::HidApi::new()?;
    Ok(api
        .device_list()
        .filter(|d| d.vendor_id() == VID && d.product_id() == PID && d.interface_number() == INTERFACE)
        .map(|d| DeviceInfo {
            path: d.path().to_string_lossy().into_owned(),
            serial: d.serial_number().map(str::to_owned),
            product: d.product_string().map(str::to_owned),
        })
        .collect())
}

pub struct Monitor {
    dev: hidapi::HidDevice,
    lock: lock::NamedLock,
    pub info: DeviceInfo,
}

impl Monitor {
    /// Open the first X24, or the one whose HID path equals `path`.
    pub fn open(path: Option<&str>) -> Result<Monitor, HidError> {
        let api = hidapi::HidApi::new()?;
        let d = api
            .device_list()
            .filter(|d| d.vendor_id() == VID && d.product_id() == PID && d.interface_number() == INTERFACE)
            .find(|d| path.is_none_or(|p| d.path().to_string_lossy() == p))
            .ok_or(HidError::NotFound)?;
        let info = DeviceInfo {
            path: d.path().to_string_lossy().into_owned(),
            serial: d.serial_number().map(str::to_owned),
            product: d.product_string().map(str::to_owned),
        };
        let dev = d.open_device(&api)?;
        Ok(Monitor { dev, lock: lock::NamedLock::new()?, info })
    }

    /// One Feature exchange: SetFeature(request), then GetFeature until a response whose
    /// header is `expect` arrives (the device may first return a stale report).
    fn feature_exchange(&self, request: &Payload, expect: &[u8; 6], deadline: Duration, what: &'static str) -> Result<Payload, HidError> {
        let _g = self.lock.acquire(Duration::from_secs(3))?;
        let mut tx = [0u8; FEATURE_LEN];
        tx[0] = REPORT_ID;
        tx[1..].copy_from_slice(request);
        self.dev.send_feature_report(&tx)?;
        let start = Instant::now();
        loop {
            let mut rx = [0u8; FEATURE_LEN];
            rx[0] = REPORT_ID;
            // A failed read (Windows ERROR_GEN_FAILURE = 31) is transient while the scaler works.
            if let Ok(n) = self.dev.get_feature_report(&mut rx) {
                if n >= FEATURE_LEN && rx[0] == REPORT_ID && &rx[1..7] == expect {
                    return Ok(rx[1..].try_into().expect("256"));
                }
            }
            if start.elapsed() > deadline {
                return Err(HidError::Timeout { what });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn query(q: &[u8; 8]) -> Payload {
        let mut p = [0u8; PAYLOAD_LEN];
        p[..8].copy_from_slice(q);
        p
    }

    /// `5800<00`: current values. Validated (header + CR).
    pub fn read_values(&self) -> Result<Payload, HidError> {
        let p = self.feature_exchange(&Self::query(VALUES_QUERY), VALUES_HEADER, Duration::from_secs(2), "values report")?;
        codec::check_values_report(&p).map_err(|_| HidError::BadResponse { what: "values", raw: p.to_vec() })?;
        Ok(p)
    }

    /// `5800<10`: availability/status. Validated (header + CR).
    pub fn read_status(&self) -> Result<Payload, HidError> {
        let p = self.feature_exchange(&Self::query(STATUS_QUERY), STATUS_HEADER, Duration::from_secs(2), "status report")?;
        codec::check_status_report(&p).map_err(|_| HidError::BadResponse { what: "status", raw: p.to_vec() })?;
        Ok(p)
    }

    /// Read both reports twice and require identical results, so a write is never planned
    /// from a stale or half-updated snapshot.
    pub fn read_stable(&self) -> Result<(Payload, Payload), HidError> {
        for _ in 0..3 {
            let a = (self.read_values()?, self.read_status()?);
            let b = (self.read_values()?, self.read_status()?);
            if a == b {
                return Ok(a);
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        Err(HidError::Timeout { what: "a stable snapshot" })
    }

    /// Standard 64-byte HDR read (CommandType 83). Returns true when HDR is active.
    pub fn read_hdr(&self) -> Result<bool, HidError> {
        let _g = self.lock.acquire(Duration::from_secs(3))?;
        let mut tx = [0u8; SHORT_LEN];
        tx[0] = 0x01;
        tx[1..1 + HDR_QUERY.len()].copy_from_slice(HDR_QUERY);
        self.dev.write(&tx)?;
        let start = Instant::now();
        loop {
            let mut rx = [0u8; SHORT_LEN];
            let n = self.dev.read_timeout(&mut rx, 200)?;
            // hidapi strips the report ID on some platforms; accept both layouts.
            let body = if n > 0 && rx[0] == 0x01 { &rx[1..n] } else { &rx[..n] };
            if body.starts_with(HDR_ANSWER_PREFIX) {
                let digits = &body[HDR_ANSWER_PREFIX.len()..];
                let end = digits.iter().position(|&b| b == b'\r').unwrap_or(digits.len());
                let v: i32 = std::str::from_utf8(&digits[..end]).ok().and_then(|s| s.parse().ok())
                    .ok_or_else(|| HidError::BadResponse { what: "HDR", raw: body.to_vec() })?;
                return Ok(v != 0);
            }
            if start.elapsed() > Duration::from_millis(1500) {
                return Err(HidError::Timeout { what: "HDR status" });
            }
        }
    }

    /// Send a combined write payload produced by `x24_protocol::plan::plan_set`.
    ///
    /// Mirrors `MSILedDll._LongCMD` + `Nuvoton.LongCMD`: SetFeature, then GetFeature for up to
    /// 2 s; the app treats `5600+\r` as accepted. On no ACK the app sleeps 2 s and resends once;
    /// we never resend automatically — the caller re-reads and verifies instead.
    pub fn write_values(&self, payload: &Payload) -> Result<(), HidError> {
        if &payload[..6] != VALUES_HEADER || payload[codec::VALUES_CR] != b'\r' {
            return Err(HidError::BadResponse { what: "outgoing payload", raw: payload.to_vec() });
        }
        let _g = self.lock.acquire(Duration::from_secs(3))?;
        let mut tx = [0u8; FEATURE_LEN];
        tx[0] = REPORT_ID;
        tx[1..].copy_from_slice(payload);
        self.dev.send_feature_report(&tx)?;
        let start = Instant::now();
        loop {
            let mut rx = [0u8; FEATURE_LEN];
            rx[0] = REPORT_ID;
            if let Ok(n) = self.dev.get_feature_report(&mut rx) {
                if n >= 7 && rx[0] == REPORT_ID {
                    let body = &rx[1..];
                    if body.starts_with(b"5600+\r") {
                        return Ok(());
                    }
                }
            }
            if start.elapsed() > Duration::from_secs(2) {
                return Err(HidError::Timeout { what: "write acknowledgement" });
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

mod lock {
    //! Cross-process exclusion with the vendor DLL.
    use super::HidError;
    use std::time::Duration;

    #[cfg(windows)]
    pub struct NamedLock(windows_sys::Win32::Foundation::HANDLE);

    #[cfg(windows)]
    unsafe impl Send for NamedLock {}
    #[cfg(windows)]
    unsafe impl Sync for NamedLock {}

    #[cfg(windows)]
    impl NamedLock {
        pub fn new() -> Result<Self, HidError> {
            use windows_sys::Win32::System::Threading::CreateMutexW;
            let name: Vec<u16> = "USB_HID\0".encode_utf16().collect();
            // SAFETY: name is NUL-terminated; null security attributes; not initially owned.
            let h = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
            if h.is_null() {
                return Err(HidError::Busy);
            }
            Ok(NamedLock(h))
        }
        pub fn acquire(&self, timeout: Duration) -> Result<Guard<'_>, HidError> {
            use windows_sys::Win32::Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0};
            use windows_sys::Win32::System::Threading::WaitForSingleObject;
            // SAFETY: valid mutex handle owned by self.
            let r = unsafe { WaitForSingleObject(self.0, timeout.as_millis() as u32) };
            if r == WAIT_OBJECT_0 || r == WAIT_ABANDONED {
                Ok(Guard(self))
            } else {
                Err(HidError::Busy)
            }
        }
    }

    #[cfg(windows)]
    impl Drop for NamedLock {
        fn drop(&mut self) {
            // SAFETY: handle created by CreateMutexW and not yet closed.
            unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
        }
    }

    #[cfg(windows)]
    pub struct Guard<'a>(&'a NamedLock);
    #[cfg(windows)]
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            // SAFETY: we own the mutex (acquired in `acquire`).
            unsafe { windows_sys::Win32::System::Threading::ReleaseMutex((self.0).0) };
        }
    }

    // Other platforms have no vendor software to coordinate with; serialize in-process only.
    #[cfg(not(windows))]
    pub struct NamedLock(std::sync::Mutex<()>);
    #[cfg(not(windows))]
    impl NamedLock {
        pub fn new() -> Result<Self, HidError> {
            Ok(NamedLock(std::sync::Mutex::new(())))
        }
        pub fn acquire(&self, _timeout: Duration) -> Result<std::sync::MutexGuard<'_, ()>, HidError> {
            self.0.lock().map_err(|_| HidError::Busy)
        }
    }
}
