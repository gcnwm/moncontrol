//! Safe write planning for the MPG 322UR QD-OLED X24.
//!
//! A [`ExecutablePlan`] is computed purely from a fresh device snapshot plus the requested change.
//! It reproduces what Gaming Intelligence would send (`UpdateBehavior` → `SetLongCommand` →
//! `SyncDataBeforeSendLongCommand`) and then applies an independent safety review on the
//! bytes that would actually go on the wire. Nothing is sent here.
//!
//! HDR must be known and agreed by the dedicated read and the status report ([`Refusal::HdrUnknown`]
//! otherwise). While HDR is on, writes follow GI's HDR path: the HDR-disabled items are refused
//! ([`settings::refused_in_hdr`]) and [`codec::hdr_disables`] is applied before the build.

use super::codec::{self, Payload};
use super::fields::cmd::{CUR_MODE, IMAGE_COLOR_TEMPERAUTER, IMAGE_DISPLAY_HDR, IMAGE_HDRBRIGHTNESS};
use super::fields::num::IMAGE_COLOR_TEMPERATURE_CUSTOM_ENABLE;
use super::load_state;
use super::profile::{ModeList, Profile};
use super::settings::{self, SETTINGS, TARGETS, Target};
use crate::catalog::{Risk, SettingView};
use crate::error::CodecError;
use crate::model::ModelId;
use crate::plan::{ByteChange, Change, Context, Effect, ExecutablePlan, Refusal};

const MODEL: ModelId = ModelId::Mpg322urQdOledX24;

/// Payload offset of the picture-mode byte (`0x30 + Mode::index`).
pub const MODE_OFFSET: usize = 71;

