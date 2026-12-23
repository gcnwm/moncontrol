//! Versioned NDJSON wire protocol between `moncontrol-daemon` and local clients (`moncontrol-cli`).
//!
//! Safety invariant #7: there is no raw HID byte write request on this interface. All
//! writes are high-level setting or picture-mode plans computed and verified inside the
//! daemon through `moncontrol-protocol`. Manual Panel Protect maintenance is NOT exposed
//! over IPC — it is available only as an in-process worker command for the confirmed app UI.

use moncontrol_hid::{DeviceInfo, HidError, ProbeBatch, ProbeCandidate, ProbeReply};
use moncontrol_protocol::model::{ModelId, MODELS};
use moncontrol_protocol::plan::{Change, Effect, Plan, PlanFingerprint, Refusal, Reviewed};
use moncontrol_protocol::profiles::ModeProfile;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Current local IPC wire protocol version. v7 added the read-only MPG 271QR QD-OLED X50 model key
/// and the `read_only_model` refusal; v8 added the MPG 341CQR QD-OLED X36 model key;
/// v9 added the read-only MAG271KPD7 model key.
/// v10 added the MAG322URD16 model key; v11 added the read-only MEG X model key and its MOBA,
/// ARPG and BRG picture-mode keys. v12 added the read-only MPGOLED322URDY24 model key.
/// v13 added the read-only MAG401QR20 model key. v14 adds the read-only probe requests.
/// v15 added short-command model keys, raw short reply slots and nullable HDR.
/// v16 adds 34 short-command model keys and calibration modes.
/// v17 adds 61 older short-command model keys and the hdr_mode preset.
pub const PROTOCOL_VERSION: u32 = 17;

/// Hard cap on any single NDJSON request or response frame (256 KiB).
pub const MAX_FRAME_BYTES: usize = 256 * 1024;

/// Top-level versioned request envelope sent by IPC clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub protocol_version: u32,
    pub request: Request,
}

/// High-level operations accepted by the daemon over local IPC.
///
/// Intentionally excludes raw HID byte writes and unconfirmed manual maintenance.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    Ping,
    /// Focus the owning app's window. UI-only: never touches HID.
    Activate,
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
        #[serde(default)]
        expected_serial: Option<String>,
        id: String,
        value: i32,
        confirm: bool,
        #[serde(default)]
        reviewed: Option<WireReviewed>,
        apply: bool,
    },
    PlanSwitchMode {
        path: Option<String>,
        #[serde(default)]
        expected_serial: Option<String>,
        #[serde(with = "serde_mode_profile")]
        profile: ModeProfile,
        confirm: bool,
        #[serde(default)]
        reviewed: Option<WireReviewed>,
        apply: bool,
    },
}

/// The plan a client reviewed before confirming: its fingerprint (16 hex digits) and, for
/// in-place applies and switches, the picture mode it was reviewed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireReviewed {
    pub fingerprint: String,
    #[serde(default)]
    pub from_mode: Option<String>,
}

impl From<Reviewed> for WireReviewed {
    fn from(r: Reviewed) -> Self {
        Self { fingerprint: r.fingerprint.to_string(), from_mode: r.from_mode.map(str::to_owned) }
    }
}

impl WireReviewed {
    /// Validate against the known fingerprint format and picture modes.
    pub fn decode(&self) -> Result<Reviewed, String> {
        let fingerprint: PlanFingerprint =
            self.fingerprint.parse().map_err(|e| format!("invalid reviewed fingerprint: {e}"))?;
        let from_mode = match &self.from_mode {
            None => None,
            Some(m) => Some(lookup_mode(m).ok_or_else(|| format!("unknown reviewed picture mode {m:?}"))?),
        };
        Ok(Reviewed { fingerprint, from_mode })
    }
}

/// Successful responses returned by the daemon over local IPC.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Response {
    Pong,
    Activated,
    Devices {
        devices: Vec<DaemonDeviceInfo>,
    },
    DeviceRead {
        read: DaemonDeviceRead,
    },
    Reports {
        model: ModelId,
        values: Vec<u8>,
        status: Vec<u8>,
    },
    ProbeCandidates {
        candidates: Vec<DaemonProbeCandidate>,
    },
    Probed {
        batch: DaemonProbeBatch,
    },
    PlanOutcome {
        outcome: Box<DaemonPlanOutcome>,
    },
}

