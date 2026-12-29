//! Safety properties of the write planner, checked on real captured device states.

use moncontrol_protocol::catalog::{Domain, Risk};
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::plan::{PROTECTED_OFFSETS, snapshot, verify};
use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{Payload, settings::SETTINGS};
use moncontrol_protocol::plan::{Context, Refusal};
use std::path::PathBuf;

fn research() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../research")
}

fn report(name: &str) -> Payload {
    let text = std::fs::read_to_string(research().join("snapshots").join(name)).unwrap();
    parse_report(&text).expect("257-byte RX report")
}

fn parse_report(text: &str) -> Option<Payload> {
    let rx = text.lines().rfind(|l| l.starts_with("RX="))?;
    let bytes = rx[3..].split('-').map(|h| u8::from_str_radix(h, 16)).collect::<Result<Vec<_>, _>>().ok()?;
    (bytes.len() == 257).then(|| bytes[1..].try_into().unwrap())
}

fn pair(base: &str) -> (Payload, Payload) {
    (report(&format!("{base}-values.txt")), report(&format!("{base}-status.txt")))
}

fn mode_capture(name: &str) -> (Payload, Payload) {
    let path = research().join("captures/gi-capture-2026-11-29/modes").join(format!("{name}.json"));
    let json: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let decode = |key: &str| -> Payload {
        let hex = json[key].as_str().unwrap();
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect::<Vec<_>>()
            .try_into()
            .expect("256-byte captured report")
    };
    (decode("values"), decode("status"))
}

const SDR: Context = Context { hdr_active: Some(false) };

/// The payload bytes of catalogued setting `id`.
fn span_of(id: &str) -> std::ops::Range<usize> {
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::settings::{find, wire_span};
    wire_span(find(id).unwrap().1)
}

/// A mode switch keeps a global setting as the device has it: its bytes are not written.
fn untouched(plan: &moncontrol_protocol::ExecutablePlan, id: &str) -> bool {
    let span = span_of(id);
    plan.wire_changes.iter().all(|c| !span.contains(&c.offset)) && plan.effects.iter().all(|e| e.id != id)
}

fn candidates(d: &Domain) -> Vec<i32> {
    match *d {
        Domain::Bool => vec![0, 1],
        Domain::Range { min, max } => vec![min, (min + max) / 2, max],
        Domain::Enum { options } => options.iter().map(|(v, _)| *v).collect(),
        Domain::Position { max } => vec![0, max / 2, max],
        Domain::Numeric => panic!("no unbounded numbers in the write catalog"),
        Domain::Color => vec![0, 128, 255],
    }
}

#[test]
fn every_planned_write_never_touches_protected_bytes() {
    let mut planned = 0;
    for base in [
        "x24-presence-all-restored",
        "x24-presence-adaptive-dim-on",
        "x24-pip-on",
        "x24-dsc-on",
        "x24-ai-light-sensor-on",
        "x24-screen-size-1610",
    ] {
        let (v, s) = pair(base);
        for st in SETTINGS.iter().filter(|s| s.risk != Risk::Blocked) {
            for val in candidates(&st.domain) {
                match moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                    &v,
                    &s,
                    SDR,
                    st.id,
                    val,
                    moncontrol_protocol::plan::Confirmation::Preview,
                ) {
                    Ok(plan) => {
                        planned += 1;
                        for &(off, name) in PROTECTED_OFFSETS {
                            let sent = plan.payload()[off];
                            assert!(sent == 0xFF || sent == v[off], "{base} {}={val} changes {name}", st.id);
                        }
                        // Verification of a perfect device echo must succeed.
                        assert!(verify(&plan, plan.expected_values()).is_empty());
                    }
                    Err(Refusal::NotAvailable { .. })
                    | Err(Refusal::PreliminaryWriteRequired)
                    | Err(Refusal::ProtectedFieldTouched { .. }) => {}
                    Err(e) => panic!("{base} {}={val}: unexpected refusal {e}", st.id),
                }
            }
        }
    }
    assert!(planned > 500, "only {planned} plans");
}

#[test]
fn safe_settings_change_only_their_own_bytes() {
    let (v, s) = pair("x24-presence-all-restored");
    for st in SETTINGS.iter().filter(|s| s.risk == Risk::Safe) {
        for val in candidates(&st.domain) {
            let Ok(plan) = moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                &v,
                &s,
                SDR,
                st.id,
                val,
                moncontrol_protocol::plan::Confirmation::None,
            ) else {
                continue;
            };
            assert!(plan.effects.is_empty(), "{}={val} has effects {:?}", st.id, plan.effects);
            // Multi-byte fields (positions / colours) span up to 4 consecutive bytes.
            if let Some(first) = plan.wire_changes.first() {
                let last = plan.wire_changes.last().unwrap();
                assert!(last.offset - first.offset < 4, "{}={val} touches {:?}", st.id, plan.wire_changes);
            }
        }
    }
}

#[test]
fn noop_write_is_byte_identical_to_device_for_written_fields() {
    let (v, s) = pair("x24-presence-all-restored");
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(
            &v,
            &s,
            SDR,
            "brightness",
            snapshot(&v, &s).unwrap().iter().find(|x| x.id == "brightness").unwrap().value,
            moncontrol_protocol::plan::Confirmation::None,
        )
        .unwrap();
    assert!(plan.wire_changes.is_empty(), "{:?}", plan.wire_changes);
}

#[test]
fn brightness_write_matches_known_device_behaviour() {
    let (v, s) = pair("x24-presence-all-restored");
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "brightness", 69, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    assert_eq!(plan.wire_changes.len(), 1);
    assert_eq!(plan.wire_changes[0].offset, 72);
    assert_eq!(plan.wire_changes[0].to, 0x30 + 69);
}

#[test]
fn blocked_and_invalid_requests_are_refused() {
    let (v, s) = pair("x24-presence-all-restored");
    for id in ["input_source", "type_c_pd_charge", "kvm_upstream", "pbp", "presence_sensing", "adaptive_dim", "mode"] {
        assert!(
            matches!(
                moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                    &v,
                    &s,
                    SDR,
                    id,
                    1,
                    moncontrol_protocol::plan::Confirmation::Preview
                ),
                Err(Refusal::Blocked { .. })
            ),
            "{id}"
        );
    }
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            SDR,
            "nope",
            1,
            moncontrol_protocol::plan::Confirmation::Preview
        ),
        Err(Refusal::UnknownSetting { .. })
    ));
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            SDR,
            "brightness",
            101,
            moncontrol_protocol::plan::Confirmation::Preview
        ),
        Err(Refusal::OutOfDomain { .. })
    ));
    for value in [3, 4, 6] {
        assert!(
            matches!(
                moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                    &v,
                    &s,
                    SDR,
                    "screen_size",
                    value,
                    moncontrol_protocol::plan::Confirmation::Preview
                ),
                Err(Refusal::OutOfDomain { .. })
            ),
            "{value}"
        );
    }
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            SDR,
            "display_hdr",
            3,
            moncontrol_protocol::plan::Confirmation::Preview
        ),
        Err(Refusal::OutOfDomain { .. })
    ));
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            SDR,
            "gamma",
            -1,
            moncontrol_protocol::plan::Confirmation::Preview
        ),
        Err(Refusal::OutOfDomain { .. })
    ));
}

#[test]
fn hdr_unknown_or_disagreeing_refuses_writes() {
    let (v, s) = pair("x24-presence-all-restored");
    let unknown = Context { hdr_active: None };
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            unknown,
            "brightness",
            50,
            moncontrol_protocol::plan::Confirmation::None
        ),
        Err(Refusal::HdrUnknown)
    ));
    let (hv, hs) = pair("x24-hdr-on");
    // Even if the caller claims SDR, the availability report says HDR: the reads disagree.
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &hv,
            &hs,
            SDR,
            "brightness",
            50,
            moncontrol_protocol::plan::Confirmation::None
        ),
        Err(Refusal::HdrUnknown)
    ));
}

#[test]
fn side_effects_require_confirmation_and_are_reported() {
    let (v, s) = pair("x24-presence-all-restored");
    match moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
        &v,
        &s,
        SDR,
        "mprt",
        1,
        moncontrol_protocol::plan::Confirmation::None,
    ) {
        Err(Refusal::NeedsConfirmation { effects, .. }) => {
            assert!(effects.iter().any(|e| e.id == "adaptive_sync" && e.from == 1 && e.to == 0), "{effects:?}");
        }
        other => panic!("{other:?}"),
    }
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "mprt", 1, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    let offs: Vec<usize> = plan.wire_changes.iter().map(|c| c.offset).collect();
    assert_eq!(offs, vec![34, 40]);
}

