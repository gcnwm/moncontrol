//! Safe write planning.
//!
//! A [`Plan`] is computed purely from a fresh device snapshot plus the requested change.
//! It reproduces what Gaming Intelligence would send (`UpdateBehavior` → `SetLongCommand` →
//! `SyncDataBeforeSendLongCommand`) and then applies an independent safety review on the
//! bytes that would actually go on the wire. Nothing is sent here.

use crate::codec::{self, Payload};
use crate::profile::{ModeList, Profile};
use crate::settings::{self, Domain, Risk, Setting, Target};
use crate::{load_state, CodecError};
use serde::Serialize;

/// Payload offsets that must never change as a side effect of a high-level write.
/// (Input source, Type-C power delivery, KVM routing, PBP, presence sensing & its timers,
/// picture mode, hotkey bindings, OSD rotate.)
pub const PROTECTED_OFFSETS: &[(usize, &str)] = &[
    (22, "presence_sensing"),
    (23, "presence_mode"),
    (24, "wake_on_approach"),
    (25, "wake_timer"),
    (26, "lock_on_leave"),
    (27, "lock_timer"),
    (32, "kvm_upstream"),
    (33, "kvm_type_c"),
    (71, "picture_mode"),
    (89, "input_source"),
    (90, "type_c_pd_charge"),
    (105, "pip_display_switch"),
    (106, "pip_audio_switch"),
    (107, "pbp"),
    (108, "pbp_mode"),
    (109, "pbp_custom"),
    (110, "pbp_source"),
    (111, "pbp_display_switch"),
    (112, "pbp_audio_switch"),
    (142, "osd_rotate"),
    (147, "hotkey_up"),
    (148, "hotkey_down"),
    (149, "hotkey_left"),
    (150, "hotkey_right"),
];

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
    pub id: &'static str,
    pub value: i32,
    /// Exact 256-byte payload to send (report ID 0x11 is added by the transport).
    #[serde(skip)]
    pub payload: Payload,
    /// Payload the device is expected to report after the write, for verification:
    /// the current values report with every non-0xFF byte of `payload` applied.
    #[serde(skip)]
    pub expected_values: Payload,
    pub effects: Vec<Effect>,
    /// Bytes that differ between the current values report and what is written
    /// (ignoring bytes written as 0xFF = "not applied").
    pub wire_changes: Vec<ByteChange>,
}

/// Device state the API needs besides the two reports.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    /// Result of the standard HDR status read (CommandType 83); `None` if unknown.
    pub hdr_active: Option<bool>,
}

pub fn read_setting(s: &Setting, p: &Profile) -> i32 {
    match s.target {
        Target::Cmd(c) => p.value(c),
        Target::Num(n) => p.num(n),
    }
}

/// Whether the app would currently write this field (i.e. not 0xFF).
pub fn setting_available(s: &Setting, p: &Profile) -> bool {
    match s.target {
        Target::Cmd(c) => p.enabled(c),
        Target::Num(_) => true,
    }
}

fn effects(before: &Profile, after: &Profile, except: &str) -> Vec<Effect> {
    settings::SETTINGS
        .iter()
        .filter(|s| s.id != except)
        .filter_map(|s| {
            let (a, b) = (read_setting(s, before), read_setting(s, after));
            (a != b).then_some(Effect { id: s.id, from: a, to: b })
        })
        .collect()
}

