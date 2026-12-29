//! Model-independent entry points. Register identities in `registry` and select the
//! protocol once in `ModelId::protocol`. Combined readers cannot supply a write implementation.

mod registry;
pub use registry::{MODELS, ModelId, ModelInfo, UsbId, by_gi_index, by_key, by_usb};

use crate::catalog::{SettingInfo, SettingView};
use crate::error::CodecError;
use crate::models::combined::Reader;
use crate::models::{
    mag271kpd7, mag322urd16, mag401qr20, meg_x, mpg271qr_qd_oled_x50, mpg322ur_qd_oled_x24, mpg341cqr_qd_oled_x36,
    mpgoled322urdy24,
};
use crate::plan::{Change, Confirmation, Context, ExecutablePlan, PlanFingerprint, Refusal};
use crate::profiles::{ImportError, ModeProfile};
use crate::reminder::{ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError};
use crate::short_models::{self, ShortModel};
use serde::Serialize;

pub(crate) enum Protocol {
    Mpg322urQdOledX24,
    ReadOnly(&'static Reader),
    Short(ShortModel),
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

/// The models share the MPG 322UR QD-OLED X24's 256-byte report type.
fn combined_report(b: &[u8]) -> Result<&mpg322ur_qd_oled_x24::Payload, CodecError> {
    <&mpg322ur_qd_oled_x24::Payload>::try_from(b)
        .map_err(|_| CodecError::BadLength { expected: mpg322ur_qd_oled_x24::PAYLOAD_LEN, got: b.len() })
}

impl ModelId {
    pub(crate) fn protocol(self) -> Protocol {
        match self {
            Self::Mpg322urQdOledX24 => Protocol::Mpg322urQdOledX24,
            Self::Mpg271qrQdOledX50 => Protocol::ReadOnly(&mpg271qr_qd_oled_x50::READER),
            Self::Mpg341cqrQdOledX36 => Protocol::ReadOnly(&mpg341cqr_qd_oled_x36::READER),
            Self::Mag271kpd7 => Protocol::ReadOnly(&mag271kpd7::READER),
            Self::Mag322urd16 => Protocol::ReadOnly(&mag322urd16::READER),
            Self::MegX => Protocol::ReadOnly(&meg_x::READER),
            Self::Mpgoled322urdy24 => Protocol::ReadOnly(&mpgoled322urdy24::READER),
            Self::Mag401qr20 => Protocol::ReadOnly(&mag401qr20::READER),
            Self::Short(m) => Protocol::Short(m),
        }
    }

    pub fn catalog(self) -> &'static [SettingInfo] {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::settings::SETTINGS,
            Protocol::ReadOnly(reader) => (reader.catalog)(),
            Protocol::Short(m) => m.catalog(),
        }
    }