#[test]
fn disabled_fields_are_refused_not_silently_dropped() {
    // AI Light Sensor on disables Contrast in the availability report.
    let (v, s) = pair("x24-ai-light-sensor-on");
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            SDR,
            "contrast",
            50,
            moncontrol_protocol::plan::Confirmation::Preview
        ),
        Err(Refusal::NotAvailable { .. })
    ));
}

#[test]
fn verify_detects_device_disagreement() {
    let (v, s) = pair("x24-presence-all-restored");
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "gamma", 4, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    // Device ignored the write: still reports the old values.
    assert_eq!(verify(&plan, &v), vec![88]);
}

#[test]
fn snapshot_exposes_ui_values() {
    let (v, s) = pair("x24-presence-all-restored");
    let snap = snapshot(&v, &s).unwrap();
    let corner = snap.iter().find(|x| x.id == "corner_uniformity").unwrap();
    assert_eq!(corner.ui_value, corner.value + 1);
    assert!(snap.iter().filter(|x| x.group == "blocked").all(|x| !x.writable));
}

fn imported_profiles() -> Vec<moncontrol_protocol::profiles::ModeProfile> {
    let text = std::fs::read_to_string(research().join("backup/current_config.txt")).unwrap();
    moncontrol_protocol::profiles::import_gi_export(&text).unwrap().into_iter().map(|i| i.profile).collect()
}