/// Payload offsets that must never change as a side effect of a high-level write.
/// (Input source, Type-C power delivery, KVM routing, PBP, presence sensing & its timers,
/// picture mode, hotkey bindings, OSD rotate.) Only [`plan_switch_mode`] may change
/// [`MODE_OFFSET`]. Offset 28 (`adaptive_dim`) is intentionally omitted so `ai_brightness`
/// Auto/Custom can clear it. It is catalogued as [`Risk::Blocked`] in [`SETTINGS`], so any
/// change is listed as an [`Effect`] and requires confirmation.
pub const PROTECTED_OFFSETS: &[(usize, &str)] = &[
    (22, "presence_sensing"),
    (23, "presence_mode"),
    (24, "wake_on_approach"),
    (25, "wake_timer"),
    (26, "lock_on_leave"),
    (27, "lock_timer"),
    (32, "kvm_upstream"),
    (33, "kvm_type_c"),
    (MODE_OFFSET, "picture_mode"),
    (89, "input_source"),
    (90, "type_c_pd_charge"),
    (93, "pip_source"),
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

pub fn read_setting(t: Target, p: &Profile) -> i32 {
    match t {
        Target::Cmd(c) => p.value(c),
        Target::Num(n) => p.num(n),
    }
}

/// Whether the wire layer enables this field (i.e. not 0xFF).
fn field_wire_enabled(t: Target, p: &Profile) -> bool {
    match t {
        Target::Cmd(c) => p.enabled(c),
        Target::Num(_) => true,
    }
}

/// Whether all protocol-level parent gates for `id` are currently satisfied in `p`.
fn parent_active(id: &str, p: &Profile) -> bool {
    settings::parent_gates(id).iter().all(|&(parent_id, req)| {
        let Some((ps, pt)) = settings::find(parent_id) else {
            return false;
        };
        setting_available(ps.id, pt, p) && read_setting(pt, p) == req
    })
}

/// Whether the setting is currently available (wire-enabled and its parent gate, if any, is active).
///
/// HDR Brightness additionally needs DisplayHDR enabled, and is available under EOTF Boost (2)
/// whatever its own status says: the OSD adjusts it there (operator evidence 2026-11-28), though
/// GI's `DisplayHDR_Behavior` greys it (research/il/x24-displayhdr-behavior-il.txt).
pub fn setting_available(id: &str, t: Target, p: &Profile) -> bool {
    if id == "hdr_brightness" {
        return p.enabled(IMAGE_DISPLAY_HDR)
            && (field_wire_enabled(t, p) || p.value(IMAGE_DISPLAY_HDR) == 2)
            && parent_active(id, p);
    }
    field_wire_enabled(t, p) && parent_active(id, p)
}

fn effects(
    values: &Payload,
    before: &Profile,
    after: &Profile,
    wire_changes: &[ByteChange],
    except: &str,
) -> Vec<Effect> {
    SETTINGS
        .iter()
        .zip(TARGETS)
        .filter(|(s, _)| s.id != except)
        .filter_map(|(s, &t)| {
            let (a, b) = (read_setting(t, before), read_setting(t, after));
            if a != b {
                Some(Effect { id: s.id, from: a, to: b })
            } else {
                let span = settings::wire_span(t);
                wire_changes.iter().any(|ch| span.contains(&ch.offset)).then(|| Effect {
                    id: s.id,
                    from: settings::raw_wire_value(t, values),
                    to: b,
                })
            }
        })
        .collect()
}

/// Independent byte-level review of what will actually be sent: the bytes that differ from
/// the current values report (ignoring 0xFF = "not applied"), refusing any protected offset.
/// `allow_mode_byte` exempts only [`MODE_OFFSET`].
fn review(values: &Payload, payload: &Payload, allow_mode_byte: bool) -> Result<Vec<ByteChange>, Refusal> {
    let wire_changes: Vec<ByteChange> = (0..codec::PAYLOAD_LEN)
        .filter(|&i| payload[i] != 0xFF && payload[i] != values[i] && !(9..=11).contains(&i) && i < codec::VALUES_CR)
        .map(|i| ByteChange { offset: i, from: values[i], to: payload[i] })
        .collect();
    for ch in &wire_changes {
        if allow_mode_byte && ch.offset == MODE_OFFSET {
            continue;
        }
        if let Some((_, name)) = PROTECTED_OFFSETS.iter().find(|(o, _)| *o == ch.offset) {
            return Err(Refusal::ProtectedFieldTouched { offset: ch.offset, name });
        }
        if !TARGETS.iter().any(|&t| settings::wire_span(t).contains(&ch.offset)) {
            return Err(Refusal::Codec { message: format!("uncatalogued payload offset {} would change", ch.offset) });
        }
    }
    Ok(wire_changes)
}

/// The app runs SyncDataBeforeSendLongCommand after building; if it wants a preliminary
/// "switch conflicting features off" write followed by a 5 s wait, we do not support it.
fn refuse_two_step(p: &Profile, values: &Payload, status: &Payload, hdr: bool) -> Result<(), Refusal> {
    let mut q = p.clone();
    if codec::pre_send_sync(&mut q, values, status, hdr as i32)?.preliminary.is_some() {
        return Err(Refusal::PreliminaryWriteRequired);
    }
    Ok(())
}

/// Whether HDR is on, when the dedicated HDR read and the status report agree on it; anything
/// else (unknown or disagreeing) is refused.
fn hdr_state(status: &Payload, ctx: Context) -> Result<bool, Refusal> {
    match (ctx.hdr_active, hdr_from_status(status)) {
        (Some(false), Some(false)) => Ok(false),
        (Some(true), Some(true)) => Ok(true),
        _ => Err(Refusal::HdrUnknown),
    }
}

const CUSTOM_RGB: [&str; 3] = ["color_r", "color_g", "color_b"];

/// Color Temperature or its Custom option is disabled by the status report, so the custom RGB
/// has no effect (and is not GI's to change while HDR is on).
fn custom_rgb_off(p: &Profile) -> bool {
    !p.enabled(IMAGE_COLOR_TEMPERAUTER) || !p.flag(IMAGE_COLOR_TEMPERATURE_CUSTOM_ENABLE)
}

fn span_of(id: &str) -> std::ops::Range<usize> {
    settings::wire_span(settings::find(id).expect("catalogued setting").1)
}

/// Payload offset of HDR Brightness; after an HDR Brightness write the device mirrors it onto
/// [`HDR_BRIGHTNESS_MIRROR`] (not after other writes: device evidence 2026-11-28, a DisplayHDR
/// write left 72 at 80 with 180 at 100; no evidence under EOTF Boost).
const HDR_BRIGHTNESS_OFFSET: usize = 180;
const HDR_BRIGHTNESS_MIRROR: usize = 72;

/// Under EOTF Boost the status can disable HDR Brightness (115) while the OSD still adjusts it and the
/// device reports it at 180 (operator evidence 2026-11-28): take that value, so the snapshot and a plan's
/// `from` show the device's. Availability stays as reported; only an HDR Brightness write enables the field.
fn load(values: &Payload, status: &Payload) -> Result<(Profile, ModeList), CodecError> {
    let (mut p, modes) = load_state(values, status)?;
    if !p.enabled(IMAGE_HDRBRIGHTNESS) && p.enabled(IMAGE_DISPLAY_HDR) && p.value(IMAGE_DISPLAY_HDR) == 2 {
        let v = codec::undef(values[HDR_BRIGHTNESS_OFFSET]);
        let domain = settings::find("hdr_brightness").expect("catalogued setting").0.domain;
        if values[HDR_BRIGHTNESS_OFFSET] != 0xFF && domain.contains(v) {
            p.set_value(IMAGE_HDRBRIGHTNESS, v);
        }
    }
    Ok((p, modes))
}

#[allow(clippy::too_many_arguments)]
fn finish(
    id: &'static str,
    value: i32,
    change: Change,
    values: &Payload,
    payload: Payload,
    effects: Vec<Effect>,
    wire_changes: Vec<ByteChange>,
    mirrored: bool,
) -> ExecutablePlan {
    let mut expected_values = *values;
    for ch in &wire_changes {
        expected_values[ch.offset] = ch.to;
    }
    if mirrored {
        expected_values[HDR_BRIGHTNESS_MIRROR] = payload[HDR_BRIGHTNESS_OFFSET];
    }
    ExecutablePlan::combined(
        crate::PlanPreview {
            model: MODEL,
            id,
            value,
            change,
            effects,
            wire_changes,
            fingerprint: None,
            from_mode: None,
            steps: Vec::new(),
        },
        values,
        payload.to_vec(),
        expected_values.to_vec(),
        if mirrored { vec![HDR_BRIGHTNESS_MIRROR] } else { Vec::new() },
    )
}

/// ExecutablePlan a single high-level change. `confirm_side_effects` must be true for
/// [`Risk::SideEffects`] settings or for any change that alters another setting.
pub(crate) fn plan_set(
    values: &Payload,
    status: &Payload,
    ctx: Context,
    id: &str,
    value: i32,
    confirm_side_effects: bool,
) -> Result<ExecutablePlan, Refusal> {
    let (s, target) = settings::find(id).ok_or_else(|| Refusal::UnknownSetting { id: id.to_string() })?;
    if s.risk == Risk::Blocked {
        return Err(Refusal::Blocked { id: s.id, reason: s.notes });
    }
    if !s.domain.contains(value) {
        return Err(Refusal::OutOfDomain { id: s.id, value });
    }
    let hdr = hdr_state(status, ctx)?;
    let (before, mut modes) = load(values, status)?;
    if hdr && (settings::refused_in_hdr(s.id) || (CUSTOM_RGB.contains(&s.id) && custom_rgb_off(&before))) {
        return Err(Refusal::NotAvailableInHdr { id: s.id });
    }
    if !setting_available(s.id, target, &before) {
        return Err(Refusal::NotAvailable { id: s.id });
    }
    if s.id == "screen_size" {
        if hdr && matches!(value, 7 | 8) {
            return Err(Refusal::NotAvailableInHdr { id: s.id });
        }
        if !settings::screen_size_option_available(&before, value) {
            return Err(Refusal::NotAvailable { id: s.id });
        }
    }
    let mut p = before.clone();

    // Exactly what a UI handler does before PageCtrlViewModel.LongCommand.
    match target {
        Target::Cmd(c) => {
            p.set_value(c, value);
            super::behavior::update_behavior(&mut p, &mut modes, Profile::command_type(c), value);
        }
        Target::Num(n) => p.set_num(n, value),
    }
    if hdr {
        codec::hdr_disables(&mut p);
    }
    if s.id == "hdr_brightness" && p.value(IMAGE_DISPLAY_HDR) == 2 {
        p.set_enabled(IMAGE_HDRBRIGHTNESS, true);
    }
    let payload = codec::build_values(&p)?;
    refuse_two_step(&p, values, status, hdr)?;
    let wire_changes = review(values, &payload, false)?;
    let mirrored =
        hdr && s.id == "hdr_brightness" && p.value(IMAGE_DISPLAY_HDR) != 2 && payload[HDR_BRIGHTNESS_OFFSET] != 0xFF;

    let fx = effects(values, &before, &p, &wire_changes, s.id);
    if (s.risk == Risk::SideEffects || !fx.is_empty()) && !confirm_side_effects {
        return Err(Refusal::NeedsConfirmation {
            id: s.id,
            effects: fx,
            change: None,
            from_mode: None,
            fingerprint: None,
        });
    }
    let change = Change::Setting { id: s.id, from: read_setting(target, &before), to: value };
    Ok(finish(s.id, value, change, values, payload, fx, wire_changes, mirrored))
}

/// Domain check of the mode-scoped settings a switch applies (the others keep the device's
/// values, which are not the switch's to judge).
fn check_domains(availability: &Profile, values: &Profile) -> Result<(), Refusal> {
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        if s.risk == Risk::Blocked || !settings::MODE_SCOPED.contains(&s.id) || !field_wire_enabled(t, availability) {
            continue;
        }
        let v = read_setting(t, values);
        if !s.domain.contains(v) {
            return Err(Refusal::OutOfDomain { id: s.id, value: v });
        }
    }
    Ok(())
}

