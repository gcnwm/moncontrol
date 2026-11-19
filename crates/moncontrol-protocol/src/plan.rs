//! Model-independent write-planning types.
//!
//! A [`Plan`] is computed purely from a fresh device snapshot plus the requested change by
//! the model's planner (see [`crate::model::ModelId::plan_set`]). Nothing is sent here.

use crate::error::CodecError;
use crate::model::ModelId;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Refusal {
    UnknownSetting { id: String },
    Blocked { id: &'static str, reason: &'static str },
    OutOfDomain { id: &'static str, value: i32 },
    /// The app itself would not write this field now (status report marks it disabled,
    /// or another setting overrides it). Writing it would be silently ignored as 0xFF.
    NotAvailable { id: &'static str },
    HdrActive,
    NeedsConfirmation { id: &'static str, effects: Vec<Effect> },
    ProtectedFieldTouched { offset: usize, name: &'static str },
    PreliminaryWriteRequired,
    Codec { message: String },
    /// The picture mode is disabled in the status report or may not be applied now.
    ModeUnavailable { mode: &'static str },
    /// A stored profile belongs to a different model than the connected device.
    WrongModel { expected: ModelId, got: ModelId },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::UnknownSetting { id } => write!(f, "unknown setting {id:?}"),
            Refusal::Blocked { id, reason } => write!(f, "{id} is blocked: {reason}"),
            Refusal::OutOfDomain { id, value } => write!(f, "{value} is outside the allowed values of {id}"),
            Refusal::NotAvailable { id } => write!(f, "{id} is currently unavailable on the monitor"),
            Refusal::HdrActive => write!(f, "writes are disabled while HDR is active"),
            Refusal::NeedsConfirmation { id, .. } => write!(f, "{id} changes other settings; confirmation required"),
            Refusal::ProtectedFieldTouched { offset, name } => write!(f, "change would alter protected field {name} (offset {offset})"),
            Refusal::PreliminaryWriteRequired => write!(f, "change needs a two-step write; not supported"),
            Refusal::Codec { message } => write!(f, "encoding error: {message}"),
            Refusal::ModeUnavailable { mode } => write!(f, "picture mode {mode} is not available now"),
            Refusal::WrongModel { expected, got } => write!(f, "profile is for {got:?}, device is {expected:?}"),
        }
    }
}
impl std::error::Error for Refusal {}

impl From<CodecError> for Refusal {
    fn from(e: CodecError) -> Self {
        Refusal::Codec { message: e.to_string() }
    }
}

/// A setting that changes as a consequence of the request (interlock rules).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Effect {
    pub id: &'static str,
    pub from: i32,
    pub to: i32,
}

#[derive(Debug, Clone, Serialize)]
pub struct ByteChange {
    pub offset: usize,
    pub from: u8,
    pub to: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    /// Model the plan was computed for; transports refuse plans for other models.
    pub model: ModelId,
    pub id: &'static str,
    pub value: i32,
    /// Exact payload to send (the report ID is added by the transport).
    #[serde(skip)]
    pub payload: Vec<u8>,
    /// Payload the device is expected to report after the write, for verification:
    /// the current values report with every non-0xFF byte of `payload` applied.
    #[serde(skip)]
    pub expected_values: Vec<u8>,
    pub effects: Vec<Effect>,
    /// Bytes that differ between the current values report and what is written
    /// (ignoring bytes written as 0xFF = "not applied").
    pub wire_changes: Vec<ByteChange>,
}

/// Device state the planner needs besides the two reports.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    /// Result of the standard HDR status read (CommandType 83); `None` if unknown.
    pub hdr_active: Option<bool>,
}