/// Top-level versioned response envelope sent by the daemon.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ResponseEnvelope {
    Ok {
        protocol_version: u32,
        response: Response,
    },
    Err {
        protocol_version: u32,
        error: DaemonError,
    },
}

/// Serializable monitor descriptor matching [`moncontrol_hid::DeviceInfo`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonDeviceInfo {
    pub path: String,
    pub serial: Option<String>,
    pub product: Option<String>,
    pub model: ModelId,
}

impl From<DeviceInfo> for DaemonDeviceInfo {
    fn from(d: DeviceInfo) -> Self {
        Self {
            path: d.path,
            serial: d.serial,
            product: d.product,
            model: d.model,
        }
    }
}

impl From<&DeviceInfo> for DaemonDeviceInfo {
    fn from(d: &DeviceInfo) -> Self {
        Self {
            path: d.path.clone(),
            serial: d.serial.clone(),
            product: d.product.clone(),
            model: d.model,
        }
    }
}

impl From<DaemonDeviceInfo> for DeviceInfo {
    fn from(d: DaemonDeviceInfo) -> Self {
        Self {
            path: d.path,
            serial: d.serial,
            product: d.product,
            model: d.model,
        }
    }
}

/// Serializable [`moncontrol_hid::ProbeCandidate`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonProbeCandidate {
    pub path: String,
    pub product: Option<String>,
    pub vendor_id: u16,
    pub product_id: u16,
    pub interface: i32,
    pub msi: bool,
}

impl From<ProbeCandidate> for DaemonProbeCandidate {
    fn from(c: ProbeCandidate) -> Self {
        let ProbeCandidate { path, product, vendor_id, product_id, interface, msi } = c;
        Self { path, product, vendor_id, product_id, interface, msi }
    }
}

impl From<DaemonProbeCandidate> for ProbeCandidate {
    fn from(c: DaemonProbeCandidate) -> Self {
        let DaemonProbeCandidate { path, product, vendor_id, product_id, interface, msi } = c;
        Self { path, product, vendor_id, product_id, interface, msi }
    }
}

/// Serializable [`moncontrol_hid::ProbeBatch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonProbeBatch {
    pub model_index: Option<u8>,
    pub uart_version: Option<u8>,
    /// `CommandType` and raw answer, empty when none arrived.
    pub replies: Vec<(u16, Vec<u8>)>,
    pub elapsed_ms: u64,
}

impl From<ProbeBatch> for DaemonProbeBatch {
    fn from(b: ProbeBatch) -> Self {
        Self {
            model_index: b.model_index,
            uart_version: b.uart_version,
            replies: b.replies.into_iter().map(|r| (r.id, r.raw)).collect(),
            elapsed_ms: b.elapsed.as_millis() as u64,
        }
    }
}

impl From<DaemonProbeBatch> for ProbeBatch {
    fn from(b: DaemonProbeBatch) -> Self {
        Self {
            model_index: b.model_index,
            uart_version: b.uart_version,
            replies: b.replies.into_iter().map(|(id, raw)| ProbeReply { id, raw }).collect(),
            elapsed: std::time::Duration::from_millis(b.elapsed_ms),
        }
    }
}

/// Full stable device snapshot returned by `ReadDevice` and post-write events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonDeviceRead {
    pub path: String,
    pub serial: Option<String>,
    pub product: Option<String>,
    pub model: ModelId,
    pub values: Vec<u8>,
    pub status: Vec<u8>,
    pub hdr: Option<bool>,
}

/// Execution result of `PlanSet` or `PlanSwitchMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanExecResult {
    DryRun,
    NoChange,
    Verified,
    Mismatch,
}

/// Outcome of a planned (and optionally applied) write.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonPlanOutcome {
    pub model: ModelId,
    #[serde(with = "serde_plan")]
    pub plan: Plan,
    pub result: PlanExecResult,
    pub read: Option<DaemonDeviceRead>,
    pub mismatched: Vec<usize>,
}

