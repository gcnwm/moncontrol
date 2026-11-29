//! Model registry and model-independent entry points.
//!
//! Adding a model: implement `models::<name>`, add a [`ModelId`] variant, register a
//! [`ModelInfo`] row in [`MODELS`] and add one match arm per [`ModelId`] method. Callers
//! (CLI, app) only use this module and never need to change.

use crate::catalog::{SettingInfo, SettingView};
use crate::error::CodecError;
use crate::models::mpg322ur_x24;
use crate::plan::{Change, Confirmation, Context, Plan, PlanFingerprint, Refusal};
use crate::profiles::{ImportError, ModeProfile};
use crate::reminder::{ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError};
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    Mpg322urQdOledX24,
}

#[derive(Debug)]
pub struct ModelInfo {
    pub id: ModelId,
    /// Stable persistence / CLI key.
    pub key: &'static str,
    /// Full marketing name.
    pub name: &'static str,
    /// UI title.
    pub short_name: &'static str,
    /// `MonitorFactory.ModelType` in Gaming Intelligence exports (`ModelIndex`).
    pub gi_model_index: i64,
    pub usb_vid: u16,
    pub usb_pid: u16,
    pub hid_interface: i32,
    /// The manual OLED maintenance (Panel Protect) command is known for this model.
    pub panel_protect: bool,
}

pub static MODELS: &[ModelInfo] = &[ModelInfo {
    id: ModelId::Mpg322urQdOledX24,
    key: "mpg322ur_qd_oled_x24",
    name: "MSI MPG 322UR QD-OLED X24",
    short_name: "322UR X24",
    gi_model_index: 142,
    usb_vid: 0x1462,
    usb_pid: 0x3FA4,
    hid_interface: 0,
    panel_protect: true,
}];

pub fn by_usb(vid: u16, pid: u16, interface: i32) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.usb_vid == vid && m.usb_pid == pid && m.hid_interface == interface)
}

pub fn by_gi_index(index: i64) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.gi_model_index == index)
}

pub fn by_key(key: &str) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.key == key)
}

/// Model-independent picture of a device state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    /// Current picture-mode key.
    pub mode: &'static str,
    /// Picture modes the status report currently enables.
    pub available_modes: Vec<&'static str>,
    pub settings: Vec<SettingView>,
}

fn mpg322ur_x24_report(b: &[u8]) -> Result<&mpg322ur_x24::Payload, CodecError> {
    <&mpg322ur_x24::Payload>::try_from(b).map_err(|_| CodecError::BadLength { expected: mpg322ur_x24::PAYLOAD_LEN, got: b.len() })
}