#[test]
fn sdr_switches_to_srgb_adobe_rgb_display_p3_and_black_white() {
    use moncontrol_protocol::model::ModelId;
    const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
    let profiles = imported_profiles();
    for base in ["x24-presence-all-restored", "x24-ai-light-sensor-on"] {
        let (v, s) = pair(base);
        for (key, byte) in [("srgb", 0x38), ("adobe_rgb", 0x39), ("display_p3", 0x3a), ("black_white", 0x37)] {
            let target = profiles.iter().find(|p| p.mode == key).unwrap();
            if base == "x24-ai-light-sensor-on" && key != "black_white" {
                assert_eq!(
                    MODEL
                        .plan_switch_mode_with(&v, &s, SDR, target, moncontrol_protocol::plan::Confirmation::Preview)
                        .unwrap_err(),
                    Refusal::ModeUnavailable { mode: target.mode }
                );
                continue;
            }
            let plan = MODEL
                .plan_switch_mode_with(&v, &s, SDR, target, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap();
            assert_eq!(plan.payload()[71], byte, "{base} {key}");
            assert!(MODEL.verify(&plan, plan.expected_values()).is_empty());
            assert!(matches!(
                MODEL.plan_switch_mode_with(&v, &s, SDR, target, moncontrol_protocol::plan::Confirmation::None),
                Err(Refusal::NeedsConfirmation { id: "mode", .. })
            ));
        }
    }
}

#[test]
fn capture_2026_11_29_sdr_mode_switches() {
    use moncontrol_protocol::model::ModelId;
    const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
    // Like the snapshot and GI-export tests in this file, this requires the research fixture
    // bundle. Missing/malformed captures must fail, never silently skip the regression.
    for (base, mode) in [
        ("gi-srgb", "srgb"),
        ("gi-adobe-rgb", "adobe_rgb"),
        ("gi-display-p3", "display_p3"),
        ("black-white", "black_white"),
        ("osd-srgb", "srgb"),
    ] {
        let (v, s) = mode_capture(&format!("{base}-before"));
        let (after, status) = mode_capture(&format!("{base}-after"));
        let target = MODEL.capture_profile(&after, &status).unwrap();
        assert_eq!(target.mode, mode);
        let plan = MODEL
            .plan_switch_mode_with(&v, &s, SDR, &target, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap();
        if base == "gi-srgb" {
            // AI Brightness was Off. GI call 14 sent Level=0x30 entering sRGB; call 56
            // sent 0x76 returning to User, which the device ignored (staying at 0x30).
            // Our payload preserves the live global byte, but the real read-back must pass.
            assert_eq!((v[29], v[30], after[30]), (b'0', 0x76, b'0'));
            assert_eq!(plan.payload()[29], 0xff);
            assert_eq!(plan.payload()[30], v[30]);
            assert_eq!(plan.expected_values()[30], v[30]);
            assert!(untouched(&plan, "ai_brightness_custom"));
        }
        assert!(MODEL.verify(&plan, &after).is_empty(), "{base}: {:?}", MODEL.verify(&plan, &after));
        let (restored, restored_status) = mode_capture(&format!("{base}-restored"));
        let back = MODEL.capture_profile(&restored, &restored_status).unwrap();
        let plan = MODEL
            .plan_switch_mode_with(&after, &status, SDR, &back, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap();
        assert!(MODEL.verify(&plan, &restored).is_empty(), "{base} return: {:?}", MODEL.verify(&plan, &restored));
    }
}

#[test]
fn synthetic_ai_brightness_mode_switches_skip_only_the_unchanged_disabled_level() {
    use moncontrol_protocol::model::ModelId;
    use moncontrol_protocol::plan::{ByteChange, Effect};
    const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
    // Synthetic Auto/Custom starting states, NOT captured in the 2026-11-29 session
    // (that session started with AI Brightness Off). Exercise all three color-mode paths.
    let profiles = imported_profiles();
    let (v, s) = pair("x24-presence-all-restored");
    for ai in [1, 2] {
        let mut live = v;
        live[29] = b'0' + ai;
        live[30] = 0x76;
        for key in ["srgb", "adobe_rgb", "display_p3"] {
            let target = profiles.iter().find(|p| p.mode == key).unwrap();
            let plan = MODEL
                .plan_switch_mode_with(&live, &s, SDR, target, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap();
            assert!(
                plan.effects.contains(&Effect { id: "ai_brightness", from: ai.into(), to: 0 }),
                "{key}: {:?}",
                plan.effects
            );
            assert_eq!(plan.payload()[29], 0xff, "GI disables AI Brightness on this path");
            assert_eq!(plan.payload()[30], live[30], "never send a global Level reset");
            assert_eq!(plan.expected_values()[30], live[30], "keep expected values usable by fake/demo backends");
            assert!(untouched(&plan, "ai_brightness_custom"));
            let fingerprint = MODEL.plan_fingerprint(&live, &plan);
            let mut after = plan.expected_values().to_vec();
            after[29] = b'0'; // Device turns it off; verification ignores this disabled field.
            after[30] = b'0'; // Synthetic read-back: device resets the unchanged level.
            assert!(MODEL.verify(&plan, &after).is_empty());
            after[30] = live[30]; // Retaining it is also a valid outcome.
            assert!(MODEL.verify(&plan, &after).is_empty());
            after[71] = live[71];
            assert_eq!(MODEL.verify(&plan, &after), vec![71], "the mode itself still verifies");
            after[71] = plan.expected_values()[71];
            assert_eq!(
                MODEL.plan_fingerprint(&live, &plan),
                fingerprint,
                "verification must not change the reviewed plan"
            );

            // An explicitly changed level must still verify, even on this disabled-AI path.
            // This fabricated plan only tests the verifier; no transport is involved.
            let mut explicit = plan.preview().clone();
            explicit.wire_changes.push(ByteChange { offset: 30, from: live[30], to: b'0' });
            // The verifier case lives in the planner unit tests, where packet construction is private.
            assert_ne!(MODEL.plan_fingerprint(&live, &explicit), fingerprint);

            after[30] = b'0';
            let back = MODEL.capture_profile(&live, &s).unwrap();
            let return_plan = MODEL
                .plan_switch_mode_with(&after, &s, SDR, &back, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap();
            assert!(untouched(&return_plan, "ai_brightness"), "return must not restore global AI Brightness");
            assert_eq!(return_plan.payload()[30], after[30]);
            assert_eq!(return_plan.expected_values()[29], b'0');
            assert!(MODEL.verify(&return_plan, return_plan.expected_values()).is_empty());
            let mut wrong_level = return_plan.expected_values().to_vec();
            wrong_level[30] = live[30];
            assert_eq!(MODEL.verify(&return_plan, &wrong_level), vec![30], "User still verifies its enabled level");
        }
    }
}

#[test]
fn every_non_reserved_payload_offset_is_catalogued_or_protected() {
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{
        Mode, Profile,
        codec::{VALUES_CR, build_values},
        fields::{CMD_FIELDS, Cmd},
        settings::{TARGETS, wire_span},
    };

    let mut p = Profile::new(Mode::User);
    for i in 0..CMD_FIELDS.len() {
        p.set_enabled(Cmd(i as u16), true);
    }
    let payload = build_values(&p).unwrap();
    for (offset, byte) in payload.iter().enumerate().take(VALUES_CR).skip(6) {
        if *byte != 0xFF && !(9..=11).contains(&offset) {
            assert!(
                TARGETS.iter().any(|&t| wire_span(t).contains(&offset))
                    || PROTECTED_OFFSETS.iter().any(|&(o, _)| o == offset),
                "uncatalogued and unprotected payload offset {offset}"
            );
        }
    }
    for (st, &target) in SETTINGS.iter().zip(TARGETS).filter(|(st, _)| st.risk != Risk::Blocked) {
        for &(offset, name) in PROTECTED_OFFSETS {
            assert!(!wire_span(target).contains(&offset), "writable {} overlaps protected {name} at {offset}", st.id);
        }
    }
}

#[test]
fn every_changed_byte_is_requested_setting_or_named_effect() {
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{
        load_state,
        plan::{MODE_OFFSET, hdr_from_status},
    };
    use moncontrol_protocol::model::ModelId;
    use moncontrol_protocol::plan::Effect;
    const MODEL: ModelId = ModelId::Mpg322urQdOledX24;

    // Like the named fixtures above, these require the offline research fixture bundle.
    // Discover paired long reports only; short/malformed captures aren't planner inputs.
    let dir = research().join("snapshots");
    let mut states = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("research snapshots").map(Result::unwrap) {
        let name = entry.file_name();
        let Some(base) = name.to_str().and_then(|n| n.strip_suffix("-values.txt")) else { continue };
        let status = dir.join(format!("{base}-status.txt"));
        if !status.is_file() {
            continue;
        }
        let v = parse_report(&std::fs::read_to_string(entry.path()).unwrap());
        let s = parse_report(&std::fs::read_to_string(status).unwrap());
        if let (Some(v), Some(s)) = (v, s)
            && load_state(&v, &s).is_ok()
        {
            states.push((base.to_owned(), v, s));
        }
    }
    states.sort_by(|a, b| a.0.cmp(&b.0));
    let (mut clamped, s) = pair("x24-presence-all-restored");
    clamped[45] = 0x6c;
    states.push(("clamped timer".into(), clamped, s));
    let (mut v, mut s) = pair("x24-presence-all-restored");
    v[29] = b'2';
    v[72] = 0x30 + 70;
    s[53] = b'0';
    states.push(("re-enabled brightness".into(), v, s));

    let mut planned = 0;
    let mut adaptive_dim_effect = false;
    for (base, v, s) in &states {
        let ctx = Context { hdr_active: hdr_from_status(s) };
        for st in SETTINGS.iter().filter(|st| st.risk != Risk::Blocked) {
            for val in candidates(&st.domain) {
                let Ok(plan) = moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                    v,
                    s,
                    ctx,
                    st.id,
                    val,
                    moncontrol_protocol::plan::Confirmation::Preview,
                ) else {
                    continue;
                };
                planned += 1;
                adaptive_dim_effect |= plan.effects.contains(&Effect { id: "adaptive_dim", from: 1, to: 0 });
                for ch in &plan.wire_changes {
                    if span_of(st.id).contains(&ch.offset) {
                        continue;
                    }
                    assert!(
                        plan.effects.iter().any(|e| span_of(e.id).contains(&ch.offset)),
                        "{base} {}={val}: unnamed byte {ch:?}, effects {:?}",
                        st.id,
                        plan.effects
                    );
                    match moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                        v,
                        s,
                        ctx,
                        st.id,
                        val,
                        moncontrol_protocol::plan::Confirmation::None,
                    ) {
                        Err(Refusal::NeedsConfirmation { effects, .. }) => assert!(
                            effects.iter().any(|e| span_of(e.id).contains(&ch.offset)),
                            "{base} {}={val}: unconfirmed effects omit {ch:?}",
                            st.id
                        ),
                        other => panic!("{base} {}={val}: unconfirmed side effect: {other:?}", st.id),
                    }
                }
                assert!(verify(&plan, plan.expected_values()).is_empty(), "{base} {}={val}", st.id);
            }
        }
    }
    assert!(planned > 1_000, "only {planned} plans across {} fixtures", states.len());
    assert!(adaptive_dim_effect, "no Adaptive Dim effect exercised");

    let mut switch_states: Vec<_> = [
        "x24-presence-adaptive-dim-on",
        "x24-presence-all-restored",
        "x24-hdr-on",
        "x24-ai-light-sensor-on",
        "x24-pip-on",
        "x24-dsc-on",
    ]
    .map(|base| {
        let (v, s) = pair(base);
        (base, v, s)
    })
    .into();
    let (mut v, s) = pair("x24-presence-adaptive-dim-on");
    v[29] = b'1';
    switch_states.push(("Adaptive Dim and AI Brightness both on", v, s));
    let profiles = imported_profiles();
    let mut switched = 0;
    for (base, v, s) in switch_states {
        let ctx = Context { hdr_active: hdr_from_status(&s) };
        for target in &profiles {
            match MODEL.plan_switch_mode_with(&v, &s, ctx, target, moncontrol_protocol::plan::Confirmation::Preview) {
                Ok(plan) => {
                    switched += 1;
                    for ch in &plan.wire_changes {
                        assert!(
                            ch.offset == MODE_OFFSET || plan.effects.iter().any(|e| span_of(e.id).contains(&ch.offset)),
                            "{base} -> {}: unnamed byte {ch:?}, effects {:?}",
                            target.mode,
                            plan.effects
                        );
                    }
                    assert!(verify(&plan, plan.expected_values()).is_empty());
                }
                Err(
                    Refusal::ModeUnavailable { .. }
                    | Refusal::ModeNotAvailableInHdr { .. }
                    | Refusal::PreliminaryWriteRequired
                    | Refusal::ProtectedFieldTouched { .. },
                ) => {}
                Err(e) => panic!("{base} -> {}: {e}", target.mode),
            }
        }
    }
    assert!(switched > 20, "only {switched} switches");
    println!("{planned} setting plans across {} states; {switched} mode switches", states.len());
}

#[test]
fn ai_brightness_clearing_adaptive_dim_is_reported_and_confirmed() {
    use moncontrol_protocol::model::ModelId;
    use moncontrol_protocol::plan::{Change, Confirmation, Effect, Reviewed};
    const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
    let (v, s) = pair("x24-presence-adaptive-dim-on");
    let snap = snapshot(&v, &s).unwrap();
    let dim = snap.iter().find(|st| st.id == "adaptive_dim").unwrap();
    assert_eq!(dim.value, 1);
    assert!(dim.available && !dim.writable);
    assert_eq!(dim.risk, Risk::Blocked);
    for value in [0, 1] {
        assert!(matches!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                &v,
                &s,
                SDR,
                "adaptive_dim",
                value,
                moncontrol_protocol::plan::Confirmation::Preview
            ),
            Err(Refusal::Blocked { id: "adaptive_dim", .. })
        ));
    }
    let expected_effects = vec![Effect { id: "adaptive_dim", from: 1, to: 0 }];
    for value in [1, 2] {
        // The low-level planner carries the effects; plan_set_with enriches the refusal with
        // the requested change, starting mode and review fingerprint at the model boundary.
        assert!(
            matches!(moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(&v, &s, SDR, "ai_brightness", value, moncontrol_protocol::plan::Confirmation::None),
            Err(Refusal::NeedsConfirmation { effects, .. }) if effects == expected_effects)
        );
        let change = Change::Setting { id: "ai_brightness", from: 0, to: value };
        let fp = match MODEL.plan_set_with(&v, &s, SDR, "ai_brightness", value, Confirmation::None) {
            Err(Refusal::NeedsConfirmation {
                id: "ai_brightness",
                effects,
                change: Some(got),
                from_mode: Some("user"),
                fingerprint: Some(fp),
            }) => {
                assert_eq!(effects, expected_effects);
                assert_eq!(got, change);
                fp
            }
            other => panic!("{other:?}"),
        };
        let reviewed = Confirmation::Reviewed(Reviewed { fingerprint: fp, from_mode: Some("user") });
        let plan = MODEL.plan_set_with(&v, &s, SDR, "ai_brightness", value, reviewed).unwrap();
        assert_eq!(plan.effects, expected_effects);
        let changes: Vec<_> = plan.wire_changes.iter().map(|ch| (ch.offset, ch.from, ch.to)).collect();
        assert_eq!(changes, vec![(28, b'1', b'0'), (29, b'0', b'0' + value as u8)]);
        assert!(verify(&plan, plan.expected_values()).is_empty());
        assert_eq!(verify(&plan, &v), vec![28, 29]);
        let mut changed = v;
        changed[28] = b'0';
        match MODEL.plan_set_with(&changed, &s, SDR, "ai_brightness", value, reviewed) {
            Err(Refusal::PlanChanged { effects, fingerprint, change: got, from_mode: "user", .. }) => {
                assert!(effects.is_empty());
                assert_ne!(fingerprint, fp);
                assert_eq!(got, change);
            }
            other => panic!("{other:?}"),
        }
    }
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    let switch =
        MODEL.plan_switch_mode_with(&v, &s, SDR, &fps, moncontrol_protocol::plan::Confirmation::Preview).unwrap();
    assert_eq!(switch.payload()[28], b'1');
    assert!(untouched(&switch, "adaptive_dim"));

    let (mut v, s) = pair("x24-presence-all-restored");
    v[28] = b'1'; // Stale cached value while the status disables Adaptive Dim.
    assert_eq!(s[19], b'0');
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "ai_brightness", 1, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.payload()[28], 0xFF);
    assert!(untouched(&plan, "adaptive_dim"));

    v[28] = b'0';
    v[93] = 0;
    let mut refused = 0;
    for st in SETTINGS.iter().filter(|st| st.risk != Risk::Blocked) {
        for value in candidates(&st.domain) {
            match moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                &v,
                &s,
                SDR,
                st.id,
                value,
                moncontrol_protocol::plan::Confirmation::Preview,
            ) {
                Err(Refusal::ProtectedFieldTouched { offset: 93, name: "pip_source" }) => refused += 1,
                Err(Refusal::NotAvailable { .. } | Refusal::PreliminaryWriteRequired) => {}
                other => panic!("{}={value} bypassed pip_source protection: {other:?}", st.id),
            }
        }
    }
    assert!(refused > 100, "only {refused} protected writes exercised");
}