/// Structured error taxonomy returned by the daemon over IPC and in-process handles.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum DaemonError {
    VersionMismatch {
        daemon: u32,
        client: u32,
    },
    NotFound {
        message: String,
    },
    MultipleDevices {
        devices: Vec<DaemonDeviceInfo>,
    },
    Busy {
        message: String,
    },
    Timeout {
        message: String,
    },
    BadResponse {
        message: String,
    },
    Unsupported {
        message: String,
    },
    ModelMismatch {
        message: String,
    },
    Hid {
        message: String,
    },
    Codec {
        message: String,
    },
    #[serde(with = "serde_refusal")]
    Refused(Refusal),
    PostWriteRead {
        model: ModelId,
        #[serde(with = "serde_boxed_plan")]
        plan: Box<Plan>,
        message: String,
    },
    StaleReminder {
        message: String,
    },
    InvalidReply {
        message: String,
    },
    InvalidRequest {
        message: String,
    },
}

impl DaemonError {
    /// Convert a [`HidError`] encountered outside `execute_plan_tx` (where `PostWriteRead` is
    /// handled directly with the active [`Plan`]).
    pub fn from_hid(err: HidError) -> Self {
        let message = err.to_string();
        match err {
            HidError::NotFound => DaemonError::NotFound { message },
            HidError::Busy => DaemonError::Busy { message },
            HidError::Timeout { .. } => DaemonError::Timeout { message },
            HidError::BadResponse { .. } => DaemonError::BadResponse { message },
            HidError::Unsupported => DaemonError::Unsupported { message },
            HidError::ModelMismatch | HidError::UnknownModel { .. } => DaemonError::ModelMismatch { message },
            HidError::InvalidReminderReply(_) => DaemonError::InvalidReply { message },
            HidError::Hid(_) | HidError::PostWriteRead(_) => DaemonError::Hid { message },
        }
    }
}

impl fmt::Display for DaemonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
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

/// Minimal header used to inspect `protocol_version` before decoding version-specific payloads.
#[derive(Debug, Deserialize)]
pub(crate) struct VersionHeader {
    pub protocol_version: u32,
}

fn lookup_setting_id(id: &str, allow_mode: bool) -> Option<&'static str> {
    if allow_mode && id == "mode" {
        return Some("mode");
    }
    MODELS
        .iter()
        .flat_map(|m| m.id.catalog())
        .find(|info| info.id == id)
        .map(|info| info.id)
}

fn lookup_setting_id_for_model(model: ModelId, id: &str, allow_mode: bool) -> Option<&'static str> {
    if allow_mode && id == "mode" {
        return Some("mode");
    }
    model
        .catalog()
        .iter()
        .find(|info| info.id == id)
        .map(|info| info.id)
}

fn lookup_blocked(id: &str, reason: &str) -> Option<(&'static str, &'static str)> {
    MODELS
        .iter()
        .flat_map(|m| m.id.catalog())
        .find(|info| info.id == id && info.notes == reason)
        .map(|info| (info.id, info.notes))
}

fn lookup_protected(offset: usize, name: &str) -> Option<&'static str> {
    MODELS
        .iter()
        .flat_map(|m| m.id.protected_offsets())
        .find(|&&(o, n)| o == offset && n == name)
        .map(|&(_, n)| n)
}

fn lookup_mode(mode: &str) -> Option<&'static str> {
    MODELS
        .iter()
        .flat_map(|m| m.id.picture_modes().iter().copied())
        .find(|&m| m == mode)
}

mod serde_mode_profile {
    use moncontrol_protocol::profiles::ModeProfile;
    use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value;