/// Plan a single high-level change. `confirm_side_effects` must be true for
/// [`Risk::SideEffects`] settings or for any change that alters another setting.
pub fn plan_set(
    values: &Payload,
    status: &Payload,
    ctx: Context,
    id: &str,
    value: i32,
    confirm_side_effects: bool,
) -> Result<Plan, Refusal> {
    let s = settings::find(id).ok_or_else(|| Refusal::UnknownSetting { id: id.to_string() })?;
    if s.risk == Risk::Blocked {
        return Err(Refusal::Blocked { id: s.id, reason: s.notes });
    }
    if !s.domain.contains(value) {
        return Err(Refusal::OutOfDomain { id: s.id, value });
    }
    // The app runs a different, HDR-specific path (pre-send disables most image fields).
    // Not ported: refuse unless HDR is known to be off.
    if ctx.hdr_active != Some(false) || hdr_from_status(status) {
        return Err(Refusal::HdrActive);
    }

    let (before, _) = load_state(values, status)?;
    if !setting_available(s, &before) {
        return Err(Refusal::NotAvailable { id: s.id });
    }
    let (mut p, mut modes): (Profile, ModeList) = load_state(values, status)?;

    // Exactly what a UI handler does before PageCtrlViewModel.LongCommand.
    match s.target {
        Target::Cmd(c) => {
            p.set_value(c, value);
            crate::behavior::update_behavior(&mut p, &mut modes, Profile::command_type(c), value);
        }
        Target::Num(n) => p.set_num(n, value),
    }
    let payload = codec::build_values(&p)?;

    // The app runs SyncDataBeforeSendLongCommand after building; if it wants a preliminary
    // "switch conflicting features off" write followed by a 5 s wait, we do not support it.
    let mut q = p.clone();
    if codec::pre_send_sync(&mut q, values, status, 0)?.preliminary.is_some() {
        return Err(Refusal::PreliminaryWriteRequired);
    }

    // Independent byte-level review of what will actually be sent.
    let wire_changes: Vec<ByteChange> = (0..codec::PAYLOAD_LEN)
        .filter(|&i| payload[i] != 0xFF && payload[i] != values[i] && !(9..=11).contains(&i) && i < codec::VALUES_CR)
        .map(|i| ByteChange { offset: i, from: values[i], to: payload[i] })
        .collect();
    for ch in &wire_changes {
        if let Some((_, name)) = PROTECTED_OFFSETS.iter().find(|(o, _)| *o == ch.offset) {
            return Err(Refusal::ProtectedFieldTouched { offset: ch.offset, name });
        }
    }

    let fx = effects(&before, &p, s.id);
    if (s.risk == Risk::SideEffects || !fx.is_empty()) && !confirm_side_effects {
        return Err(Refusal::NeedsConfirmation { id: s.id, effects: fx });
    }

    let mut expected_values = *values;
    for ch in &wire_changes {
        expected_values[ch.offset] = ch.to;
    }
    Ok(Plan { id: s.id, value, payload, expected_values, effects: fx, wire_changes })
}

/// Verify the device's post-write values report against the plan.
/// Returns offsets whose value differs from what we expected.
pub fn verify(plan: &Plan, after: &Payload) -> Vec<usize> {
    (6..codec::VALUES_CR)
        .filter(|&i| !(9..=11).contains(&i))
        .filter(|&i| plan.payload[i] != 0xFF && !is_reserved(i))
        .filter(|&i| after[i] != plan.expected_values[i])
        .collect()
}

fn is_reserved(i: usize) -> bool {
    i == 39 || (161..=173).contains(&i) || i == 175 || (181..=192).contains(&i) || (194..=196).contains(&i)
}

/// Snapshot view for the API.
#[derive(Debug, Clone, Serialize)]
pub struct SettingView {
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub value: i32,
    /// Value as shown in the MSI UI (e.g. OLED-care levels are 1-based).
    pub ui_value: i32,
    pub available: bool,
    pub writable: bool,
    pub risk: Risk,
    pub domain: Domain,
    pub notes: &'static str,
}

pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    let (p, _) = load_state(values, status)?;
    Ok(settings::SETTINGS
        .iter()
        .map(|s| {
            let v = read_setting(s, &p);
            let available = setting_available(s, &p);
            SettingView {
                id: s.id,
                label: s.label,
                group: s.group,
                value: v,
                ui_value: v + s.ui_offset,
                available,
                writable: available && s.risk != Risk::Blocked,
                risk: s.risk,
                domain: s.domain,
                notes: s.notes,
            }
        })
        .collect())
}

/// Cross-check from the availability report: in every captured HDR-on sample the
/// DisplayHDR (26) and HDR Brightness (115) items become available, and never otherwise.
/// Used only as a second opinion next to the dedicated HDR read (CommandType 83).
pub fn hdr_from_status(status: &Payload) -> bool {
    codec::status_item_enabled(status[26]) || codec::status_item_enabled(status[115])
}