fn preserve_inactive_children(cur: &Profile, p: &mut Profile) {
    loop {
        let mut changed = false;
        for (s, &t) in SETTINGS.iter().zip(TARGETS) {
            if s.risk == Risk::Blocked || settings::parent_gates(s.id).is_empty() || parent_active(s.id, p) {
                continue;
            }
            let cur_v = read_setting(t, cur);
            if read_setting(t, p) != cur_v {
                match t {
                    Target::Cmd(c) => p.set_value(c, cur_v),
                    Target::Num(n) => p.set_num(n, cur_v),
                }
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

/// A switch leaves every global setting the interlocks don't change exactly as the device has it,
/// byte for byte: re-encoding a decoded value can differ from the raw byte (a 60 s timer, 0x6c,
/// decodes clamped to 59 and would go out as 0x6b), so those bytes are copied from `values`.
fn keep_raw_globals(values: &Payload, cur: &Profile, p: &Profile, payload: &mut Payload) {
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        if settings::MODE_SCOPED.contains(&s.id) {
            continue;
        }
        let unchanged =
            read_setting(t, cur) == read_setting(t, p) && field_wire_enabled(t, cur) == field_wire_enabled(t, p);
        if unchanged {
            for i in settings::wire_span(t) {
                if payload[i] != 0xFF {
                    payload[i] = values[i];
                }
            }
        }
    }
}

/// ExecutablePlan a picture-mode switch that also restores the stored profile of the target mode.
///
/// The result starts from the device's current state. From `target` it takes only the values of
/// the mode-scoped settings ([`settings::MODE_SCOPED`], the picture settings each mode keeps;
/// operator rule 2026-11-28) plus the mode byte: global settings (crosshair, OLED care,
/// Adaptive-Sync, audio, ...) keep the device's values whatever the stored profile holds.
/// Availability (`enabled`) stays as the device reports it, so fields the device currently
/// disables are still sent as 0xFF, exactly like [`plan_set`] refuses them; a field the stored
/// copy holds as disabled (unobserved) keeps the device's value. Global settings the interlocks
/// leave alone keep the device's raw bytes. The interlocks then
/// run as the application runs them on a mode change; their genuine side effects are listed as
/// effects. Parent-gated children whose parent predicate is inactive in the result keep the
/// device's value. Besides those bytes, only [`MODE_OFFSET`] may change.
/// While HDR is on, the four modes GI refuses there are [`Refusal::ModeNotAvailableInHdr`] and the
/// HDR-path disables apply, so only the still-available picture settings change.
/// In SDR every mode is switchable when the device's availability report allows it.
/// AI Brightness Level stays byte-for-byte live in the payload, but the device may reset it
/// when a color-space mode disables AI Brightness; [`verify`] ignores that unchanged byte then.
/// Always requires `confirm_side_effects`, since a mode switch changes other settings.
pub(crate) fn plan_switch_mode(
    values: &Payload,
    status: &Payload,
    ctx: Context,
    target: &Profile,
    confirm_side_effects: bool,
) -> Result<ExecutablePlan, Refusal> {
    let hdr = hdr_state(status, ctx)?;
    let (cur, mut modes) = load_state(values, status)?;
    if hdr && !target.mode.allowed_while_hdr() {
        return Err(Refusal::ModeNotAvailableInHdr { mode: target.mode.key() });
    }
    if !modes.get(target.mode) {
        return Err(Refusal::ModeUnavailable { mode: target.mode.key() });
    }
    check_domains(&cur, target)?;

    let mut p = cur.clone();
    p.mode = target.mode;
    p.set_value(CUR_MODE, target.mode.index());
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        if s.risk == Risk::Blocked || !settings::MODE_SCOPED.contains(&s.id) || (hdr && CUSTOM_RGB.contains(&s.id)) {
            continue;
        }
        match t {
            // A field the stored copy holds as disabled was not observed when it was captured
            // (its decoded value can be a default, e.g. Brightness 80 under AI Brightness while
            // the monitor keeps 70): it keeps the device's value. Gaming Intelligence exports
            // mark exactly the fields their own mode disables this way.
            Target::Cmd(c) if target.enabled(c) => p.set_value(c, target.value(c)),
            Target::Cmd(_) => {}
            Target::Num(n) => p.set_num(n, target.num(n)),
        }
    }
    super::behavior::update_all_behavior(&mut p, &mut modes);
    // update_all_behavior replays every setting's interlock (e.g. 24.5"/27"/16:10 turning
    // Adaptive-Sync off); a switch may only change mode-scoped values, so the rest keep the device's.
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        if s.id != "mode" && !settings::MODE_SCOPED.contains(&s.id) {
            match t {
                Target::Cmd(c) => p.set_value(c, cur.value(c)),
                Target::Num(n) => p.set_num(n, cur.num(n)),
            }
        }
    }
    super::behavior::update_behavior(&mut p, &mut modes, Profile::command_type(CUR_MODE), target.mode.index());
    // pip_switch(0)/pbp_switch(0)/dsc(1) enable DisplayHDR unconditionally; keep status[26]
    // authoritative so SDR-disabled DisplayHDR remains 0xFF like load_state.
    if !codec::status_item_enabled(status[26]) {
        p.set_enabled(IMAGE_DISPLAY_HDR, false);
    }
    if hdr {
        codec::hdr_disables(&mut p);
    }
    // A mode-scoped field the result disables is sent as 0xFF (not applied): keep the device's
    // value for it, so the effects list only what is actually sent.
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        if settings::MODE_SCOPED.contains(&s.id) && !field_wire_enabled(t, &p) {
            match t {
                Target::Cmd(c) => p.set_value(c, cur.value(c)),
                Target::Num(n) => p.set_num(n, cur.num(n)),
            }
        }
    }
    check_domains(&p, &p)?;
    preserve_inactive_children(&cur, &mut p);
    let mut payload = codec::build_values(&p)?;
    keep_raw_globals(values, &cur, &p, &mut payload);
    // If neither the stored copy nor the source mode observed a field, `cur` only holds a
    // decoder default (e.g. sRGB Contrast 80 over a live byte of 0x76). Re-enabling it must
    // preserve the raw device bytes, not encode that default as an unrequested write.
    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        if let Target::Cmd(c) = t
            && settings::MODE_SCOPED.contains(&s.id)
            && !target.enabled(c)
            && !field_wire_enabled(t, &cur)
            && field_wire_enabled(t, &p)
        {
            for i in settings::wire_span(t) {
                if payload[i] != 0xFF {
                    payload[i] = values[i];
                }
            }
        }
    }
    if hdr {
        for id in CUSTOM_RGB {
            for i in span_of(id) {
                if payload[i] != 0xFF {
                    payload[i] = values[i];
                }
            }
        }
    }
    refuse_two_step(&p, values, status, hdr)?;
    let wire_changes = review(values, &payload, true)?;

    let fx = effects(values, &cur, &p, &wire_changes, "mode");
    if !confirm_side_effects {
        return Err(Refusal::NeedsConfirmation {
            id: "mode",
            effects: fx,
            change: None,
            from_mode: None,
            fingerprint: None,
        });
    }
    let change = Change::Mode { from: cur.mode.key(), to: target.mode.key() };
    Ok(finish("mode", target.mode.index(), change, values, payload, fx, wire_changes, false))
}