    pub fn serialize<S: Serializer>(profile: &ModeProfile, s: S) -> Result<S::Ok, S::Error> {
        profile.to_json().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ModeProfile, D::Error> {
        let value = Value::deserialize(d)?;
        ModeProfile::from_json(&value).map_err(de::Error::custom)
    }
}

#[derive(Deserialize)]
struct WireEffect {
    id: String,
    from: i32,
    to: i32,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum WireChange {
    Setting { id: String, from: i32, to: i32 },
    Mode { from: String, to: String },
}

fn decode_change(model: Option<ModelId>, change: WireChange) -> Result<Change, String> {
    match change {
        WireChange::Setting { id, from, to } => {
            let id = match model {
                Some(m) => lookup_setting_id_for_model(m, &id, false),
                None => lookup_setting_id(&id, false),
            }
            .ok_or_else(|| format!("unknown change setting id {id:?}"))?;
            Ok(Change::Setting { id, from, to })
        }
        WireChange::Mode { from, to } => {
            let from = lookup_mode(&from).ok_or_else(|| format!("unknown picture mode {from:?}"))?;
            let to = lookup_mode(&to).ok_or_else(|| format!("unknown picture mode {to:?}"))?;
            Ok(Change::Mode { from, to })
        }
    }
}

#[derive(Deserialize)]
struct WireByteChange {
    offset: usize,
    from: u8,
    to: u8,
}

fn decode_effects(model: Option<ModelId>, effects: Vec<WireEffect>) -> Result<Vec<Effect>, String> {
    effects
        .into_iter()
        .map(|e| {
            let id = match model {
                Some(m) => lookup_setting_id_for_model(m, &e.id, false),
                None => lookup_setting_id(&e.id, false),
            }
            .ok_or_else(|| format!("unknown effect setting id {:?}", e.id))?;
            Ok(Effect {
                id,
                from: e.from,
                to: e.to,
            })
        })
        .collect()
}

mod serde_plan {
    use super::{decode_change, decode_effects, lookup_setting_id_for_model, WireByteChange, WireChange, WireEffect};
    use moncontrol_protocol::model::ModelId;
    use moncontrol_protocol::plan::{ByteChange, Plan};
    use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Deserialize)]
    struct WirePlan {
        model: ModelId,
        id: String,
        value: i32,
        change: WireChange,
        effects: Vec<WireEffect>,
        wire_changes: Vec<WireByteChange>,
    }

    pub fn serialize<S: Serializer>(plan: &Plan, s: S) -> Result<S::Ok, S::Error> {
        // `Plan::serialize` skips `payload` and `expected_values`; raw HID payloads never cross IPC.
        plan.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Plan, D::Error> {
        let wire = WirePlan::deserialize(d)?;
        let id = lookup_setting_id_for_model(wire.model, &wire.id, true)
            .ok_or_else(|| de::Error::custom(format!("unknown plan setting id {:?}", wire.id)))?;
        let effects = decode_effects(Some(wire.model), wire.effects).map_err(de::Error::custom)?;
        let change = decode_change(Some(wire.model), wire.change).map_err(de::Error::custom)?;
        let wire_changes = wire
            .wire_changes
            .into_iter()
            .map(|c| ByteChange {
                offset: c.offset,
                from: c.from,
                to: c.to,
            })
            .collect();
        Ok(Plan {
            model: wire.model,
            id,
            value: wire.value,
            change,
            payload: Vec::new(),
            expected_values: Vec::new(),
            verify_mirrored: Vec::new(),
            effects,
            wire_changes,
        })
    }
}

mod serde_boxed_plan {
    use super::serde_plan;
    use moncontrol_protocol::plan::Plan;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(plan: &Plan, s: S) -> Result<S::Ok, S::Error> {
        serde_plan::serialize(plan, s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Box<Plan>, D::Error> {
        serde_plan::deserialize(d).map(Box::new)
    }
}

mod serde_refusal {
    use super::{
        decode_change, decode_effects, lookup_blocked, lookup_mode, lookup_protected, lookup_setting_id,
        WireChange, WireEffect,
    };
    use moncontrol_protocol::model::ModelId;
    use moncontrol_protocol::plan::{PlanFingerprint, Refusal};
    use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Deserialize)]
    #[serde(tag = "code", rename_all = "snake_case")]
    enum WireRefusal {
        UnknownSetting { id: String },
        Blocked { id: String, reason: String },
        OutOfDomain { id: String, value: i32 },
        NotAvailable { id: String },
        HdrUnknown,
        NotAvailableInHdr { id: String },
        ModeNotAvailableInHdr { mode: String },
        NeedsConfirmation {
            id: String,
            effects: Vec<WireEffect>,
            #[serde(default)]
            change: Option<WireChange>,
            #[serde(default)]
            from_mode: Option<String>,
            #[serde(default)]
            fingerprint: Option<String>,
        },
        PlanChanged { id: String, effects: Vec<WireEffect>, change: WireChange, from_mode: String, fingerprint: String },
        StartingModeUnknown,
        UnreviewedConfirm,
        ModeChanged { expected: String, found: Option<String> },
        ProtectedFieldTouched { offset: usize, name: String },
        PreliminaryWriteRequired,
        Codec { message: String },
        ModeUnavailable { mode: String },
        WrongModel { expected: ModelId, got: ModelId },
        ReadOnlyModel { model: ModelId },
    }

