//! Model-independent write-planning types.
//!
//! An [`ExecutablePlan`] is computed purely from a fresh device snapshot plus the requested change by
//! the model's planner (see [`crate::model::ModelId::plan_set_with`]). Nothing is sent here.

use crate::error::CodecError;
use crate::model::ModelId;
use serde::{Serialize, Serializer};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum Refusal {
    UnknownSetting {
        id: String,
    },
    Blocked {
        id: &'static str,
        reason: &'static str,
    },
    OutOfDomain {
        id: &'static str,
        value: i32,
    },
    /// The app itself would not write this field now (status report marks it disabled,
    /// or another setting overrides it). Writing it would be silently ignored as 0xFF.
    NotAvailable {
        id: &'static str,
    },
    /// HDR is unknown, or the monitor's two HDR reports disagree.
    HdrUnknown,
    /// The setting is not writable while HDR is on.
    NotAvailableInHdr {
        id: &'static str,
    },
    /// The picture mode may not be applied while HDR is on.
    ModeNotAvailableInHdr {
        mode: &'static str,
    },
    NeedsConfirmation {
        id: &'static str,
        effects: Vec<Effect>,
        change: Option<Change>,
        from_mode: Option<&'static str>,
        fingerprint: Option<PlanFingerprint>,
    },
    /// The monitor changed after the plan was reviewed; nothing was sent. Carries the new plan.
    PlanChanged {
        id: &'static str,
        effects: Vec<Effect>,
        change: Change,
        from_mode: &'static str,
        fingerprint: PlanFingerprint,
    },
    /// The monitor's picture mode is not recognized (or the review did not name the mode it
    /// started from), so no plan can be confirmed or sent.
    StartingModeUnknown,
    /// A bare confirmation on an apply: only a reviewed fingerprint confirms a send.
    UnreviewedConfirm,
    /// The picture mode differs from the one the plan was reviewed in; nothing was sent.
    ModeChanged {
        expected: &'static str,
        found: Option<&'static str>,
    },
    ProtectedFieldTouched {
        offset: usize,
        name: &'static str,
    },
    PreliminaryWriteRequired,
    Codec {
        message: String,
    },
    /// The picture mode is disabled in the status report or may not be applied now.
    ModeUnavailable {
        mode: &'static str,
    },
    /// The opened model has no saved copy for the requested key.
    NoSavedProfile {
        model: ModelId,
        mode: String,
        saved_modes: Vec<&'static str>,
    },
    /// A stored profile belongs to a different model than the connected device.
    WrongModel {
        expected: ModelId,
        got: ModelId,
    },
    /// The connected model is supported read-only: nothing is planned or sent to it.
    ReadOnlyModel {
        model: ModelId,
    },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::UnknownSetting { id } => write!(f, "unknown setting {id:?}"),
            Refusal::Blocked { id, reason } => write!(f, "{id} is blocked: {reason}"),
            Refusal::OutOfDomain { id, value } => write!(f, "{value} is outside the allowed values of {id}"),
            Refusal::NotAvailable { id } => write!(f, "{id} is currently unavailable on the monitor"),
            Refusal::HdrUnknown => {
                write!(f, "the HDR state is unknown or the monitor's HDR reports disagree; nothing was planned")
            }
            Refusal::NotAvailableInHdr { id } => write!(f, "{id} is not available while HDR is on"),
            Refusal::ModeNotAvailableInHdr { mode } => {
                write!(f, "picture mode {mode} is not available while HDR is on")
            }
            Refusal::NeedsConfirmation { id, .. } => write!(f, "{id} changes other settings; confirmation required"),
            Refusal::PlanChanged { id, .. } => write!(
                f,
                "the monitor changed since {id} was reviewed; nothing was sent — review the new effects and confirm again"
            ),
            Refusal::StartingModeUnknown => write!(
                f,
                "the monitor's picture mode is not recognized (or the review did not name the mode it started from); nothing can be confirmed or sent"
            ),
            Refusal::UnreviewedConfirm => write!(
                f,
                "--confirm only previews; to send, confirm the reviewed plan with its fingerprint (--confirm-plan <fp>); nothing was sent"
            ),
            Refusal::ModeChanged { expected, found } => write!(
                f,
                "the picture mode changed since it was reviewed (expected {expected}, monitor shows {}); nothing was sent",
                found.unwrap_or("an unknown mode")
            ),
            Refusal::ProtectedFieldTouched { offset, name } => {
                write!(f, "change would alter protected field {name} (offset {offset})")
            }
            Refusal::PreliminaryWriteRequired => write!(f, "change needs a two-step write; not supported"),
            Refusal::Codec { message } => write!(f, "encoding error: {message}"),
            Refusal::ModeUnavailable { mode } => write!(f, "picture mode {mode} is not available now"),
            Refusal::NoSavedProfile { model, mode, saved_modes } => {
                let saved = if saved_modes.is_empty() { "none".to_owned() } else { saved_modes.join(", ") };
                write!(f, "no saved profile for {mode:?} on {}. Saved modes: {saved}", model.info().name)
            }
            Refusal::WrongModel { expected, got } => write!(f, "profile is for {got:?}, device is {expected:?}"),
            Refusal::ReadOnlyModel { model } => {
                write!(f, "the {} is supported read-only; nothing was planned or sent", model.info().name)
            }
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

/// The change the user asked for, as reviewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    Setting { id: &'static str, from: i32, to: i32 },
    Mode { from: &'static str, to: &'static str },
}