/// Verify the device's post-write values report against the plan.
/// Returns offsets whose value differs from what we expected.
pub fn verify(plan: &ExecutablePlan, after: &[u8]) -> Vec<usize> {
    // 2026-11-29 gi-srgb capture: call 14 sent Level (30) as 0x30; call 56 sent 0x76,
    // which the device ignored. We preserve the live global byte rather than copying GI's
    // reset into the write. On the color-mode path that disables AI Brightness (29), its
    // unchanged level is not under our control. A reviewed explicit change must still verify.
    // No wire change at 30 means its non-0xFF payload byte equals the starting device byte.
    let ignore_ai_level = matches!(&plan.change, Change::Mode { to: "srgb" | "adobe_rgb" | "display_p3", .. })
        && plan.payload()[29] == 0xFF
        && !plan.wire_changes.iter().any(|ch| ch.offset == 30);
    (6..codec::VALUES_CR)
        .filter(|&i| !(9..=11).contains(&i))
        .filter(|&i| (plan.payload()[i] != 0xFF || plan.verify_mirrored().contains(&i)) && !is_reserved(i))
        .filter(|&i| i != 30 || !ignore_ai_level)
        .filter(|&i| after.get(i) != plan.expected_values().get(i))
        .collect()
}

fn is_reserved(i: usize) -> bool {
    i == 39 || (161..=173).contains(&i) || i == 175 || (181..=192).contains(&i) || (194..=196).contains(&i)
}