    pub fn serialize<S: Serializer>(refusal: &Refusal, s: S) -> Result<S::Ok, S::Error> {
        refusal.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Refusal, D::Error> {
        match WireRefusal::deserialize(d)? {
            WireRefusal::UnknownSetting { id } => Ok(Refusal::UnknownSetting { id }),
            WireRefusal::Blocked { id, reason } => {
                let (id, reason) = lookup_blocked(&id, &reason).ok_or_else(|| {
                    de::Error::custom(format!("unknown blocked setting {id:?}"))
                })?;
                Ok(Refusal::Blocked { id, reason })
            }
            WireRefusal::OutOfDomain { id, value } => {
                let id = lookup_setting_id(&id, false).ok_or_else(|| {
                    de::Error::custom(format!("unknown out_of_domain setting {id:?}"))
                })?;
                Ok(Refusal::OutOfDomain { id, value })
            }
            WireRefusal::NotAvailable { id } => {
                let id = lookup_setting_id(&id, false).ok_or_else(|| {
                    de::Error::custom(format!("unknown not_available setting {id:?}"))
                })?;
                Ok(Refusal::NotAvailable { id })
            }
            WireRefusal::HdrUnknown => Ok(Refusal::HdrUnknown),
            WireRefusal::NotAvailableInHdr { id } => {
                let id = lookup_setting_id(&id, false).ok_or_else(|| {
                    de::Error::custom(format!("unknown not_available_in_hdr setting {id:?}"))
                })?;
                Ok(Refusal::NotAvailableInHdr { id })
            }
            WireRefusal::ModeNotAvailableInHdr { mode } => {
                let mode = lookup_mode(&mode)
                    .ok_or_else(|| de::Error::custom(format!("unknown picture mode {mode:?}")))?;
                Ok(Refusal::ModeNotAvailableInHdr { mode })
            }
            WireRefusal::NeedsConfirmation { id, effects, change, from_mode, fingerprint } => {
                let id = lookup_setting_id(&id, true).ok_or_else(|| {
                    de::Error::custom(format!("unknown needs_confirmation setting {id:?}"))
                })?;
                let effects = decode_effects(None, effects).map_err(de::Error::custom)?;
                let fingerprint = fingerprint
                    .map(|f| f.parse::<PlanFingerprint>().map_err(de::Error::custom))
                    .transpose()?;
                let change = change.map(|c| decode_change(None, c).map_err(de::Error::custom)).transpose()?;
                let from_mode = from_mode
                    .map(|m| lookup_mode(&m).ok_or_else(|| de::Error::custom(format!("unknown picture mode {m:?}"))))
                    .transpose()?;
                Ok(Refusal::NeedsConfirmation { id, effects, change, from_mode, fingerprint })
            }
            WireRefusal::StartingModeUnknown => Ok(Refusal::StartingModeUnknown),
            WireRefusal::UnreviewedConfirm => Ok(Refusal::UnreviewedConfirm),
            WireRefusal::PlanChanged { id, effects, change, from_mode, fingerprint } => {
                let id = lookup_setting_id(&id, true).ok_or_else(|| {
                    de::Error::custom(format!("unknown plan_changed setting {id:?}"))
                })?;
                let effects = decode_effects(None, effects).map_err(de::Error::custom)?;
                let fingerprint = fingerprint.parse::<PlanFingerprint>().map_err(de::Error::custom)?;
                let change = decode_change(None, change).map_err(de::Error::custom)?;
                let from_mode = lookup_mode(&from_mode)
                    .ok_or_else(|| de::Error::custom(format!("unknown picture mode {from_mode:?}")))?;
                Ok(Refusal::PlanChanged { id, effects, change, from_mode, fingerprint })
            }
            WireRefusal::ModeChanged { expected, found } => {
                let expected = lookup_mode(&expected)
                    .ok_or_else(|| de::Error::custom(format!("unknown picture mode {expected:?}")))?;
                let found = found
                    .map(|m| {
                        lookup_mode(&m).ok_or_else(|| de::Error::custom(format!("unknown picture mode {m:?}")))
                    })
                    .transpose()?;
                Ok(Refusal::ModeChanged { expected, found })
            }
            WireRefusal::ProtectedFieldTouched { offset, name } => {
                let name = lookup_protected(offset, &name).ok_or_else(|| {
                    de::Error::custom(format!(
                        "unknown protected field {name:?} at offset {offset}"
                    ))
                })?;
                Ok(Refusal::ProtectedFieldTouched { offset, name })
            }
            WireRefusal::PreliminaryWriteRequired => Ok(Refusal::PreliminaryWriteRequired),
            WireRefusal::Codec { message } => Ok(Refusal::Codec { message }),
            WireRefusal::ModeUnavailable { mode } => {
                let mode = lookup_mode(&mode)
                    .ok_or_else(|| de::Error::custom(format!("unknown picture mode {mode:?}")))?;
                Ok(Refusal::ModeUnavailable { mode })
            }
            WireRefusal::WrongModel { expected, got } => Ok(Refusal::WrongModel { expected, got }),
            WireRefusal::ReadOnlyModel { model } => Ok(Refusal::ReadOnlyModel { model }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use moncontrol_protocol::catalog::Risk;
    use moncontrol_protocol::plan::ByteChange;

    #[test]
    fn wire_roundtrip_activate_request_and_response() {
        let request = RequestEnvelope {
            protocol_version: PROTOCOL_VERSION,
            request: Request::Activate,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.contains("\"op\":\"activate\""));
        let decoded: RequestEnvelope = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.protocol_version, 17);
        assert!(matches!(decoded.request, Request::Activate));

        let response = ResponseEnvelope::Ok {
            protocol_version: PROTOCOL_VERSION,
            response: Response::Activated,
        };
        let json = serde_json::to_string(&response).unwrap();
        assert!(json.contains("\"op\":\"activated\""));
        assert!(matches!(
            serde_json::from_str::<ResponseEnvelope>(&json).unwrap(),
            ResponseEnvelope::Ok { protocol_version: PROTOCOL_VERSION, response: Response::Activated }
        ));
    }

    #[test]
    fn wire_rejects_panel_protect_manual_and_defaults_expected_serial() {
        let manual = r#"{"protocol_version":2,"request":{"op":"panel_protect_manual","path":null}}"#;
        assert!(serde_json::from_str::<RequestEnvelope>(manual).is_err());

        let legacy_set = r#"{"protocol_version":1,"request":{"op":"plan_set","path":null,"id":"brightness","value":69,"confirm":false,"apply":false}}"#;
        let parsed: RequestEnvelope = serde_json::from_str(legacy_set).expect("legacy PlanSet");
        match parsed.request {
            Request::PlanSet {
                expected_serial, ..
            } => assert_eq!(expected_serial, None),
            other => panic!("unexpected request: {other:?}"),
        }
    }

    #[test]
    fn wire_reviewed_roundtrips_and_defaults_to_none() {
        let legacy = r#"{"protocol_version":2,"request":{"op":"plan_set","path":null,"id":"mprt","value":1,"confirm":true,"apply":true}}"#;
        match serde_json::from_str::<RequestEnvelope>(legacy).unwrap().request {
            Request::PlanSet { reviewed, confirm, .. } => assert!(confirm && reviewed.is_none()),
            other => panic!("unexpected request: {other:?}"),
        }
        let mode = ModelId::Mpg322urQdOledX24.picture_modes()[0];
        let reviewed = Reviewed { fingerprint: PlanFingerprint(0xab), from_mode: Some(mode) };
        let req = Request::PlanSet {
            path: None,
            expected_serial: None,
            id: "mprt".into(),
            value: 1,
            confirm: true,
            reviewed: Some(reviewed.into()),
            apply: true,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("\"fingerprint\":\"00000000000000ab\""), "{json}");
        match serde_json::from_str::<Request>(&json).unwrap() {
            Request::PlanSet { reviewed: Some(w), .. } => assert_eq!(w.decode(), Ok(reviewed)),
            other => panic!("unexpected request: {other:?}"),
        }
        let bad = WireReviewed { fingerprint: "xyz".into(), from_mode: None };
        assert!(bad.decode().is_err());
        let bad = WireReviewed { fingerprint: "00000000000000ab".into(), from_mode: Some("nope".into()) };
        assert!(bad.decode().is_err());
        let canonical = WireReviewed { fingerprint: "00000000000000ab".into(), from_mode: Some("srgb".into()) };
        assert_eq!(canonical.decode().unwrap().from_mode, Some("srgb"));
        for key in ["hdr", "sRGB"] {
            let legacy = WireReviewed { fingerprint: "00000000000000ab".into(), from_mode: Some(key.into()) };
            assert!(legacy.decode().is_err(), "IPC requires canonical keys; aliases resolve before IPC");
        }
    }

    #[test]
    fn wire_roundtrip_all_refusal_variants() {
        let model = ModelId::Mpg322urQdOledX24;
        let blocked = model
            .catalog()
            .iter()
            .find(|s| s.risk == Risk::Blocked)
            .expect("at least one blocked setting");
        let (prot_off, prot_name) = model.protected_offsets()[0];
        let mode_key = model.picture_modes()[0];

        let refusals = vec![
            Refusal::UnknownSetting { id: "nope".into() },
            Refusal::Blocked {
                id: "adaptive_dim",
                reason: model.catalog().iter().find(|s| s.id == "adaptive_dim").unwrap().notes,
            },
            Refusal::NeedsConfirmation {
                id: "ai_brightness",
                effects: vec![Effect { id: "adaptive_dim", from: 1, to: 0 }],
                change: Some(Change::Setting { id: "ai_brightness", from: 0, to: 1 }),
                from_mode: Some("user"),
                fingerprint: Some(PlanFingerprint(0xab)),
            },
            Refusal::ProtectedFieldTouched { offset: 93, name: "pip_source" },
            Refusal::Blocked {
                id: blocked.id,
                reason: blocked.notes,
            },
            Refusal::OutOfDomain {
                id: "brightness",
                value: 999,
            },
            Refusal::NotAvailable {
                id: "hdr_brightness",
            },
            Refusal::HdrUnknown,
            Refusal::NotAvailableInHdr { id: "ai_vision" },
            Refusal::ModeNotAvailableInHdr { mode: mode_key },
            Refusal::NeedsConfirmation {
                id: "mprt",
                effects: vec![Effect {
                    id: "adaptive_sync",
                    from: 1,
                    to: 0,
                }],
                change: Some(Change::Setting { id: "mprt", from: 0, to: 1 }),
                from_mode: Some(mode_key),
                fingerprint: Some(PlanFingerprint(0x00ab_cdef_0123_4567)),
            },
            Refusal::NeedsConfirmation {
                id: "mode",
                effects: vec![Effect {
                    id: "brightness",
                    from: 70,
                    to: 50,
                }],
                change: Some(Change::Mode { from: mode_key, to: model.picture_modes()[1] }),
                from_mode: Some(mode_key),
                fingerprint: None,
            },
            Refusal::NeedsConfirmation {
                id: "mprt",
                effects: vec![],
                change: None,
                from_mode: None,
                fingerprint: None,
            },
            Refusal::PlanChanged {
                id: "mprt",
                effects: vec![Effect {
                    id: "adaptive_sync",
                    from: 0,
                    to: 1,
                }],
                change: Change::Setting { id: "brightness", from: 20, to: 69 },
                from_mode: mode_key,
                fingerprint: PlanFingerprint(7),
            },
            Refusal::StartingModeUnknown,
            Refusal::UnreviewedConfirm,
            Refusal::ModeChanged { expected: mode_key, found: Some(model.picture_modes()[1]) },
            Refusal::ModeChanged { expected: mode_key, found: None },
            Refusal::ProtectedFieldTouched {
                offset: prot_off,
                name: prot_name,
            },
            Refusal::PreliminaryWriteRequired,
            Refusal::Codec {
                message: "bad length".into(),
            },
            Refusal::ModeUnavailable { mode: mode_key },
            Refusal::WrongModel {
                expected: model,
                got: model,
            },
            Refusal::ReadOnlyModel {
                model: ModelId::Mpg271qrQdOledX50,
            },
            Refusal::ReadOnlyModel {
                model: ModelId::Mpg341cqrQdOledX36,
            },
            Refusal::ReadOnlyModel {
                model: ModelId::Mag401qr20,
            },
            Refusal::ReadOnlyModel {
                model: ModelId::Mag271kpd7,
            },
            Refusal::ReadOnlyModel {
                model: ModelId::Mag322urd16,
            },
            Refusal::ReadOnlyModel {
                model: ModelId::Short(moncontrol_protocol::short_models::ShortModel::Mpg321urQd),
            },
            Refusal::ReadOnlyModel {
                model: ModelId::MegX,
            },
        ];

        for refusal in refusals {
            let env = ResponseEnvelope::Err {
                protocol_version: PROTOCOL_VERSION,
                error: DaemonError::Refused(refusal.clone()),
            };
            let json = serde_json::to_string(&env).expect("serialize refusal");
            let back: ResponseEnvelope = serde_json::from_str(&json).expect("deserialize refusal");
            match back {
                ResponseEnvelope::Err {
                    error: DaemonError::Refused(got),
                    ..
                } => {
                    assert_eq!(got, refusal);
                }
                other => panic!("unexpected envelope: {other:?}"),
            }
        }
    }

    #[test]
    fn wire_roundtrip_plan_and_post_write_read() {
        let plan = Plan {
            model: ModelId::Mpg322urQdOledX24,
            id: "brightness",
            value: 69,
            change: Change::Setting { id: "brightness", from: 70, to: 69 },
            payload: vec![0xAA; 256],
            expected_values: vec![0xBB; 256],
            verify_mirrored: Vec::new(),
            effects: vec![Effect {
                id: "contrast",
                from: 70,
                to: 65,
            }],
            wire_changes: vec![ByteChange {
                offset: 72,
                from: 0x76,
                to: 0x75,
            }],
        };
        let env = ResponseEnvelope::Err {
            protocol_version: PROTOCOL_VERSION,
            error: DaemonError::PostWriteRead {
                model: ModelId::Mpg322urQdOledX24,
                plan: Box::new(plan),
                message: "write was sent, but post-write read-back failed: timeout".into(),
            },
        };
        let json = serde_json::to_string(&env).expect("serialize");
        assert!(!json.contains("payload"));
        let back: ResponseEnvelope = serde_json::from_str(&json).expect("deserialize");
        match back {
            ResponseEnvelope::Err {
                error:
                    DaemonError::PostWriteRead {
                        model,
                        plan,
                        message,
                    },
                ..
            } => {
                assert_eq!(model, ModelId::Mpg322urQdOledX24);
                assert_eq!(plan.id, "brightness");
                assert_eq!(plan.value, 69);
                assert!(plan.payload.is_empty());
                assert!(plan.expected_values.is_empty());
                assert_eq!(plan.effects.len(), 1);
                assert_eq!(plan.wire_changes.len(), 1);
                assert!(message.contains("post-write read-back failed"));
            }
            other => panic!("unexpected envelope: {other:?}"),
        }
    }
}