#[derive(Debug, Clone, Serialize)]
pub struct ByteChange {
    pub offset: usize,
    pub from: u8,
    pub to: u8,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlanPreview {
    pub model: ModelId,
    pub id: &'static str,
    pub value: i32,
    pub change: Change,
    pub effects: Vec<Effect>,
    pub wire_changes: Vec<ByteChange>,
    #[serde(skip)]
    pub from_mode: Option<&'static str>,
    #[serde(skip)]
    pub fingerprint: Option<PlanFingerprint>,
    #[serde(skip)]
    pub steps: Vec<PlanStep>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct PlanStep {
    pub wait_ms: u64,
    pub verify: bool,
}

#[derive(Debug, Clone)]
struct Packet {
    step: PlanStep,
    payload: Vec<u8>,
    expected_values: Vec<u8>,
    verify_mirrored: Vec<usize>,
}

/// Only the planner can build a sendable packet. The public preview has no conversion back.
///
/// ```compile_fail
/// use moncontrol_protocol::{ExecutablePlan,PlanPreview};
/// fn forge(preview:PlanPreview)->ExecutablePlan { ExecutablePlan { preview, packets: vec![], authorized:true } }
/// ```
/// ```
/// use moncontrol_protocol::{ExecutablePlan,PlanPreview};
/// fn inspect(plan:ExecutablePlan)->PlanPreview { plan.into_preview() }
/// ```
/// ```compile_fail
/// fn decode<T:serde::de::DeserializeOwned>() {}
/// decode::<moncontrol_protocol::ExecutablePlan>();
/// ```
/// ```
/// fn decode<T:serde::de::DeserializeOwned>() {}
/// decode::<moncontrol_protocol::ModelId>();
/// ```
#[derive(Debug, Clone)]
pub struct ExecutablePlan {
    preview: PlanPreview,
    packets: Vec<Packet>,
    authorized: bool,
}

impl std::ops::Deref for ExecutablePlan {
    type Target = PlanPreview;
    fn deref(&self) -> &PlanPreview {
        &self.preview
    }
}

impl ExecutablePlan {
    pub(crate) fn combined(
        mut preview: PlanPreview,
        values: &[u8],
        payload: Vec<u8>,
        expected_values: Vec<u8>,
        verify_mirrored: Vec<usize>,
    ) -> Self {
        let model = preview.model;
        preview.from_mode = model.recognized_mode(values);
        preview.fingerprint = preview.from_mode.map(|_| model.plan_fingerprint(values, &preview));
        let packets =
            vec![Packet { step: PlanStep { wait_ms: 500, verify: true }, payload, expected_values, verify_mirrored }];
        preview.steps = packets.iter().map(|packet| packet.step).collect();
        Self { preview, packets, authorized: false }
    }
    pub(crate) fn authorize(mut self) -> Self {
        self.authorized = true;
        self
    }
    pub fn authorized(&self) -> bool {
        self.authorized
    }
    pub fn into_preview(self) -> PlanPreview {
        self.preview
    }
    pub fn preview(&self) -> &PlanPreview {
        &self.preview
    }
    pub fn payload(&self) -> &[u8] {
        &self.packets[0].payload
    }
    pub fn expected_values(&self) -> &[u8] {
        &self.packets[0].expected_values
    }
    pub fn verify_mirrored(&self) -> &[usize] {
        &self.packets[0].verify_mirrored
    }
}

/// Device state the planner needs besides the two reports.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    /// Result of the standard HDR status read (CommandType 83); `None` if unknown.
    pub hdr_active: Option<bool>,
}

/// Stable 64-bit digest of what a confirmed write would change (see
/// [`crate::model::ModelId::plan_fingerprint`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PlanFingerprint(pub u64);

impl fmt::Display for PlanFingerprint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseFingerprintError;

impl fmt::Display for ParseFingerprintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a plan fingerprint is exactly 16 hex digits")
    }
}
impl std::error::Error for ParseFingerprintError {}

