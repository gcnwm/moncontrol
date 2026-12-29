//! Version 18. The app resolves identifiers. Unknown response keys remain usable by older clients.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;

pub const PROTOCOL_VERSION: u32 = 18;
pub const MAX_FRAME_BYTES: usize = 256 * 1024;
pub const MAX_REQUEST_BYTES: usize = 2 * 1024 * 1024;
#[derive(Debug, Deserialize)]
pub struct VersionHeader {
    pub protocol_version: u32,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestEnvelope {
    pub protocol_version: u32,
    pub request: Request,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WireReviewed {
    pub fingerprint: String,
    pub from_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Ping {},
    Activate {},
    ListDevices {},
    Settings {
        model: Option<String>,
    },
    ReadDevice {
        path: Option<String>,
    },
    ReadReports {
        path: Option<String>,
    },
    Probe {
        path: String,
        ids: Vec<u16>,
        pause: bool,
    },
    ProbeReport {
        path: Option<String>,
        pause: bool,
    },
    Action {
        path: Option<String>,
        id: String,
    },
    PlanSet {
        path: Option<String>,
        expected_serial: Option<String>,
        id: String,
        value: i32,
        #[serde(default)]
        confirm: bool,
        reviewed: Option<WireReviewed>,
        apply: bool,
    },
    /// Resolve the app's saved copy for the model opened inside the transaction.
    PlanSavedMode {
        path: Option<String>,
        expected_serial: Option<String>,
        mode: String,
        #[serde(default)]
        confirm: bool,
        reviewed: Option<WireReviewed>,
        apply: bool,
    },
    PlanSwitchMode {
        path: Option<String>,
        expected_serial: Option<String>,
        mode: String,
        gi: String,
        #[serde(default)]
        confirm: bool,
        reviewed: Option<WireReviewed>,
        apply: bool,
    },
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Model {
    pub key: String,
    pub name: String,
    pub writable: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub path: String,
    pub product: Option<String>,
    pub serial: Option<String>,
    pub model: Option<Model>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Mode {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceRead {
    pub device: Device,
    pub hdr: Option<bool>,
    pub mode: Mode,
    #[serde(default)]
    pub available_modes: Vec<String>,
    pub settings: Vec<Value>,
    pub uart_version: Option<u8>,
    #[serde(default)]
    pub short: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanExecResult {
    DryRun,
    NoChange,
    Verified,
    Mismatch,
    Unverifiable,
    Unknown,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Outcome {
    pub model: String,
    pub plan: Value,
    pub result: PlanExecResult,
    pub mismatched: Vec<usize>,
    pub fingerprint: Option<String>,
    pub from_mode: Option<String>,
    pub steps: Vec<Step>,
    pub labels: Value,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Step {
    pub wait_ms: u64,
    pub verify: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Response {
    Pong,
    Activated,
    Devices {
        devices: Vec<Device>,
    },
    Settings {
        model: Model,
        settings: Vec<Value>,
    },
    DeviceRead {
        #[serde(flatten)]
        read: Box<DeviceRead>,
    },
    Reports {
        model: String,
        values: Vec<u8>,
        status: Vec<u8>,
    },
    Probed {
        batch: Value,
    },
    ProbeReport {
        report: Value,
        text: String,
    },
    PlanOutcome {
        outcome: Box<Outcome>,
    },
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ResponseEnvelope {
    Ok { protocol_version: u32, response: Response },
    Err { protocol_version: u32, error: RemoteError },
    Budget { protocol_version: u32, timeout_ms: u64 },
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    Runtime,
    Usage,
    Refused,
    Unverified,
}
impl ErrorClass {
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Runtime => 1,
            Self::Usage => 2,
            Self::Refused => 3,
            Self::Unverified => 4,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteError {
    pub kind: String,
    pub class: ErrorClass,
    pub message: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub data: Value,
}
impl RemoteError {
    pub fn runtime(kind: &str, message: impl Into<String>) -> Self {
        Self { kind: kind.into(), class: ErrorClass::Runtime, message: message.into(), data: Value::Null }
    }
    pub fn usage(kind: &str, message: impl Into<String>) -> Self {
        Self { class: ErrorClass::Usage, ..Self::runtime(kind, message) }
    }
    pub fn unsupported() -> Self {
        Self::runtime("unsupported_request", "This MonControl app does not know this request. Update the app.")
    }
    pub fn mismatch(daemon: u32, client: u32) -> Self {
        Self {
            data: json!({"daemon":daemon,"client":client}),
            ..Self::runtime(
                "daemon_version_mismatch",
                format!(
                    "CLI/daemon protocol version mismatch (daemon v{daemon}, client v{client}). Update the CLI from MonControl Preferences."
                ),
            )
        }
    }
}
impl fmt::Display for RemoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for RemoteError {}

/// Allow for each packet's acknowledgement and stable read-back plus its planned wait.
/// Queue admission and the first packet's deadline are independent of this budget.
pub fn write_budget(waits: impl Iterator<Item = u64>) -> std::time::Duration {
    use std::time::Duration;
    waits.fold(Duration::from_secs(8), |sum, wait| {
        sum.saturating_add(Duration::from_secs(12)).saturating_add(Duration::from_millis(wait))
    })
}