pub fn snapshot(values: &Payload, status: &Payload) -> Result<Vec<SettingView>, CodecError> {
    Ok(read_snapshot(values, status)?.settings)
}

pub(crate) fn read_snapshot(values: &Payload, status: &Payload) -> Result<crate::model::Snapshot, CodecError> {
    let (p, modes) = load(values, status)?;
    let settings = SETTINGS
        .iter()
        .zip(TARGETS)
        .map(|(s, &t)| {
            let v = read_setting(t, &p);
            let hdr_blocked = CUSTOM_RGB.contains(&s.id) && custom_rgb_off(&p) && hdr_from_status(status) == Some(true);
            let available = setting_available(s.id, t, &p) && !hdr_blocked;
            SettingView {
                id: s.id,
                label: s.label,
                group: s.group,
                value: v,
                ui_value: v + s.ui_offset,
                available,
                writable: available && s.risk != Risk::Blocked,
                risk: s.risk,
                // GI UpdateUI_DisplayHDR also names custom curves. Keep them out of SETTINGS.
                domain: match (s.id, v) {
                    ("display_hdr", 3 | 4) => crate::catalog::Domain::Enum {
                        options: &[
                            (0, "True Black 500"),
                            (1, "Peak 1000 nits"),
                            (2, "EOTF Boost"),
                            (3, "Cust. (True Black 500)"),
                            (4, "Cust. (Peak 1000)"),
                        ],
                    },
                    _ => s.domain,
                },
                notes: s.notes,
            }
        })
        .collect();
    Ok(crate::models::combined::snapshot(&p, &modes, settings))
}