#[test]
fn mode_switch_only_touches_catalogued_bytes_and_mode() {
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{Mode, load_state, plan::MODE_OFFSET};
    use moncontrol_protocol::model::ModelId;
    use std::collections::BTreeSet;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

    let (v, s) = pair("x24-presence-all-restored");
    // Every byte some single catalogued, non-blocked write may change, plus the mode byte.
    let mut allowed: BTreeSet<usize> = BTreeSet::from([MODE_OFFSET]);
    for st in SETTINGS.iter().filter(|s| s.risk != Risk::Blocked) {
        for val in candidates(&st.domain) {
            if let Ok(plan) = moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
                &v,
                &s,
                SDR,
                st.id,
                val,
                moncontrol_protocol::plan::Confirmation::Preview,
            ) {
                allowed.extend(plan.wire_changes.iter().map(|c| c.offset));
            }
        }
    }

    let (_, modes) = load_state(&v, &s).unwrap();
    let mut switched = 0;
    for target in imported_profiles() {
        let mode = Mode::from_key(target.mode).unwrap();
        if !modes.get(mode) {
            assert!(
                matches!(
                    MPG322UR_QD_OLED_X24.plan_switch_mode_with(
                        &v,
                        &s,
                        SDR,
                        &target,
                        moncontrol_protocol::plan::Confirmation::Preview
                    ),
                    Err(Refusal::ModeUnavailable { .. })
                ),
                "{}",
                target.mode
            );
            continue;
        }
        match MPG322UR_QD_OLED_X24.plan_switch_mode_with(
            &v,
            &s,
            SDR,
            &target,
            moncontrol_protocol::plan::Confirmation::Preview,
        ) {
            Ok(plan) => {
                switched += 1;
                assert_eq!(plan.payload()[MODE_OFFSET], 0x30 + mode.index() as u8, "{}", target.mode);
                for ch in &plan.wire_changes {
                    assert!(
                        ch.offset == MODE_OFFSET || PROTECTED_OFFSETS.iter().all(|(o, _)| *o != ch.offset),
                        "{} touches protected offset {}",
                        target.mode,
                        ch.offset
                    );
                    assert!(allowed.contains(&ch.offset), "{} touches uncatalogued offset {}", target.mode, ch.offset);
                }
                assert!(MPG322UR_QD_OLED_X24.verify(&plan, plan.expected_values()).is_empty());
            }
            Err(Refusal::PreliminaryWriteRequired) => {}
            Err(e) => panic!("{}: unexpected refusal {e}", target.mode),
        }
        match MPG322UR_QD_OLED_X24.plan_switch_mode_with(
            &v,
            &s,
            SDR,
            &target,
            moncontrol_protocol::plan::Confirmation::None,
        ) {
            Err(Refusal::NeedsConfirmation { id: "mode", .. }) | Err(Refusal::PreliminaryWriteRequired) => {}
            other => panic!("{}: switching without confirmation must be refused, got {other:?}", target.mode),
        }
    }
    assert!(switched > 0, "no mode could be switched");

    let (hv, hs) = pair("x24-hdr-on");
    let user = imported_profiles().into_iter().find(|p| p.mode == "user").unwrap();
    assert!(matches!(
        MPG322UR_QD_OLED_X24.plan_switch_mode_with(
            &hv,
            &hs,
            SDR,
            &user,
            moncontrol_protocol::plan::Confirmation::Preview
        ),
        Err(Refusal::HdrUnknown)
    ));
}

#[test]
fn mode_switch_enforces_catalog_domains() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

    let (v, s) = pair("x24-presence-all-restored");
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    assert_eq!(fps.data["cmds"]["Image.SixAxisColorG"][0], 90);

    // 1. Real FPS preset (SixAxisG = 90) switches cleanly; 90 is allowed and 91 is refused.
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &fps, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.payload()[83], 0x30 + 90);
    assert!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "six_axis_g", 90, moncontrol_protocol::plan::Confirmation::None)
            .is_ok()
    );
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "six_axis_g", 91, moncontrol_protocol::plan::Confirmation::None)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "six_axis_g", value: 91 }
    );

    // 2. A tampered FPS profile with an out-of-domain mode-scoped field is refused. A tampered
    // global field (Screen Size) is not the switch's to apply: it is ignored, not refused.
    let mut tampered = fps.clone();
    tampered.data["cmds"]["Image.Brightness"] = json!([101, true, true]);
    assert_eq!(
        MPG322UR_QD_OLED_X24
            .plan_switch_mode_with(&v, &s, SDR, &tampered, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "brightness", value: 101 }
    );
    let mut tampered = fps.clone();
    tampered.data["cmds"]["Image.ScreenSize"] = json!([3, true, true]);
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &tampered, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(untouched(&plan, "screen_size"), "{:?}", plan.wire_changes);
    let mut user_bad_contrast = imported_profiles().into_iter().find(|p| p.mode == "user").unwrap();
    user_bad_contrast.data["cmds"]["Image.Contrast"] = json!([101, true, true]);
    assert_eq!(
        MPG322UR_QD_OLED_X24
            .plan_switch_mode_with(&v, &s, SDR, &user_bad_contrast, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "contrast", value: 101 }
    );
    // With AI Light Sensor on, Contrast is disabled. The light sensor is global, so the stored
    // profile (sensor off) no longer turns it off: Contrast stays disabled and is sent as 0xFF,
    // so its out-of-domain stored value never reaches the wire.
    let (av, as_) = pair("x24-ai-light-sensor-on");
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&av, &as_, SDR, &user_bad_contrast, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(span_of("contrast").all(|i| plan.payload()[i] == 0xFF), "{:?}", &plan.payload()[span_of("contrast")]);
    assert!(untouched(&plan, "contrast") && untouched(&plan, "ai_light_sensor"), "{:?}", plan.wire_changes);

    // 3. Disabled DisplayHDR = [3, false, true] in SDR mode switches cleanly without touching offset 37.
    let mut disabled_hdr = fps.clone();
    disabled_hdr.data["cmds"]["Image.DisplayHDR"] = json!([3, false, true]);
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &disabled_hdr, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.payload()[37], 0xFF);
    assert!(plan.wire_changes.iter().all(|c| c.offset != 37), "{:?}", plan.wire_changes);
}

