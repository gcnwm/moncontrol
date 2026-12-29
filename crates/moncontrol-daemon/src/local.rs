//! Typed requests and results local to the app and its worker. No IPC decoding here.
use moncontrol_ipc::PlanExecResult;
use moncontrol_protocol::{ModelId, PlanPreview, Refusal, plan::Reviewed, profiles::ModeProfile};
use std::fmt;
#[derive(Debug, Clone)]
pub enum ModeSource {
    Provided(ModeProfile),
    Saved(String),
}

#[derive(Debug, Clone)]
pub enum Request {
    ListDevices,
    ReadDevice {
        path: Option<String>,
    },
    /// Read stable values + status reports only (no HDR query), matching direct `moncontrol dump`.
    ReadReports {
        path: Option<String>,
    },
    /// List the devices `Probe` accepts, including monitors no model supports.
    ProbeCandidates,
    /// Read up to `PROBE_BATCH` settings by `CommandType` from the fixed read list.
    Probe {
        path: String,
        ids: Vec<u16>,
        /// Wait 100 ms before each read, as GI does.
        pause: bool,
    },
    PlanSet {
        path: Option<String>,
        expected_serial: Option<String>,
        id: String,
        value: i32,
        confirm: bool,
        reviewed: Option<Reviewed>,
        apply: bool,
    },
    PlanSwitchMode {
        path: Option<String>,
        expected_serial: Option<String>,
        profile: ModeSource,
        confirm: bool,
        reviewed: Option<Reviewed>,
        apply: bool,
    },
}

/// Successful responses returned by the daemon over local IPC.
#[derive(Debug, Clone)]
pub enum Response {
    Devices { devices: Vec<DaemonDeviceInfo> },
    DeviceRead { read: DaemonDeviceRead },
    Reports { model: ModelId, values: Vec<u8>, status: Vec<u8> },
    ProbeCandidates { candidates: Vec<DaemonProbeCandidate> },
    Probed { batch: DaemonProbeBatch },
    PlanOutcome { outcome: Box<DaemonPlanOutcome> },
}

/// Serializable monitor descriptor matching `DeviceInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonDeviceInfo {
    pub identified: bool,
    pub path: String,
    pub serial: Option<String>,
    pub product: Option<String>,
    pub model: ModelId,
}

/// Serializable `ProbeCandidate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonProbeCandidate {
    pub path: String,
    pub product: Option<String>,
    pub vendor_id: u16,
    pub product_id: u16,
    pub interface: i32,
    pub msi: bool,
}

/// Serializable `ProbeBatch`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonProbeBatch {
    pub model_index: Option<u8>,
    pub uart_version: Option<u8>,
    /// `CommandType` and raw answer, empty when none arrived.
    pub replies: Vec<(u16, Vec<u8>)>,
    pub elapsed_ms: u64,
}

/// Full stable device snapshot returned by `ReadDevice` and post-write events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonDeviceRead {
    pub path: String,
    pub serial: Option<String>,
    pub product: Option<String>,
    pub model: ModelId,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub hdr: Option<bool>,
}

/// Outcome of a planned (and optionally applied) write.
#[derive(Debug, Clone)]
pub struct DaemonPlanOutcome {
    pub model: ModelId,
    pub plan: PlanPreview,
    pub result: PlanExecResult,
    pub read: Option<DaemonDeviceRead>,
    pub mismatched: Vec<usize>,
}

/// Structured error taxonomy returned by the daemon over IPC and in-process handles.
#[derive(Debug, Clone)]
pub enum DaemonError {
    UnknownSetting { model: ModelId, id: String },
    VersionMismatch { daemon: u32, client: u32 },
    NotFound { message: String },
    MultipleDevices { devices: Vec<DaemonDeviceInfo> },
    Busy { message: String },
    Timeout { message: String },
    BadResponse { message: String },
    Unsupported { message: String },
    ModelMismatch { message: String },
    Hid { message: String },
    Codec { message: String },
    Refused(Refusal),
    PostWriteRead { model: ModelId, plan: Box<PlanPreview>, message: String },
    StaleReminder { message: String },
    InvalidReply { message: String },
    InvalidRequest { message: String },
}

impl fmt::Display for DaemonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DaemonError::UnknownSetting { model, id } => {
                write!(f, "unknown setting {id:?} for model {}", model.info().key)
            }
            DaemonError::VersionMismatch { daemon, client } => write!(
                f,
                "CLI/daemon protocol version mismatch (daemon v{daemon}, client v{client}); reinstall or update the CLI from MonControl Preferences"
            ),
            DaemonError::NotFound { message }
            | DaemonError::Busy { message }
            | DaemonError::Timeout { message }
            | DaemonError::BadResponse { message }
            | DaemonError::Unsupported { message }
            | DaemonError::ModelMismatch { message }
            | DaemonError::Hid { message }
            | DaemonError::Codec { message }
            | DaemonError::PostWriteRead { message, .. }
            | DaemonError::StaleReminder { message }
            | DaemonError::InvalidReply { message }
            | DaemonError::InvalidRequest { message } => f.write_str(message),
            DaemonError::MultipleDevices { devices } => write!(
                f,
                "multiple supported MSI monitors connected ({}); select a specific device path",
                devices.len()
            ),
            DaemonError::Refused(refusal) => write!(f, "{refusal}"),
        }
    }
}

impl std::error::Error for DaemonError {}

impl From<Refusal> for DaemonError {
    fn from(r: Refusal) -> Self {
        DaemonError::Refused(r)
    }
}