impl ModelId {
    pub fn info(self) -> &'static ModelInfo {
        MODELS.iter().find(|m| m.id == self).expect("every ModelId is registered")
    }

    pub fn catalog(self) -> &'static [SettingInfo] {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::settings::SETTINGS,
        }
    }

    /// Picture-mode keys in protocol index order.
    pub fn picture_modes(self) -> &'static [&'static str] {
        match self {
            ModelId::Mpg322urQdOledX24 => &mpg322ur_x24::Mode::KEYS,
        }
    }

    /// Resolve case-insensitive user input to a canonical picture-mode key.
    pub fn resolve_mode_key(self, input: &str) -> Option<&'static str> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::Mode::resolve_key(input).map(|m| m.key()),
        }
    }

    /// Exact lowercase legacy keys accepted on profile/backup/storage load.
    pub fn mode_aliases(self) -> &'static [(&'static str, &'static str)] {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::Mode::KEY_ALIASES,
        }
    }

    /// The settings each picture mode keeps for itself: what a mode switch applies from a stored
    /// profile (everything else is global and keeps the device's value).
    pub fn mode_scoped_settings(self) -> &'static [&'static str] {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::settings::MODE_SCOPED,
        }
    }

    /// Protected payload offsets and field names that high-level writes may not alter.
    pub fn protected_offsets(self) -> &'static [(usize, &'static str)] {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::plan::PROTECTED_OFFSETS,
        }
    }

    /// Picture modes that may not be applied while HDR is on.
    pub fn mode_blocked_while_hdr(self, mode: &str) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::Mode::from_key(mode).is_some_and(|m| !m.allowed_while_hdr()),
        }
    }

    /// Settings the monitor's OSD greys out while HDR is on; the planners refuse them in HDR.
    pub fn disabled_in_hdr(self, id: &str) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::settings::disabled_in_hdr(id),
        }
    }

    /// Settings the planners refuse while HDR is on ([`Self::disabled_in_hdr`] plus the picture
    /// settings Gaming Intelligence's HDR path never sends).
    pub fn refused_in_hdr(self, id: &str) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::settings::refused_in_hdr(id),
        }
    }

    /// The parent predicates (`(parent id, required value)`) that must all hold for setting
    /// `id` to be active; empty when it has none.
    pub fn parent_gates(self, id: &str) -> &'static [(&'static str, i32)] {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::settings::parent_gates(id),
        }
    }

    /// Validate that `profile` belongs to `self`, names a picture mode of `self`, and has
    /// well-formed model-specific `data`.
    pub fn validate_profile(self, profile: &ModeProfile) -> Result<(), ImportError> {
        if profile.model != self {
            return Err(ImportError::BadField("model".into()));
        }
        if !self.picture_modes().contains(&profile.mode) {
            return Err(ImportError::BadField("mode".into()));
        }
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let mode = mpg322ur_x24::Mode::from_key(profile.mode)
                    .ok_or_else(|| ImportError::BadField("mode".into()))?;
                mpg322ur_x24::profiles::from_data(mode, &profile.data)?;
            }
        }
        Ok(())
    }

    pub fn hdr_from_status(self, status: &[u8]) -> Result<Option<bool>, CodecError> {
        match self {
            ModelId::Mpg322urQdOledX24 => Ok(mpg322ur_x24::plan::hdr_from_status(mpg322ur_x24_report(status)?)),
        }
    }

    pub fn snapshot(self, values: &[u8], status: &[u8]) -> Result<Snapshot, CodecError> {
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mpg322ur_x24::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes.iter().filter(|(_, on)| *on).map(|(m, _)| m.key()).collect(),
                    settings: mpg322ur_x24::plan::snapshot(v, s)?,
                })
            }
        }
    }

    pub fn plan_set(self, values: &[u8], status: &[u8], ctx: Context, id: &str, value: i32, confirm: bool) -> Result<Plan, Refusal> {
        match self {
            ModelId::Mpg322urQdOledX24 => {
                mpg322ur_x24::plan::plan_set(mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?, ctx, id, value, confirm)
            }
        }
    }

    /// Switch picture mode and restore `target`'s stored settings. Always needs `confirm`.
    pub fn plan_switch_mode(self, values: &[u8], status: &[u8], ctx: Context, target: &ModeProfile, confirm: bool) -> Result<Plan, Refusal> {
        if target.model != self {
            return Err(Refusal::WrongModel { expected: self, got: target.model });
        }
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let mode = mpg322ur_x24::Mode::from_key(target.mode)
                    .ok_or_else(|| Refusal::Codec { message: format!("unknown picture mode {:?}", target.mode) })?;
                let p = mpg322ur_x24::profiles::from_data(mode, &target.data).map_err(|e| Refusal::Codec { message: e.to_string() })?;
                mpg322ur_x24::plan::plan_switch_mode(mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?, ctx, &p, confirm)
            }
        }
    }

    /// Set `id` to `value` under `c`: a confirmed send carries exactly the reviewed plan or nothing.
    pub fn plan_set_with(self, values: &[u8], status: &[u8], ctx: Context, id: &str, value: i32, c: Confirmation) -> Result<Plan, Refusal> {
        self.plan_with(values, c, false, |confirm| self.plan_set(values, status, ctx, id, value, confirm))
    }

    /// Like [`ModelId::plan_switch_mode`] under `c`.
    pub fn plan_switch_mode_with(self, values: &[u8], status: &[u8], ctx: Context, target: &ModeProfile, c: Confirmation) -> Result<Plan, Refusal> {
        self.plan_with(values, c, true, |confirm| self.plan_switch_mode(values, status, ctx, target, confirm))
    }

    fn plan_with(
        self,
        values: &[u8],
        c: Confirmation,
        is_switch: bool,
        mut plan: impl FnMut(bool) -> Result<Plan, Refusal>,
    ) -> Result<Plan, Refusal> {
        match c {
            Confirmation::Preview => {
                self.recognized_mode(values).ok_or(Refusal::StartingModeUnknown)?;
                plan(true)
            }
            Confirmation::None => match plan(false) {
                Err(Refusal::NeedsConfirmation { .. }) => {
                    let from_mode = self.recognized_mode(values).ok_or(Refusal::StartingModeUnknown)?;
                    let p = plan(true)?;
                    let fingerprint = Some(self.plan_fingerprint(values, &p));
                    Err(Refusal::NeedsConfirmation { id: p.id, effects: p.effects, change: Some(p.change), from_mode: Some(from_mode), fingerprint })
                }
                other => other,
            },
            Confirmation::Reviewed(r) => {
                if let Some(expected) = r.from_mode {
                    let found = self.recognized_mode(values);
                    if found != Some(expected) {
                        return Err(Refusal::ModeChanged { expected, found });
                    }
                } else if is_switch {
                    return Err(Refusal::StartingModeUnknown);
                }
                let from_mode = self.recognized_mode(values).ok_or(Refusal::StartingModeUnknown)?;
                let p = plan(true)?;
                if p.wire_changes.is_empty() {
                    return Ok(p);
                }
                let fingerprint = self.plan_fingerprint(values, &p);
                if fingerprint != r.fingerprint {
                    return Err(Refusal::PlanChanged { id: p.id, effects: p.effects, change: p.change, from_mode, fingerprint });
                }
                Ok(p)
            }
        }
    }

    /// FNV-1a digest of what `plan` changes on a device reporting `values`: the model, the
    /// recognized picture mode, the request, its effects and the changed bytes. Unchanged
    /// payload bytes are left out so unrelated activity does not invalidate a review.
    pub fn plan_fingerprint(self, values: &[u8], plan: &Plan) -> PlanFingerprint {
        let mut h = Fnv1a::new();
        h.bytes(b"moncontrol-plan-v1\0");
        h.bytes(self.info().key.as_bytes());
        h.bytes(b"\0");
        h.bytes(self.recognized_mode(values).unwrap_or("").as_bytes());
        h.bytes(b"\0");
        h.bytes(plan.id.as_bytes());
        h.bytes(b"\0");
        h.bytes(&plan.value.to_le_bytes());
        match &plan.change {
            Change::Setting { id, from, to } => {
                h.bytes(b"setting\0");
                h.bytes(id.as_bytes());
                h.bytes(b"\0");
                h.bytes(&from.to_le_bytes());
                h.bytes(&to.to_le_bytes());
            }
            Change::Mode { from, to } => {
                h.bytes(b"mode\0");
                h.bytes(from.as_bytes());
                h.bytes(b"\0");
                h.bytes(to.as_bytes());
                h.bytes(b"\0");
            }
        }
        h.bytes(&(plan.effects.len() as u32).to_le_bytes());
        for e in &plan.effects {
            h.bytes(e.id.as_bytes());
            h.bytes(b"\0");
            h.bytes(&e.from.to_le_bytes());
            h.bytes(&e.to.to_le_bytes());
        }
        h.bytes(&(plan.wire_changes.len() as u32).to_le_bytes());
        for c in &plan.wire_changes {
            h.bytes(&(c.offset as u32).to_le_bytes());
            h.bytes(&[c.from, c.to]);
        }
        PlanFingerprint(h.0)
    }

    /// Offsets of `after_values` that disagree with the plan (empty = verified).
    pub fn verify(self, plan: &Plan, after_values: &[u8]) -> Vec<usize> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::plan::verify(plan, after_values),
        }
    }

    /// The picture-mode key `values` reports, or `None` when the mode byte is not one the model
    /// knows. [`ModelId::snapshot`] and [`ModelId::capture_profile`] fall back to a default mode
    /// for such a byte (as the vendor app does), so check this before trusting their mode.
    pub fn recognized_mode(self, values: &[u8]) -> Option<&'static str> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::recognized_mode(mpg322ur_x24_report(values).ok()?).map(|m| m.key()),
        }
    }

    /// Where catalogued setting `id` keeps its value inside this model's [`ModeProfile::data`],
    /// as a JSON pointer (`serde_json::Value::pointer`). Lets model-independent code carry one
    /// setting's value between profiles without knowing the data layout.
    pub fn profile_value_pointer(self, id: &str) -> Option<String> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::profiles::value_pointer(id),
        }
    }

    /// Like [`ModelId::profile_value_pointer`], for the setting's whole field in the profile data
    /// (its value with any flags, e.g. whether it was observed when captured).
    pub fn profile_field_pointer(self, id: &str) -> Option<String> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::profiles::field_pointer(id),
        }
    }

    /// The device's current settings as a stored profile of its current mode.
    pub fn capture_profile(self, values: &[u8], status: &[u8]) -> Result<ModeProfile, CodecError> {
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let (p, _) = mpg322ur_x24::load_state(mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?)?;
                Ok(ModeProfile { model: self, mode: p.mode.key(), data: mpg322ur_x24::profiles::to_data(&p) })
            }
        }
    }

    /// Short-report command to poll for a pending Panel Protect reminder, if supported.
    pub fn reminder_poll_command(self) -> Option<&'static [u8]> {
        match self {
            ModelId::Mpg322urQdOledX24 => Some(mpg322ur_x24::reminder::POLL_CMD),
        }
    }

    /// Decode a Panel Protect reminder poll response for this model, if supported.
    pub fn decode_reminder(self, raw: &[u8]) -> Option<ReminderPoll> {
        match self {
            ModelId::Mpg322urQdOledX24 => Some(mpg322ur_x24::reminder::decode(raw)),
        }
    }

    /// Encode an explicit reply command for a Panel Protect reminder event on this model.
    pub fn encode_reminder_reply(
        self,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<&'static [u8], ReminderReplyError> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::reminder::encode_reply(event, reply),
        }
    }

    /// Returns `true` if `raw` is a valid Panel Protect reminder reply ACK for this model.
    pub fn is_reminder_ack(self, raw: &[u8]) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::reminder::is_ack(raw),
        }
    }
}

struct Fnv1a(u64);

impl Fnv1a {
    fn new() -> Self {
        Fnv1a(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}