    /// Picture-mode keys in protocol index order.
    pub fn picture_modes(self) -> &'static [&'static str] {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => &mpg322ur_qd_oled_x24::Mode::KEYS,
            Protocol::ReadOnly(reader) => reader.modes,
            Protocol::Short(m) => m.picture_modes(),
        }
    }

    /// Short commands have their own key space, including a distinct HDR preset.
    pub fn resolve_mode_key(self, input: &str) -> Option<&'static str> {
        let modes = self.picture_modes();
        let direct = modes.iter().copied().find(|k| k.eq_ignore_ascii_case(input));
        if matches!(self, Self::Short(_)) {
            return direct;
        }
        direct.or_else(|| {
            self.mode_aliases()
                .iter()
                .find(|(alias, key)| alias.eq_ignore_ascii_case(input) && modes.contains(key))
                .map(|(_, key)| *key)
        })
    }

    /// Exact lowercase legacy keys accepted on profile/backup/storage load.
    pub fn mode_aliases(self) -> &'static [(&'static str, &'static str)] {
        mpg322ur_qd_oled_x24::Mode::KEY_ALIASES
    }

    /// The settings each picture mode keeps for itself: what a mode switch applies from a stored
    /// profile (everything else is global and keeps the device's value).
    pub fn mode_scoped_settings(self) -> &'static [&'static str] {
        mpg322ur_qd_oled_x24::settings::MODE_SCOPED
    }

    /// Protected payload offsets and field names that high-level writes may not alter.
    pub fn protected_offsets(self) -> &'static [(usize, &'static str)] {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::plan::PROTECTED_OFFSETS,
            // Nothing is written to a read-only model.
            Protocol::ReadOnly(_) | Protocol::Short(_) => &[],
        }
    }

    /// Picture modes that may not be applied while HDR is on.
    pub fn mode_blocked_while_hdr(self, mode: &str) -> bool {
        mpg322ur_qd_oled_x24::Mode::from_key(mode).is_some_and(|m| !m.allowed_while_hdr())
    }

    /// Settings the monitor's OSD greys out while HDR is on; the planners refuse them in HDR.
    pub fn disabled_in_hdr(self, id: &str) -> bool {
        mpg322ur_qd_oled_x24::settings::disabled_in_hdr(id)
    }

    /// Settings the planners refuse while HDR is on ([`Self::disabled_in_hdr`] plus the picture
    /// settings Gaming Intelligence's HDR path never sends).
    pub fn refused_in_hdr(self, id: &str) -> bool {
        mpg322ur_qd_oled_x24::settings::refused_in_hdr(id)
    }

    /// The parent predicates (`(parent id, required value)`) that must all hold for setting
    /// `id` to be active; empty when it has none.
    pub fn parent_gates(self, id: &str) -> &'static [(&'static str, i32)] {
        mpg322ur_qd_oled_x24::settings::parent_gates(id)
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
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => {
                let mode = mpg322ur_qd_oled_x24::Mode::from_key(profile.mode)
                    .ok_or_else(|| ImportError::BadField("mode".into()))?;
                mpg322ur_qd_oled_x24::profiles::from_data(mode, &profile.data)?;
            }
            Protocol::ReadOnly(_) | Protocol::Short(_) => {
                return Err(ImportError::UnknownModel(self.info().gi_model_index));
            }
        }
        Ok(())
    }

    /// Validate a values report (`5800<00` reply) for this model: length, header, CR.
    pub fn check_values_report(self, values: &[u8]) -> Result<(), CodecError> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::codec::check_values_report(combined_report(values)?),
            Protocol::ReadOnly(reader) => (reader.check_values)(combined_report(values)?),
            Protocol::Short(m) => m.validate(values),
        }
    }

    /// Validate a status report for this model.
    pub fn check_status_report(self, status: &[u8]) -> Result<(), CodecError> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::codec::check_status_report(combined_report(status)?),
            Protocol::ReadOnly(reader) => (reader.check_status)(combined_report(status)?),
            Protocol::Short(_) => short_models::check_status(status),
        }
    }

    /// Validate an outgoing combined write for this model. A read-only model accepts none.
    pub fn check_write_payload(self, payload: &[u8]) -> Result<(), CodecError> {
        if !self.info().writable {
            return Err(CodecError::Unsupported { what: "writing" });
        }
        let p = combined_report(payload)?;
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::codec::check_values_report(p),
            Protocol::ReadOnly(_) | Protocol::Short(_) => Err(CodecError::Unsupported { what: "writing" }),
        }
    }

    pub fn hdr_from_status(self, status: &[u8]) -> Result<Option<bool>, CodecError> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => Ok(mpg322ur_qd_oled_x24::plan::hdr_from_status(combined_report(status)?)),
            Protocol::ReadOnly(_) => {
                // Even models reading offsets 26 and 115 lack evidence for the MPG 322UR QD-OLED X24 encodings.
                combined_report(status)?;
                Ok(None)
            }
            Protocol::Short(_) => Ok(None),
        }
    }

    pub fn snapshot(self, values: &[u8], status: &[u8]) -> Result<Snapshot, CodecError> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => {
                mpg322ur_qd_oled_x24::plan::read_snapshot(combined_report(values)?, combined_report(status)?)
            }
            Protocol::ReadOnly(reader) => (reader.snapshot)(combined_report(values)?, combined_report(status)?),
            Protocol::Short(m) => m.snapshot(values, status),
        }
    }

    fn plan_set(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        id: &str,
        value: i32,
        confirm: bool,
    ) -> Result<ExecutablePlan, Refusal> {
        self.check_writable()?;
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::plan::plan_set(
                combined_report(values)?,
                combined_report(status)?,
                ctx,
                id,
                value,
                confirm,
            ),
            Protocol::ReadOnly(_) | Protocol::Short(_) => Err(Refusal::ReadOnlyModel { model: self }),
        }
    }

    /// Switch picture mode and restore `target`'s stored settings. Always needs `confirm`.
    fn plan_switch_mode(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        target: &ModeProfile,
        confirm: bool,
    ) -> Result<ExecutablePlan, Refusal> {
        self.check_writable()?;
        if target.model != self {
            return Err(Refusal::WrongModel { expected: self, got: target.model });
        }
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => {
                let mode = mpg322ur_qd_oled_x24::Mode::from_key(target.mode)
                    .ok_or_else(|| Refusal::Codec { message: format!("unknown picture mode {:?}", target.mode) })?;
                let p = mpg322ur_qd_oled_x24::profiles::from_data(mode, &target.data)
                    .map_err(|e| Refusal::Codec { message: e.to_string() })?;
                mpg322ur_qd_oled_x24::plan::plan_switch_mode(
                    combined_report(values)?,
                    combined_report(status)?,
                    ctx,
                    &p,
                    confirm,
                )
            }
            Protocol::ReadOnly(_) | Protocol::Short(_) => Err(Refusal::ReadOnlyModel { model: self }),
        }
    }

    /// [`Refusal::ReadOnlyModel`] for a model without evidenced writes, before anything else.
    fn check_writable(self) -> Result<(), Refusal> {
        if self.info().writable { Ok(()) } else { Err(Refusal::ReadOnlyModel { model: self }) }
    }

    /// Set `id` to `value` under `c`: a confirmed send carries exactly the reviewed plan or nothing.
    pub fn plan_set_with(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        id: &str,
        value: i32,
        c: Confirmation,
    ) -> Result<ExecutablePlan, Refusal> {
        self.plan_with(values, c, false, |confirm| self.plan_set(values, status, ctx, id, value, confirm))
    }

    /// Switch picture modes under `c`.
    pub fn plan_switch_mode_with(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        target: &ModeProfile,
        c: Confirmation,
    ) -> Result<ExecutablePlan, Refusal> {
        self.plan_with(values, c, true, |confirm| self.plan_switch_mode(values, status, ctx, target, confirm))
    }

    fn plan_with(
        self,
        values: &[u8],
        c: Confirmation,
        is_switch: bool,
        mut plan: impl FnMut(bool) -> Result<ExecutablePlan, Refusal>,
    ) -> Result<ExecutablePlan, Refusal> {
        self.check_writable()?;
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
                    Err(Refusal::NeedsConfirmation {
                        id: p.id,
                        effects: p.effects.clone(),
                        change: Some(p.change.clone()),
                        from_mode: Some(from_mode),
                        fingerprint,
                    })
                }
                other => other.map(ExecutablePlan::authorize),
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
                    return Ok(p.authorize());
                }
                let fingerprint = self.plan_fingerprint(values, &p);
                if fingerprint != r.fingerprint {
                    return Err(Refusal::PlanChanged {
                        id: p.id,
                        effects: p.effects.clone(),
                        change: p.change.clone(),
                        from_mode,
                        fingerprint,
                    });
                }
                Ok(p.authorize())
            }
        }
    }

    /// FNV-1a digest of what `plan` changes on a device reporting `values`: the model, the
    /// recognized picture mode, the request, its effects and the changed bytes. Unchanged
    /// payload bytes are left out so unrelated activity does not invalidate a review.
    pub fn plan_fingerprint(self, values: &[u8], plan: &crate::PlanPreview) -> PlanFingerprint {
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
    pub fn verify(self, plan: &ExecutablePlan, after_values: &[u8]) -> Vec<usize> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::plan::verify(plan, after_values),
            // Nothing is ever applied to a read-only model, so nothing can verify.
            Protocol::ReadOnly(_) | Protocol::Short(_) => (0..after_values.len()).collect(),
        }
    }

    /// The picture-mode key `values` reports, or `None` when the mode byte is not one the model
    /// knows. [`ModelId::snapshot`] and [`ModelId::capture_profile`] fall back to a default mode
    /// for such a byte (as the vendor app does), so check this before trusting their mode.
    pub fn recognized_mode(self, values: &[u8]) -> Option<&'static str> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::recognized_mode(combined_report(values).ok()?)
                .map(mpg322ur_qd_oled_x24::Mode::key),
            Protocol::ReadOnly(reader) => (reader.recognized_mode)(combined_report(values).ok()?),
            Protocol::Short(m) => m.mode(values),
        }
    }

    /// Where catalogued setting `id` keeps its value inside this model's [`ModeProfile::data`],
    /// as a JSON pointer (`serde_json::Value::pointer`). Lets model-independent code carry one
    /// setting's value between profiles without knowing the data layout.
    pub fn profile_value_pointer(self, id: &str) -> Option<String> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::profiles::value_pointer(id),
            Protocol::ReadOnly(_) | Protocol::Short(_) => None,
        }
    }

    /// Like [`ModelId::profile_value_pointer`], for the setting's whole field in the profile data
    /// (its value with any flags, e.g. whether it was observed when captured).
    pub fn profile_field_pointer(self, id: &str) -> Option<String> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::profiles::field_pointer(id),
            Protocol::ReadOnly(_) | Protocol::Short(_) => None,
        }
    }

    /// The device's current settings as a stored profile of its current mode.
    pub fn capture_profile(self, values: &[u8], status: &[u8]) -> Result<ModeProfile, CodecError> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => {
                let (p, _) = mpg322ur_qd_oled_x24::load_state(combined_report(values)?, combined_report(status)?)?;
                Ok(ModeProfile { model: self, mode: p.mode.key(), data: mpg322ur_qd_oled_x24::profiles::to_data(&p) })
            }
            // A stored profile only feeds a mode switch, which a read-only model refuses.
            Protocol::ReadOnly(_) | Protocol::Short(_) => Err(CodecError::Unsupported { what: "profile capture" }),
        }
    }

    /// Short-report command to poll for a pending Panel Protect reminder, if supported.
    pub fn reminder_poll_command(self) -> Option<&'static [u8]> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => Some(mpg322ur_qd_oled_x24::reminder::POLL_CMD),
            Protocol::ReadOnly(_) | Protocol::Short(_) => None,
        }
    }

    /// Decode a Panel Protect reminder poll response for this model, if supported.
    pub fn decode_reminder(self, raw: &[u8]) -> Option<ReminderPoll> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => Some(mpg322ur_qd_oled_x24::reminder::decode(raw)),
            Protocol::ReadOnly(_) | Protocol::Short(_) => None,
        }
    }

    /// Encode an explicit reply command for a Panel Protect reminder event on this model.
    pub fn encode_reminder_reply(
        self,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<&'static [u8], ReminderReplyError> {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::reminder::encode_reply(event, reply),
            Protocol::ReadOnly(_) | Protocol::Short(_) => Err(ReminderReplyError::UnsupportedModel { model: self }),
        }
    }

    /// Returns `true` if `raw` is a valid Panel Protect reminder reply ACK for this model.
    pub fn is_reminder_ack(self, raw: &[u8]) -> bool {
        match self.protocol() {
            Protocol::Mpg322urQdOledX24 => mpg322ur_qd_oled_x24::reminder::is_ack(raw),
            Protocol::ReadOnly(_) | Protocol::Short(_) => false,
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