#[test]
fn multi_icon_detection_write_and_parent_gating() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

    let (v, s) = pair("x24-presence-all-restored");
    assert_eq!(v[178], 0x31, "fixture starts with multi_icon_detection=1");
    assert_eq!(v[179], 0x30, "fixture starts with multi_icon_level=0");

    // 1. Direct writes to multi_icon_detection (0 and 1) touch only offset 178 with zero effects.
    let plan_off = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "multi_icon_detection", 0, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    assert!(plan_off.effects.is_empty());
    assert_eq!(plan_off.wire_changes.len(), 1);
    assert_eq!(plan_off.wire_changes[0].offset, 178);
    assert_eq!(plan_off.wire_changes[0].from, 0x31);
    assert_eq!(plan_off.wire_changes[0].to, 0x30);
    assert!(verify(&plan_off, plan_off.expected_values()).is_empty());
    assert_eq!(verify(&plan_off, &v), vec![178]);

    let mut v_off = v;
    v_off[178] = 0x30;
    let plan_on = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v_off, &s, SDR, "multi_icon_detection", 1, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    assert!(plan_on.effects.is_empty());
    assert_eq!(plan_on.wire_changes.len(), 1);
    assert_eq!(plan_on.wire_changes[0].offset, 178);
    assert_eq!(plan_on.wire_changes[0].from, 0x30);
    assert_eq!(plan_on.wire_changes[0].to, 0x31);
    assert!(verify(&plan_on, plan_on.expected_values()).is_empty());
    assert_eq!(verify(&plan_on, &v_off), vec![178]);

    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "multi_icon_detection", -1, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "multi_icon_detection", value: -1 }
    );
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "multi_icon_detection", 2, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "multi_icon_detection", value: 2 }
    );

    // 2. With multi_icon_detection == 0, multi_icon_level is unavailable while parent remains writable.
    let snap = snapshot(&v_off, &s).unwrap();
    let parent = snap.iter().find(|x| x.id == "multi_icon_detection").unwrap();
    let child = snap.iter().find(|x| x.id == "multi_icon_level").unwrap();
    assert!(parent.available && parent.writable);
    assert!(!child.available && !child.writable);

    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v_off, &s, SDR, "multi_icon_level", 1, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::NotAvailable { id: "multi_icon_level" }
    );
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v_off, &s, SDR, "multi_icon_level", 99, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "multi_icon_level", value: 99 }
    );

    // 3. OLED care is global: a mode switch never writes Multi Icon Detection or its level,
    // whatever the stored profile holds (in or out of domain), with the parent on or off.
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    let with_multi_icon = |det: i32, lvl: i32| {
        let mut p = fps.clone();
        p.data["cmds"]["MSIOLEDCare.MultiIconDetection"] = json!([det, true, true]);
        p.data["cmds"]["MSIOLEDCare.MultiIconDetectionReducingLevel"] = json!([lvl, true, true]);
        p
    };
    for (values, det, lvl) in [(v_off, 0, 2), (v, 0, 2), (v_off, 0, 99), (v_off, 0, 0), (v_off, 1, 2)] {
        let plan = MPG322UR_QD_OLED_X24
            .plan_switch_mode_with(
                &values,
                &s,
                SDR,
                &with_multi_icon(det, lvl),
                moncontrol_protocol::plan::Confirmation::Preview,
            )
            .unwrap();
        assert_eq!(plan.payload()[178], values[178], "({det}, {lvl})");
        assert_eq!(plan.payload()[179], values[179], "({det}, {lvl})");
        assert!(
            untouched(&plan, "multi_icon_detection") && untouched(&plan, "multi_icon_level"),
            "({det}, {lvl}): {:?}",
            plan.wire_changes
        );
        assert!(MPG322UR_QD_OLED_X24.verify(&plan, plan.expected_values()).is_empty());
    }
}

#[test]
fn oled_care_and_pip_parent_gates_enforced() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

    // 1. x24-presence-all-restored (pip == 0): PIP children unavailable and refused.
    let (v, s) = pair("x24-presence-all-restored");
    let snap_off = snapshot(&v, &s).unwrap();
    assert_eq!(snap_off.iter().find(|x| x.id == "pip").unwrap().value, 0);
    for id in ["pip_size", "pip_ratio", "pip_position"] {
        let view = snap_off.iter().find(|x| x.id == id).unwrap();
        assert!(!view.available && !view.writable, "{id} should be unavailable when pip == 0");
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, id, 1, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::NotAvailable { id },
            "{id}"
        );
    }

    // Mode switch with adaptive_sync=1, pip=1, pip_size=2: interlock clears pip to 0, so
    // pip_size is blocked from applying (offset 94 untouched, not listed in effects).
    let mut fps_pip = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    fps_pip.data["cmds"]["Gaming.AdaptiveSync"] = json!([1, true, true]);
    fps_pip.data["cmds"]["PIPPBP.PIPSwitch"] = json!([1, true, true]);
    fps_pip.data["cmds"]["PIPPBP.PIPSize"] = json!([2, true, true]);
    let pip_plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &fps_pip, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(pip_plan.payload()[94], v[94]);
    assert!(pip_plan.wire_changes.iter().all(|c| c.offset != 94), "{:?}", pip_plan.wire_changes);
    assert!(pip_plan.effects.iter().all(|e| e.id != "pip_size"), "{:?}", pip_plan.effects);
    assert!(MPG322UR_QD_OLED_X24.verify(&pip_plan, pip_plan.expected_values()).is_empty());

    // PIP is global: none of it is applied by a switch, so even an out-of-domain stored
    // pip_size is ignored (not refused), and Adaptive-Sync / PIP keep the device's values.
    fps_pip.data["cmds"]["PIPPBP.PIPSize"] = json!([99, true, true]);
    let pip_plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &fps_pip, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    for id in ["adaptive_sync", "pip", "pip_size"] {
        assert!(untouched(&pip_plan, id), "{id}: {:?}", pip_plan.wire_changes);
    }

    // 2. x24-pip-on (pip == 1): PIP children are available/writable in snapshot and pass the
    // parent gate in plan_set (hitting pre_send_sync's PreliminaryWriteRequired for HDMI2_1+PIP,
    // never NotAvailable).
    let (pv, ps) = pair("x24-pip-on");
    let snap_on = snapshot(&pv, &ps).unwrap();
    assert_eq!(snap_on.iter().find(|x| x.id == "pip").unwrap().value, 1);
    for (id, val) in [("pip_size", 2), ("pip_ratio", 1), ("pip_position", 1)] {
        let view = snap_on.iter().find(|x| x.id == id).unwrap();
        assert!(view.available && view.writable, "{id} should be available when pip == 1");
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&pv, &ps, SDR, id, val, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::PreliminaryWriteRequired,
            "{id}={val} should pass parent gate on x24-pip-on"
        );
    }

    // 3. With static_screen_detection == 1: static_screen_level is available and plan_set succeeds.
    assert!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "static_screen_level", 3, moncontrol_protocol::plan::Confirmation::None)
            .is_ok()
    );

    // 4. With static_screen_detection == 0 (offset 115 = 0x30): static_screen_level is unavailable
    // for direct writes, and mode-switch blocks applying it while preserving cur's byte.
    let mut v_static_off = v;
    v_static_off[115] = 0x30;
    let snap_static = snapshot(&v_static_off, &s).unwrap();
    let static_lvl = snap_static.iter().find(|x| x.id == "static_screen_level").unwrap();
    assert!(!static_lvl.available && !static_lvl.writable);
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(
                &v_static_off,
                &s,
                SDR,
                "static_screen_level",
                3,
                moncontrol_protocol::plan::Confirmation::Preview
            )
            .unwrap_err(),
        Refusal::NotAvailable { id: "static_screen_level" }
    );
    let mut fps_static = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    fps_static.data["cmds"]["MSIOLEDCare.StaticScreenDetection"] = json!([0, true, true]);
    fps_static.data["cmds"]["MSIOLEDCare.StaticScreenDetectionReducingLevel"] = json!([3, true, true]);
    let static_plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v_static_off, &s, SDR, &fps_static, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(static_plan.payload()[118], v_static_off[118]);
    assert!(static_plan.wire_changes.iter().all(|c| c.offset != 118), "{:?}", static_plan.wire_changes);
    assert!(static_plan.effects.iter().all(|e| e.id != "static_screen_level"), "{:?}", static_plan.effects);
    assert!(MPG322UR_QD_OLED_X24.verify(&static_plan, static_plan.expected_values()).is_empty());

    // Static Screen Detection is global: a profile that has it on doesn't turn it on.
    fps_static.data["cmds"]["MSIOLEDCare.StaticScreenDetection"] = json!([1, true, true]);
    fps_static.data["cmds"]["MSIOLEDCare.StaticScreenDetectionReducingLevel"] = json!([3, true, true]);
    let static_enable = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v_static_off, &s, SDR, &fps_static, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(
        untouched(&static_enable, "static_screen_detection") && untouched(&static_enable, "static_screen_level"),
        "{:?}",
        static_enable.wire_changes
    );
    assert_eq!(static_enable.payload()[115], v_static_off[115]);
    assert!(MPG322UR_QD_OLED_X24.verify(&static_enable, static_enable.expected_values()).is_empty());
}