impl FromStr for PlanFingerprint {
    type Err = ParseFingerprintError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() != 16 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ParseFingerprintError);
        }
        u64::from_str_radix(s, 16).map(PlanFingerprint).map_err(|_| ParseFingerprintError)
    }
}

impl Serialize for PlanFingerprint {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// The plan a user reviewed: its fingerprint and, when the write must apply in place or switch
/// from a known mode, the picture mode it was reviewed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reviewed {
    pub fingerprint: PlanFingerprint,
    pub from_mode: Option<&'static str>,
}

/// How a write request treats side effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmation {
    /// Side effects are refused with [`Refusal::NeedsConfirmation`].
    None,
    /// Dry runs only: plan as confirmed so the confirmed plan and its fingerprint can be
    /// shown. Must never be sent.
    Preview,
    /// Exactly the reviewed plan, or nothing.
    Reviewed(Reviewed),
}

impl Confirmation {
    /// A bare `confirm` on an apply is refused: only a reviewed fingerprint confirms a send.
    pub fn for_request(confirm: bool, reviewed: Option<Reviewed>, apply: bool) -> Result<Self, Refusal> {
        match reviewed {
            Some(r) => Ok(Confirmation::Reviewed(r)),
            None if confirm && apply => Err(Refusal::UnreviewedConfirm),
            None if confirm => Ok(Confirmation::Preview),
            None => Ok(Confirmation::None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_explicit_ai_level_change_still_verifies_on_the_disabled_path() {
        let model = ModelId::Mpg322urQdOledX24;
        let mut payload = vec![0xff; 256];
        payload[30] = b'0';
        let plan = ExecutablePlan::combined(
            PlanPreview {
                model,
                id: "mode",
                value: 8,
                change: Change::Mode { from: "user", to: "srgb" },
                effects: vec![],
                wire_changes: vec![ByteChange { offset: 30, from: b'1', to: b'0' }],
                from_mode: None,
                fingerprint: None,
                steps: vec![],
            },
            &payload,
            payload.clone(),
            payload.clone(),
            vec![],
        );
        payload[30] = b'1';
        assert_eq!(model.verify(&plan, &payload), vec![30]);
    }
}