/// Cross-check from the availability report: in every captured HDR-on sample the
/// DisplayHDR (26) and HDR Brightness (115) items become available, and never otherwise.
/// Used only as a second opinion next to the dedicated HDR read (CommandType 83). Only the
/// encodings seen in captures are known; any other byte makes the state `None`.
pub fn hdr_from_status(status: &Payload) -> Option<bool> {
    let known = |b: u8| match b {
        b'0' => Some(false),
        b'1' => Some(true),
        _ => None,
    };
    let (display_hdr, hdr_brightness) = (known(status[26])?, known(status[115])?);
    Some(display_hdr || hdr_brightness)
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn uncatalogued_changes_are_refused_and_only_switches_may_change_the_mode() {
        let values = [0; codec::PAYLOAD_LEN];
        let mut payload = values;
        payload[39] = 1; // Reserved, not covered by any catalog entry.
        for allow_mode_byte in [false, true] {
            assert_eq!(
                review(&values, &payload, allow_mode_byte).unwrap_err(),
                Refusal::Codec { message: "uncatalogued payload offset 39 would change".into() }
            );
        }
        payload[39] = 0;
        payload[MODE_OFFSET] = 1;
        assert_eq!(
            review(&values, &payload, false).unwrap_err(),
            Refusal::ProtectedFieldTouched { offset: MODE_OFFSET, name: "picture_mode" }
        );
        let changes = review(&values, &payload, true).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].offset, MODE_OFFSET);
    }
}