#[test]
fn phase_6_2_settings_domains_and_parent_gates() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

    let (v, s) = pair("x24-presence-all-restored");

    // 1. ai_brightness_custom (offset 30): gated on ai_brightness == 2.
    assert_eq!(v[29], 0x30, "fixture starts with ai_brightness=0");
    assert_eq!(v[30], 0x30 + 70, "fixture starts with ai_brightness_custom=70");
    for mode_byte in [0x30u8, 0x31u8] {
        let mut vx = v;
        vx[29] = mode_byte;
        let snap = snapshot(&vx, &s).unwrap();
        let view = snap.iter().find(|x| x.id == "ai_brightness_custom").unwrap();
        assert!(!view.available && !view.writable, "mode byte {mode_byte:#x}");
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(
                    &vx,
                    &s,
                    SDR,
                    "ai_brightness_custom",
                    50,
                    moncontrol_protocol::plan::Confirmation::Preview
                )
                .unwrap_err(),
            Refusal::NotAvailable { id: "ai_brightness_custom" }
        );
    }
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "ai_brightness_custom", 101, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "ai_brightness_custom", value: 101 }
    );
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "ai_brightness_custom", -1, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "ai_brightness_custom", value: -1 }
    );

    let mut v_ai_custom = v;
    v_ai_custom[29] = 0x32;
    let snap_ai = snapshot(&v_ai_custom, &s).unwrap();
    let ai_view = snap_ai.iter().find(|x| x.id == "ai_brightness_custom").unwrap();
    assert!(ai_view.available && ai_view.writable);
    for val in [0, 50, 100] {
        let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(
                &v_ai_custom,
                &s,
                SDR,
                "ai_brightness_custom",
                val,
                moncontrol_protocol::plan::Confirmation::None,
            )
            .unwrap();
        assert!(plan.effects.is_empty());
        assert_eq!(plan.wire_changes.len(), 1);
        assert_eq!(plan.wire_changes[0].offset, 30);
        assert_eq!(plan.wire_changes[0].to, 0x30 + val as u8);
        assert!(verify(&plan, plan.expected_values()).is_empty());
    }

    // Real User -> FPS mode switch preserves cur's ai_brightness_custom (70) without writing offset 30.
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    let fps_plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &fps, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(fps_plan.payload()[30], 0x30 + 70);
    assert!(fps_plan.wire_changes.iter().all(|c| c.offset != 30), "{:?}", fps_plan.wire_changes);
    assert!(fps_plan.effects.iter().all(|e| e.id != "ai_brightness_custom"), "{:?}", fps_plan.effects);
    assert!(MPG322UR_QD_OLED_X24.verify(&fps_plan, fps_plan.expected_values()).is_empty());

    // AI Brightness is global: a stored profile's AI Brightness / custom level, in or out of
    // domain, is never applied by a switch (offsets 29 and 30 keep the device's values).
    for (mode, custom) in [(2, 65), (0, 101)] {
        let mut fps_ai = fps.clone();
        fps_ai.data["cmds"]["Gaming.AIBrightness"] = json!([mode, true, true]);
        fps_ai.data["cmds"]["Gaming.AIBrightnessCustom"] = json!([custom, true, true]);
        let plan = MPG322UR_QD_OLED_X24
            .plan_switch_mode_with(&v, &s, SDR, &fps_ai, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap();
        assert!(
            untouched(&plan, "ai_brightness") && untouched(&plan, "ai_brightness_custom"),
            "{:?}",
            plan.wire_changes
        );
        assert!(MPG322UR_QD_OLED_X24.verify(&plan, plan.expected_values()).is_empty());
    }

    // 2. alarm_clock_min_1..4 / alarm_clock_sec_1..4 (offsets 42..=49), ungated.
    for (id, off, max_val) in [
        ("alarm_clock_min_1", 42usize, 99i32),
        ("alarm_clock_sec_1", 43, 59),
        ("alarm_clock_min_2", 44, 99),
        ("alarm_clock_sec_2", 45, 59),
        ("alarm_clock_min_3", 46, 99),
        ("alarm_clock_sec_3", 47, 59),
        ("alarm_clock_min_4", 48, 99),
        ("alarm_clock_sec_4", 49, 59),
    ] {
        for val in [0, max_val] {
            let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, id, val, moncontrol_protocol::plan::Confirmation::None)
                .unwrap();
            assert!(plan.effects.is_empty(), "{id}={val}");
            assert!(plan.wire_changes.iter().all(|c| c.offset == off), "{id}={val} touched {:?}", plan.wire_changes);
            assert_eq!(plan.payload()[off], 0x30 + val as u8);
            assert!(verify(&plan, plan.expected_values()).is_empty());
        }
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, id, max_val + 1, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::OutOfDomain { id, value: max_val + 1 }
        );
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, id, -1, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::OutOfDomain { id, value: -1 }
        );
    }

    // 3. Multi-predicate gated coordinates: alarm_clock_x/y, refresh_rate_x/y, pip_x/y.
    for (sw_off, pos_off, x_id, x_off, x_max, y_id, y_off, y_max) in [
        (41usize, 51usize, "alarm_clock_x", 52usize, 298i32, "alarm_clock_y", 56usize, 114i32),
        (60, 61, "refresh_rate_x", 62, 304, "refresh_rate_y", 66, 114),
    ] {
        // Out-of-domain bounds enforced regardless of parent state.
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, x_id, x_max + 1, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::OutOfDomain { id: x_id, value: x_max + 1 }
        );
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v, &s, SDR, y_id, y_max + 1, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::OutOfDomain { id: y_id, value: y_max + 1 }
        );

        // Unavailable when switch off OR position != 4.
        for (sw, pos) in [(0x30u8, 0x30u8), (0x30, 0x34), (0x31, 0x30)] {
            let mut vx = v;
            vx[sw_off] = sw;
            vx[pos_off] = pos;
            let snap = snapshot(&vx, &s).unwrap();
            for id in [x_id, y_id] {
                let view = snap.iter().find(|x| x.id == id).unwrap();
                assert!(!view.available && !view.writable, "{id} with sw={sw:#x} pos={pos:#x}");
                assert_eq!(
                    moncontrol_protocol::ModelId::Mpg322urQdOledX24
                        .plan_set_with(&vx, &s, SDR, id, 10, moncontrol_protocol::plan::Confirmation::Preview)
                        .unwrap_err(),
                    Refusal::NotAvailable { id }
                );
            }
        }

        // Available and writable when switch == 1 and position == 4, touching only 4-byte ASCII spans.
        let mut v_active = v;
        v_active[sw_off] = 0x31;
        v_active[pos_off] = 0x34;
        let snap = snapshot(&v_active, &s).unwrap();
        for (id, span_start, val) in [(x_id, x_off, x_max), (y_id, y_off, y_max)] {
            let view = snap.iter().find(|x| x.id == id).unwrap();
            assert!(view.available && view.writable, "{id} should be writable");
            let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&v_active, &s, SDR, id, val, moncontrol_protocol::plan::Confirmation::None)
                .unwrap();
            assert!(plan.effects.is_empty(), "{id}={val}");
            assert!(!plan.wire_changes.is_empty());
            assert!(
                plan.wire_changes.iter().all(|c| (span_start..span_start + 4).contains(&c.offset)),
                "{id}={val} touched {:?}",
                plan.wire_changes
            );
            let expected_ascii = format!("{val:04}");
            assert_eq!(&plan.payload()[span_start..span_start + 4], expected_ascii.as_bytes());
            assert!(verify(&plan, plan.expected_values()).is_empty());
        }
    }

    // pip_x/y (offsets 97..104): gated on pip == 1 && pip_position == 4.
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "pip_x", 101, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "pip_x", value: 101 }
    );
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "pip_y", 101, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "pip_y", value: 101 }
    );
    let (pv, ps) = pair("x24-pip-on");
    for (base_v, base_s, sw, pos) in [(&v, &s, 0x30u8, 0x34u8), (&pv, &ps, 0x31u8, 0x30u8)] {
        let mut vx = *base_v;
        vx[92] = sw;
        vx[96] = pos;
        let snap = snapshot(&vx, base_s).unwrap();
        for id in ["pip_x", "pip_y"] {
            let view = snap.iter().find(|x| x.id == id).unwrap();
            assert!(!view.available && !view.writable, "{id} with sw={sw:#x} pos={pos:#x}");
            assert_eq!(
                moncontrol_protocol::ModelId::Mpg322urQdOledX24
                    .plan_set_with(&vx, base_s, SDR, id, 50, moncontrol_protocol::plan::Confirmation::Preview)
                    .unwrap_err(),
                Refusal::NotAvailable { id }
            );
        }
    }
    let mut pv_custom = pv;
    pv_custom[96] = 0x34;
    let snap_pip_custom = snapshot(&pv_custom, &ps).unwrap();
    for id in ["pip_x", "pip_y"] {
        let view = snap_pip_custom.iter().find(|x| x.id == id).unwrap();
        assert!(view.available && view.writable, "{id} should be writable on pip=1, pip_position=4");
        assert_eq!(
            moncontrol_protocol::ModelId::Mpg322urQdOledX24
                .plan_set_with(&pv_custom, &ps, SDR, id, 100, moncontrol_protocol::plan::Confirmation::Preview)
                .unwrap_err(),
            Refusal::PreliminaryWriteRequired,
            "{id} should pass parent gate on x24-pip-on"
        );
    }

    // 4. rgb_led (132, 0/1; 2 Glow Sync excluded) and rgb_brightness (133, {20,40,60,80,100}, gated on rgb_led == 1).
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "rgb_led", 2, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "rgb_led", value: 2 }
    );
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "rgb_led", -1, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "rgb_led", value: -1 }
    );
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v, &s, SDR, "rgb_brightness", 50, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "rgb_brightness", value: 50 }
    );

    let mut v_rgb_off = v;
    v_rgb_off[132] = 0x30;
    let plan_rgb_on = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v_rgb_off, &s, SDR, "rgb_led", 1, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    assert!(plan_rgb_on.effects.is_empty());
    assert_eq!(plan_rgb_on.wire_changes.len(), 1);
    assert_eq!(plan_rgb_on.wire_changes[0].offset, 132);
    assert_eq!(plan_rgb_on.wire_changes[0].to, 0x31);
    assert!(verify(&plan_rgb_on, plan_rgb_on.expected_values()).is_empty());

    let snap_rgb_off = snapshot(&v_rgb_off, &s).unwrap();
    let rb_off = snap_rgb_off.iter().find(|x| x.id == "rgb_brightness").unwrap();
    assert!(!rb_off.available && !rb_off.writable);
    assert_eq!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v_rgb_off, &s, SDR, "rgb_brightness", 60, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::NotAvailable { id: "rgb_brightness" }
    );

    let mut v_rgb_on = v;
    v_rgb_on[132] = 0x31;
    let snap_rgb_on = snapshot(&v_rgb_on, &s).unwrap();
    let rb_on = snap_rgb_on.iter().find(|x| x.id == "rgb_brightness").unwrap();
    assert!(rb_on.available && rb_on.writable);
    let plan_rgb_off = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v_rgb_on, &s, SDR, "rgb_led", 0, moncontrol_protocol::plan::Confirmation::None)
        .unwrap();
    assert_eq!(plan_rgb_off.wire_changes.len(), 1);
    assert_eq!(plan_rgb_off.wire_changes[0].offset, 132);
    assert_eq!(plan_rgb_off.wire_changes[0].to, 0x30);
    for val in [20, 40, 60, 80, 100] {
        let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
            .plan_set_with(&v_rgb_on, &s, SDR, "rgb_brightness", val, moncontrol_protocol::plan::Confirmation::None)
            .unwrap();
        assert!(plan.effects.is_empty());
        assert!(
            plan.wire_changes.iter().all(|c| c.offset == 133),
            "rgb_brightness={val} touched {:?}",
            plan.wire_changes
        );
        assert_eq!(plan.payload()[133], 0x30 + val as u8);
        assert!(verify(&plan, plan.expected_values()).is_empty());
    }
}

#[test]
fn wire_span_matches_codec_for_every_catalog_target() {
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::codec::{PAYLOAD_LEN, build_values};
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::fields::cmd::CUR_MODE;
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::settings::{TARGETS, Target, raw_wire_value, wire_span};
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{Mode, Profile};

    for (s, &t) in SETTINGS.iter().zip(TARGETS) {
        let span = wire_span(t);
        let (v1, v2) = match span.len() {
            1 => (0, 1),
            3 => (0, 111),
            4 => (0, 1111),
            n => panic!("{} has unexpected span width {n}", s.id),
        };
        let build_with = |val: i32| {
            let mut p = Profile::new(Mode::Eco);
            match t {
                Target::Cmd(CUR_MODE) => {
                    p.mode = if val == 0 { Mode::Eco } else { Mode::User };
                    p.set_enabled(CUR_MODE, true);
                    p.set_value(CUR_MODE, val);
                }
                Target::Cmd(c) => {
                    p.set_enabled(c, true);
                    p.set_value(c, val);
                }
                Target::Num(n) => p.set_num(n, val),
            }
            build_values(&p).unwrap()
        };
        let b1 = build_with(v1);
        let b2 = build_with(v2);
        let changed: Vec<usize> = (0..PAYLOAD_LEN).filter(|&i| b1[i] != b2[i]).collect();
        let expected: Vec<usize> = span.collect();
        assert_eq!(changed, expected, "wire_span mismatch for {}", s.id);
        assert_eq!(raw_wire_value(t, &b1), v1, "raw_wire_value(v1) mismatch for {}", s.id);
        assert_eq!(raw_wire_value(t, &b2), v2, "raw_wire_value(v2) mismatch for {}", s.id);
    }
}

#[test]
fn wire_clamped_and_reenabled_side_effects_require_confirmation() {
    use moncontrol_protocol::plan::Effect;

    let (v, s) = pair("x24-presence-all-restored");

    // 1. Clamped raw byte (alarm_clock_sec_2 = 0x6c -> 60 sec, clamped by undef_sec to 59):
    // writing an unrelated Safe setting rewrites offset 45 on the wire, so it MUST require
    // confirmation and report alarm_clock_sec_2: 60 -> 59.
    let mut v_clamped = v;
    v_clamped[45] = 0x6c;
    match moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
        &v_clamped,
        &s,
        SDR,
        "alarm_clock_min_1",
        16,
        moncontrol_protocol::plan::Confirmation::None,
    ) {
        Err(Refusal::NeedsConfirmation { id: "alarm_clock_min_1", effects, .. }) => {
            assert!(
                effects.contains(&Effect { id: "alarm_clock_sec_2", from: 60, to: 59 }),
                "expected clamped side effect in {effects:?}"
            );
        }
        other => panic!("expected NeedsConfirmation for clamped wire side effect, got {other:?}"),
    }
    let clamped_plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v_clamped, &s, SDR, "alarm_clock_min_1", 16, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(
        clamped_plan.effects.contains(&Effect { id: "alarm_clock_sec_2", from: 60, to: 59 }),
        "{:?}",
        clamped_plan.effects
    );

    // 2. Re-enabled status-disabled field (ai_brightness=2, status[53]=0x30 disables brightness,
    // raw brightness byte 72=0x76=70 while Profile default is 80): switching ai_brightness 2 -> 0
    // writes 80 onto offset 72 and MUST report brightness: 70 -> 80 in plan.effects.
    let mut v_ai = v;
    let mut s_ai = s;
    v_ai[29] = 0x32;
    s_ai[53] = 0x30;
    v_ai[72] = 0x76;
    let ai_plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v_ai, &s_ai, SDR, "ai_brightness", 0, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert!(
        ai_plan.effects.contains(&Effect { id: "brightness", from: 70, to: 80 }),
        "expected brightness: 70 -> 80 in {:?}",
        ai_plan.effects
    );
}

/// The operator's rule (2026-11-28): a mode switch changes only the mode's own picture settings
/// and the mode byte. Checked on the final bytes against an independently specified allowed set:
/// the mode-scoped settings' bytes, offset 71, and what the mode interlock itself may change on
/// its way into a normal mode (`behavior::mode`: it re-enables AI Light Sensor and AI Brightness;
/// its other changes are enabled flags of mode-scoped fields). A stored profile whose every
/// global setting differs from the device changes none of them, and a raw global byte the
/// decoder clamps (offset 45 = 0x6c, a 60 s timer) goes out unchanged.
#[test]
fn mode_switch_changes_only_mode_scoped_settings() {
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::settings::MODE_SCOPED;
    use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::{Mode, load_state, plan::MODE_OFFSET};
    use moncontrol_protocol::model::ModelId;
    use std::collections::BTreeSet;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

    // `wire_changes` lists every byte (below the checksum) the payload changes.
    let mut allowed: BTreeSet<usize> = BTreeSet::from([MODE_OFFSET]);
    for id in MODE_SCOPED.iter().chain(&["ai_light_sensor", "ai_brightness"]) {
        allowed.extend(span_of(id));
    }
    let clamped = {
        let (mut v, s) = pair("x24-presence-all-restored");
        v[45] = 0x6c;
        (v, s)
    };
    let mut checked = 0;
    for (base, (v, s)) in ["x24-presence-all-restored", "x24-pip-on", "x24-dsc-on", "x24-ai-light-sensor-on"]
        .map(|b| (b, pair(b)))
        .into_iter()
        .chain([("x24-presence-all-restored, offset 45 = 0x6c", clamped)])
    {
        let live = MPG322UR_QD_OLED_X24.capture_profile(&v, &s).unwrap();
        let (_, modes) = load_state(&v, &s).unwrap();
        for target in imported_profiles() {
            let mode = Mode::from_key(target.mode).unwrap();
            if !modes.get(mode) {
                continue;
            }
            // The stored picture settings, with every global setting set to another in-domain
            // value than the device's.
            let mut other_globals = live.clone();
            other_globals.mode = target.mode;
            for id in MODE_SCOPED {
                let ptr = MPG322UR_QD_OLED_X24.profile_value_pointer(id).unwrap();
                *other_globals.data.pointer_mut(&ptr).unwrap() = target.data.pointer(&ptr).unwrap().clone();
            }
            for st in SETTINGS.iter().filter(|st| !MODE_SCOPED.contains(&st.id)) {
                let ptr = MPG322UR_QD_OLED_X24.profile_value_pointer(st.id).unwrap();
                let cur = other_globals.data.pointer(&ptr).unwrap().as_i64().unwrap() as i32;
                if let Some(other) = candidates(&st.domain).into_iter().find(|c| *c != cur) {
                    *other_globals.data.pointer_mut(&ptr).unwrap() = serde_json::json!(other);
                }
            }
            let plan = match MPG322UR_QD_OLED_X24.plan_switch_mode_with(
                &v,
                &s,
                SDR,
                &other_globals,
                moncontrol_protocol::plan::Confirmation::Preview,
            ) {
                Ok(plan) => plan,
                Err(Refusal::PreliminaryWriteRequired) => continue,
                Err(e) => panic!("{base} -> {}: {e}", target.mode),
            };
            checked += 1;
            for ch in &plan.wire_changes {
                assert!(
                    allowed.contains(&ch.offset),
                    "{base} -> {}: offset {} is outside the mode's picture settings",
                    target.mode,
                    ch.offset
                );
            }
            for e in &plan.effects {
                assert!(
                    span_of(e.id).any(|o| allowed.contains(&o)),
                    "{base} -> {}: effect on global {}",
                    target.mode,
                    e.id
                );
            }
            assert!(MPG322UR_QD_OLED_X24.verify(&plan, plan.expected_values()).is_empty());
        }
    }
    assert!(checked > 20, "{checked}");
    // The clamped timer specifically.
    let (v, s) = pair("x24-presence-all-restored");
    let mut v45 = v;
    v45[45] = 0x6c;
    let fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v45, &s, SDR, &fps, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.payload()[45], 0x6c);
    assert!(untouched(&plan, "alarm_clock_sec_2"), "{:?} {:?}", plan.wire_changes, plan.effects);
}

/// A mode-scoped field the stored copy holds as disabled was not observed when captured (its
/// value may be a decoder default): a switch keeps the device's value for it.
#[test]
fn mode_switch_never_applies_an_unobserved_value() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;
    let (v, s) = pair("x24-presence-all-restored");
    assert_eq!(v[72], 0x30 + 70, "the device's Brightness is 70");
    let mut fps = imported_profiles().into_iter().find(|p| p.mode == "fps").unwrap();
    // Captured under AI Brightness: decoded as the default 80, marked disabled.
    fps.data["cmds"]["Image.Brightness"] = json!([80, false, true]);
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &fps, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.payload()[72], v[72]);
    assert!(untouched(&plan, "brightness"), "{:?}", plan.effects);
    // Observed, the same value is applied.
    fps.data["cmds"]["Image.Brightness"] = json!([80, true, true]);
    let plan = MPG322UR_QD_OLED_X24
        .plan_switch_mode_with(&v, &s, SDR, &fps, moncontrol_protocol::plan::Confirmation::Preview)
        .unwrap();
    assert_eq!(plan.payload()[72], 0x30 + 80);
}

#[test]
fn mode_switch_preserves_live_bytes_when_source_and_target_contrast_are_unobserved() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MODEL: ModelId = ModelId::Mpg322urQdOledX24;
    let (v, s) = mode_capture("gi-srgb-after");
    assert_eq!(v[73], 0x76, "the sRGB capture keeps Contrast 70 on the wire");
    assert!(!snapshot(&v, &s).unwrap().iter().find(|setting| setting.id == "contrast").unwrap().available);
    let (user_values, user_status) = pair("x24-ai-light-sensor-on");
    let user = MODEL.capture_profile(&user_values, &user_status).unwrap();
    assert_eq!(user.mode, "user");
    assert_eq!(user.data["cmds"]["Image.Contrast"], json!([80, false, true]));
    let mut black_white = imported_profiles().into_iter().find(|p| p.mode == "black_white").unwrap();
    black_white.data["cmds"]["Image.Contrast"] = json!([80, false, true]);
    let span = span_of("contrast");
    assert_eq!(span, 73..74);
    for mut target in [user, black_white] {
        let plan = MODEL
            .plan_switch_mode_with(&v, &s, SDR, &target, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap();
        assert_eq!(&plan.payload()[span.clone()], &v[span.clone()], "{}", target.mode);
        assert_eq!(&plan.expected_values()[span.clone()], &v[span.clone()], "{}", target.mode);
        assert!(plan.wire_changes.iter().all(|change| change.offset != 73), "{}", target.mode);
        assert!(untouched(&plan, "contrast"), "{}: {:?}", target.mode, plan.effects);
        assert!(MODEL.verify(&plan, plan.expected_values()).is_empty());
        let mut changed = plan.expected_values().to_vec();
        changed[73] = 0x80;
        assert_eq!(MODEL.verify(&plan, &changed), vec![73], "preserved Contrast still verifies");

        // An unobserved saved value must not influence the reviewed plan or its effects.
        let fingerprint = MODEL.plan_fingerprint(&v, &plan);
        target.data["cmds"]["Image.Contrast"][0] = json!(30);
        let other = MODEL
            .plan_switch_mode_with(&v, &s, SDR, &target, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap();
        assert_eq!(MODEL.plan_fingerprint(&v, &other), fingerprint);
        assert_eq!(other.effects, plan.effects);

        // Positive control: an observed target value still writes Contrast normally.
        target.data["cmds"]["Image.Contrast"] = json!([80, true, true]);
        let observed = MODEL
            .plan_switch_mode_with(&v, &s, SDR, &target, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap();
        assert_eq!(observed.payload()[73], 0x80);
        assert_eq!(observed.expected_values()[73], 0x80);
        assert!(
            observed.wire_changes.iter().any(|change| change.offset == 73 && change.from == 0x76 && change.to == 0x80)
        );
        assert!(observed.effects.iter().any(|effect| effect.id == "contrast" && effect.from == 70 && effect.to == 80));
        assert_ne!(MODEL.plan_fingerprint(&v, &observed), fingerprint);
    }
}

/// A field the switch itself enables is domain-checked after the interlocks: from FPS
/// (Saturation disabled) to User with a stored Saturation of 101 is refused.
#[test]
fn mode_switch_checks_fields_it_enables() {
    use moncontrol_protocol::model::ModelId;
    use serde_json::json;
    const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;
    let (mut v, mut s) = pair("x24-presence-all-restored");
    v[71] = 0x33; // FPS on screen...
    s[59] = 0x30; // ...which reports Saturation disabled (status item 59)
    let snap = snapshot(&v, &s).unwrap();
    assert!(!snap.iter().find(|x| x.id == "saturation").unwrap().available, "FPS disables Saturation");
    let mut user = imported_profiles().into_iter().find(|p| p.mode == "user").unwrap();
    user.data["cmds"]["Image.Saturation"] = json!([101, true, true]);
    assert_eq!(
        MPG322UR_QD_OLED_X24
            .plan_switch_mode_with(&v, &s, SDR, &user, moncontrol_protocol::plan::Confirmation::Preview)
            .unwrap_err(),
        Refusal::OutOfDomain { id: "saturation", value: 101 }
    );
}

/// Saturation's domain is the OSD's 0..=100 (operator read-back of 100 at offset 81, 2026-11-28):
/// 100 plans as a single change of offset 81 that snapshots read back as 100; 101 is refused.
#[test]
fn saturation_spans_the_osd_range() {
    let (v, s) = pair("x24-presence-all-restored");
    let plan = moncontrol_protocol::ModelId::Mpg322urQdOledX24
        .plan_set_with(&v, &s, SDR, "saturation", 100, moncontrol_protocol::plan::Confirmation::Preview)
        .expect("100 is in the OSD's range");
    let offsets: Vec<usize> = plan.wire_changes.iter().map(|c| c.offset).collect();
    assert_eq!(offsets, vec![81], "only Saturation's byte changes");
    let echoed: Payload = plan.expected_values().try_into().unwrap();
    let snap = snapshot(&echoed, &s).unwrap();
    assert_eq!(snap.iter().find(|x| x.id == "saturation").unwrap().value, 100);
    assert!(matches!(
        moncontrol_protocol::ModelId::Mpg322urQdOledX24.plan_set_with(
            &v,
            &s,
            SDR,
            "saturation",
            101,
            moncontrol_protocol::plan::Confirmation::Preview
        ),
        Err(Refusal::OutOfDomain { id: "saturation", value: 101 })
    ));
}
