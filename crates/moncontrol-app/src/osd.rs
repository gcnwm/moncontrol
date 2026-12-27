//! Where each setting lives in the main window: the monitor's OSD menus (operator, FW `.015`,
//! 2026-11-27; DESIGN.md, "Information architecture"). The OSD decides category, order and
//! grouping; the protocol catalog decides domains and writability. A UI concern only: the
//! protocol's own `group` field is untouched.

use crate::i18n::Key;
use moncontrol_protocol::model::ModelId;

/// What the monitor measures or is, not a choice in its menu: no "Change this on the monitor."
pub const READINGS: &[&str] = &["refresh_rate_hz", "free_sync_status", "hdr", "panel_resolution_type"];

/// Whether the rules below about what the OSD hides, and the notes and reasons in `i18n`, apply
/// to `model`. They were seen on the MPG 322UR QD-OLED X24. The short-command models' menus are
/// unknown, so they show every setting with its reported value.
pub fn menus_known(model: ModelId) -> bool {
    !matches!(model, ModelId::Short(_))
}

/// The OSD's top-level menus, in its order.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    AiNavigator,
    Gaming,
    Modes,
    Input,
    Pip,
    OledCare,
    General,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::AiNavigator,
        Category::Gaming,
        Category::Modes,
        Category::Input,
        Category::Pip,
        Category::OledCare,
        Category::General,
    ];

    pub fn label(self) -> Key {
        match self {
            Category::AiNavigator => Key::CatAiNavigator,
            Category::Gaming => Key::CatGaming,
            Category::Modes => Key::CatModes,
            Category::Input => Key::CatInput,
            Category::Pip => Key::CatPip,
            Category::OledCare => Key::CatOledCare,
            Category::General => Key::CatGeneral,
        }
    }
}

/// One card of a category page: an optional title, its rows in OSD order, an optional footer.
#[derive(Debug)]
pub struct Group {
    pub category: Category,
    pub title: Option<Key>,
    pub ids: &'static [&'static str],
    pub footer: Option<Key>,
}

const fn g(category: Category, title: Option<Key>, ids: &'static [&'static str], footer: Option<Key>) -> Group {
    Group { category, title, ids, footer }
}

use Category::*;

/// Every catalogued setting, by page and card, in display order.
pub const GROUPS: &[Group] = &[
    // ---- AI Navigator ----
    g(
        AiNavigator,
        Some(Key::GroupCrosshair),
        &[
            "crosshair",
            "crosshair_icon",
            "smart_crosshair_color",
            "crosshair_color_mode",
            "crosshair_r",
            "crosshair_g",
            "crosshair_b",
            "crosshair_size",
            "crosshair_x",
            "crosshair_y",
        ],
        None,
    ),
    g(AiNavigator, None, &["ai_vision", "night_vision", "presence_sensing", "adaptive_dim"], None),
    g(AiNavigator, Some(Key::GroupAiBrightness), &["ai_brightness", "ai_brightness_custom", "ai_light_sensor"], None),
    // ---- Gaming Features ----
    // The OSD's "SLMB" is the catalog's `mprt` (offset 34, GI's `ImageAntiBlur`/"MPRT"): the
    // monitor shows only SLMB, second under Gaming Features, and Adaptive-Sync clears both.
    g(Gaming, None, &["kvm_upstream", "mprt", "response_time", "black_equalizer", "game_latency_free"], None),
    g(Gaming, Some(Key::GroupOptixScope), &["optix_scope", "optix_scope_ratio", "optix_scope_size"], None),
    g(
        Gaming,
        None,
        &[
            "hdr",
            "sdr_brightness_mode",
            "corner_uniformity",
            "display_hdr",
            "hdr_brightness",
            "hdcr",
            "local_dimming",
            "local_dimming_custom",
            "halo_dimming",
            "brightness_uniformity",
        ],
        None,
    ),
    g(Gaming, None, &["dsc", "adaptive_sync", "free_sync_status", "ai_dual_mode", "dp_overclocking"], None),
    g(
        Gaming,
        Some(Key::GroupTimer),
        &[
            "alarm_clock",
            "alarm_clock_preset",
            "alarm_clock_min_1",
            "alarm_clock_sec_1",
            "alarm_clock_min_2",
            "alarm_clock_sec_2",
            "alarm_clock_min_3",
            "alarm_clock_sec_3",
            "alarm_clock_min_4",
            "alarm_clock_sec_4",
            "alarm_clock_position",
            "alarm_clock_x",
            "alarm_clock_y",
        ],
        None,
    ),
    g(
        Gaming,
        Some(Key::GroupRefreshRate),
        &["refresh_rate_hz", "refresh_rate_overlay", "refresh_rate_position", "refresh_rate_x", "refresh_rate_y"],
        None,
    ),
    g(Gaming, None, &["screen_size", "aspect_ratio"], None),
    // ---- Modes (the picture mode list and profiles are drawn by the page itself) ----
    g(Modes, None, &["mode", "gaming_mode", "professional_mode"], None),
    g(
        Modes,
        Some(Key::GroupPicture),
        &[
            "brightness",
            "contrast",
            "sharpness",
            "image_enhancement",
            "color_temperature",
            "color_r",
            "color_g",
            "color_b",
            "low_blue_light",
            "saturation",
            "gamma",
        ],
        None,
    ),
    g(
        Modes,
        Some(Key::SixAxis),
        &["six_axis_r", "six_axis_g", "six_axis_b", "six_axis_c", "six_axis_m", "six_axis_y"],
        None,
    ),
    g(
        Modes,
        Some(Key::GroupSaturationByColor),
        &["saturation_r", "saturation_g", "saturation_b", "saturation_c", "saturation_m", "saturation_y"],
        None,
    ),
    g(Modes, Some(Key::GroupHue), &["hue", "hue_r", "hue_g", "hue_b", "hue_c", "hue_m", "hue_y"], None),
    // ---- Input Source ----
    g(Input, None, &["input_source", "type_c_pd_charge"], Some(Key::FooterInput)),
    g(Input, None, &["auto_scan", "hdmi_2_1"], None),
    // ---- PIP/PBP ----
    g(Pip, None, &["pip_pbp_mode"], None),
    g(
        Pip,
        Some(Key::GroupPip),
        &["pip", "pip_source", "pip_size", "pip_ratio", "pip_position", "pip_x", "pip_y"],
        None,
    ),
    g(
        Pip,
        None,
        &[
            "pbp",
            "pbp_mode",
            "pbp_source",
            "pbp_source_1",
            "pbp_source_2",
            "p1_source",
            "p2_source",
            "p3_source",
            "p4_source",
        ],
        None,
    ),
    // ---- OLED Care (the Panel Protect card is drawn by the page itself) ----
    g(OledCare, None, &["pixel_shift"], None),
    g(OledCare, Some(Key::GroupPanelProtect), &["protect_notice"], None),
    g(
        OledCare,
        Some(Key::GroupStaticScreen),
        &["static_screen_detection", "static_screen_start", "static_screen_required", "static_screen_level"],
        Some(Key::FooterReducing),
    ),
    g(
        OledCare,
        Some(Key::GroupElementDetection),
        &[
            "multi_logo_detection",
            "multi_logo_level",
            "multi_icon_detection",
            "multi_icon_level",
            "taskbar_detection",
            "taskbar_level",
            "boundary_detection",
            "boundary_level",
            "v_split_detection",
            "v_split_level",
        ],
        Some(Key::FooterReducing),
    ),
    g(
        OledCare,
        Some(Key::GroupAutoDim),
        &["auto_dim", "auto_dim_start", "auto_dim_reduce", "auto_dim_level"],
        Some(Key::FooterReducing),
    ),
    // ---- General ----
    g(General, None, &["power_led"], None),
    g(General, Some(Key::GroupAudio), &["audio_volume", "audio_mute", "audio_select", "sound_tune"], None),
    g(General, None, &["rgb_led", "rgb_brightness", "ambient_rgb_light"], None),
    g(General, None, &["auto_brightness_control", "auto_brightness_custom"], None),
    g(General, Some(Key::GroupOsdMenu), &["osd_transparency", "osd_timeout", "osd_x", "osd_y"], None),
    g(
        General,
        None,
        &[
            "ultra_low_power",
            "eco_mode",
            "eco_friendly",
            "power_button",
            "hdmi_cec",
            "info_on_screen",
            "panel_resolution_type",
        ],
        None,
    ),
    g(General, Some(Key::GroupNaviKey), &["navi_key_up", "navi_key_down", "navi_key_left", "navi_key_right"], None),
];

/// The groups of one page, in order.
pub fn groups(category: Category) -> impl Iterator<Item = &'static Group> {
    GROUPS.iter().filter(move |g| g.category == category)
}

/// The page a setting lives on.
pub fn category_of(id: &str) -> Option<Category> {
    GROUPS.iter().find(|g| g.ids.contains(&id)).map(|g| g.category)
}

/// Settings that are not rows of their card: the picture mode (the Modes page's list) and the
/// timer slots (edited together in "Edit durations…").
pub fn drawn_elsewhere(id: &str) -> bool {
    id == "mode" || id.starts_with("alarm_clock_min_") || id.starts_with("alarm_clock_sec_")
}

/// HDR disclosures: a setting whose children exist only while HDR is on, as on the OSD (HDR
/// Brightness under DisplayHDR). The children follow their parent in its card.
pub const HDR_DISCLOSURES: &[(&str, &[&str])] = &[("display_hdr", &["hdr_brightness"])];

/// The children of HDR disclosure `id`, if it is one.
pub fn hdr_disclosure_children(id: &str) -> Option<&'static [&'static str]> {
    HDR_DISCLOSURES.iter().find(|(p, _)| *p == id).map(|(_, c)| *c)
}

/// The setting whose HDR disclosure holds `id`, if any.
pub fn hdr_disclosure_parent(id: &str) -> Option<&'static str> {
    HDR_DISCLOSURES.iter().find(|(_, c)| c.contains(&id)).map(|(p, _)| *p)
}

/// Rows one level in outside a disclosure: a detection's reducing level under its switch, Optix
/// Scope's ratio under it (usable while it is off, as on the OSD).
pub fn indented(id: &str) -> bool {
    matches!(
        id,
        "multi_logo_level"
            | "multi_icon_level"
            | "taskbar_level"
            | "boundary_level"
            | "v_split_level"
            | "optix_scope_ratio"
    )
}

/// Switch disclosures: a Bool setting whose children appear only while it is on (the OSD hides
/// them while their parent is off; DESIGN.md, "States"). The children follow their parent in its
/// card, in this order; the parent's card holds them all.
pub const DISCLOSURES: &[(&str, &[&str])] = &[
    ("presence_sensing", &["adaptive_dim"]),
    (
        "crosshair",
        &[
            "crosshair_icon",
            "crosshair_color_mode",
            "crosshair_r",
            "crosshair_g",
            "crosshair_b",
            "crosshair_size",
            "crosshair_x",
            "crosshair_y",
        ],
    ),
    ("static_screen_detection", &["static_screen_start", "static_screen_required", "static_screen_level"]),
    ("multi_logo_detection", &["multi_logo_level"]),
    ("multi_icon_detection", &["multi_icon_level"]),
    ("taskbar_detection", &["taskbar_level"]),
    ("boundary_detection", &["boundary_level"]),
    ("v_split_detection", &["v_split_level"]),
    ("auto_dim", &["auto_dim_start", "auto_dim_reduce", "auto_dim_level"]),
];

/// The children of switch disclosure `id`, if it is one.
pub fn disclosure_children(id: &str) -> Option<&'static [&'static str]> {
    DISCLOSURES.iter().find(|(p, _)| *p == id).map(|(_, c)| *c)
}

/// The switch whose disclosure holds `id`, if any.
pub fn disclosure_parent(id: &str) -> Option<&'static str> {
    DISCLOSURES.iter().find(|(_, c)| c.contains(&id)).map(|(p, _)| *p)
}

/// Fields that only mean something while their selector is on "Custom": shown only then.
pub fn custom_only(id: &str) -> Option<(&'static str, i32)> {
    match id {
        "crosshair_r" | "crosshair_g" | "crosshair_b" => Some(("crosshair_color_mode", 1)),
        "color_r" | "color_g" | "color_b" => Some(("color_temperature", 5)),
        "alarm_clock_x" | "alarm_clock_y" => Some(("alarm_clock_position", 4)),
        "refresh_rate_x" | "refresh_rate_y" => Some(("refresh_rate_position", 4)),
        "pip_x" | "pip_y" => Some(("pip_position", 4)),
        _ => None,
    }
}

/// The six-axis channels: the Modes page's "Six-axis" card.
const SIX_AXIS: [&str; 6] = ["six_axis_r", "six_axis_g", "six_axis_b", "six_axis_c", "six_axis_m", "six_axis_y"];

/// What each picture mode (protocol key) leaves out of its OSD picture menu (operator, FW
/// `.015`, 2026-11-28). Unlisted modes (Eco, User, Premium Color, Racing, RTS, RPG) hide nothing.
const MODE_HIDDEN: &[(&str, &[&str])] = &[
    ("fps", &["saturation"]),
    ("black_white", &["saturation", SIX_AXIS[0], SIX_AXIS[1], SIX_AXIS[2], SIX_AXIS[3], SIX_AXIS[4], SIX_AXIS[5]]),
    ("srgb", &COLOR_SPACE_HIDDEN),
    ("adobe_rgb", &COLOR_SPACE_HIDDEN),
    ("display_p3", &COLOR_SPACE_HIDDEN),
];

/// The color-space modes (sRGB, Adobe RGB, Display P3) fix contrast, blue light and color.
const COLOR_SPACE_HIDDEN: [&str; 9] = [
    "contrast",
    "low_blue_light",
    "saturation",
    SIX_AXIS[0],
    SIX_AXIS[1],
    SIX_AXIS[2],
    SIX_AXIS[3],
    SIX_AXIS[4],
    SIX_AXIS[5],
];

/// What AI Light Sensor takes over in every mode while it is on: contrast, the color temperature
/// (and its custom R/G/B) and Low Blue Light.
const LIGHT_SENSOR_HIDDEN: &[&str] =
    &["contrast", "color_temperature", "color_r", "color_g", "color_b", "low_blue_light"];

/// The settings the Modes page leaves out for picture mode `mode` (a protocol mode key), as a
/// predicate over setting ids: the mode's own exclusions, plus [`LIGHT_SENSOR_HIDDEN`] while AI
/// Light Sensor (`ai_light_sensor`) is on. A display rule only: it never changes what the
/// planners allow.
pub fn hidden_in_mode(mode: &str, ai_light_sensor_on: bool) -> impl Fn(&str) -> bool + Copy + 'static {
    let by_mode: &'static [&'static str] = MODE_HIDDEN.iter().find(|(m, _)| *m == mode).map_or(&[], |(_, ids)| ids);
    let by_sensor: &'static [&'static str] = if ai_light_sensor_on { LIGHT_SENSOR_HIDDEN } else { &[] };
    move |id: &str| by_mode.contains(&id) || by_sensor.contains(&id)
}

/// The protections Overview sums up (the OSD's "OLED Panel Info.").
pub const PANEL_INFO: &[&str] = &[
    "pixel_shift",
    "static_screen_detection",
    "multi_logo_detection",
    "multi_icon_detection",
    "taskbar_detection",
    "boundary_detection",
    "v_split_detection",
    "auto_dim",
];

/// The inputs as the OSD lists them, with their `input_source` values: DP = 2 and Type-C = 3
/// observed on the device; HDMI 1 = 0 and HDMI 2 = 1 from Gaming Intelligence's shared source
/// list (`research/docs/GI_PARITY.md`, "Input Source").
pub const INPUTS: &[(i32, &str)] = &[(0, "HDMI 1"), (1, "HDMI 2"), (2, "DP"), (3, "Type C")];

/// The KVM mask's bits (`Gaming.KVM_Upstream`, `research/docs/GI_PARITY.md`, "KVM"): which
/// inputs share the USB Type-B upstream.
pub const KVM_BITS: &[(i32, &str)] = &[(1, "HDMI 1"), (2, "HDMI 2"), (4, "DP"), (8, "Type C")];

#[cfg(test)]
mod tests {
    use super::*;
    use moncontrol_protocol::MODELS;
    use std::collections::HashSet;

    #[test]
    fn every_catalogued_setting_has_exactly_one_place() {
        // Pages draw only the ids the connected model catalogues (`card_ids`), so a model may
        // leave places empty; every placed id belongs to some model.
        let mut seen = HashSet::new();
        for g in GROUPS {
            for id in g.ids {
                assert!(MODELS.iter().any(|m| m.id.catalog().iter().any(|s| s.id == *id)), "{id} is in no catalog");
                assert!(seen.insert(*id), "{id} is placed twice");
            }
        }
        for m in MODELS {
            for s in m.id.catalog() {
                assert!(seen.contains(s.id), "{} ({}) has no place in the main window", s.id, m.key);
            }
        }
    }

    #[test]
    fn mag401qr20_shows_pip_position_without_custom_coordinates() {
        let catalog = moncontrol_protocol::model::ModelId::Mag401qr20.catalog();
        let has = |id: &str| catalog.iter().any(|s| s.id == id);
        assert!(has("pip_position"));
        assert!(!has("pip_x") && !has("pip_y"));
        assert_eq!(category_of("pip_position"), category_of("pip"));
    }

    #[test]
    fn helper_tables_name_catalogued_settings() {
        // PANEL_INFO is the MPG 322UR QD-OLED X24's panel; other models show the ids they catalogue.
        let mpg322ur = |id: &str| MODELS[0].id.catalog().iter().any(|s| s.id == id);
        for id in PANEL_INFO {
            assert!(mpg322ur(id), "{id}");
        }
        for m in MODELS {
            let has = |id: &str| m.id.catalog().iter().any(|s| s.id == id);
            for s in m.id.catalog() {
                if let Some((selector, _)) = custom_only(s.id).filter(|_| menus_known(m.id)) {
                    assert!(has(selector), "{selector}");
                    assert_eq!(category_of(selector), category_of(s.id), "{} and its selector share a page", s.id);
                }
                if indented(s.id) {
                    assert!(has(s.id));
                }
            }
        }
    }

    #[test]
    fn disclosures_hold_catalogued_children_in_their_parents_card() {
        for m in MODELS {
            if !menus_known(m.id) {
                continue;
            }
            let domain = |id: &str| m.id.catalog().iter().find(|s| s.id == id).map(|s| s.domain);
            for (parent, children) in DISCLOSURES {
                if domain(parent).is_none() {
                    assert!(children.iter().all(|c| domain(c).is_none()), "{parent}'s children need it in {}", m.key);
                    continue;
                }
                assert_eq!(domain(parent), Some(moncontrol_protocol::catalog::Domain::Bool), "{parent} is a switch");
                let card = GROUPS.iter().find(|g| g.ids.contains(parent)).expect("placed");
                for child in *children {
                    // GI 149 reports these switches without their MPG 322UR QD-OLED X24 timing or level controls.
                    let switch_only = m.id == moncontrol_protocol::model::ModelId::Mpgoled322urdy24
                        && matches!(
                            *parent,
                            "static_screen_detection"
                                | "multi_logo_detection"
                                | "taskbar_detection"
                                | "boundary_detection"
                                | "auto_dim"
                        );
                    assert_eq!(domain(child).is_some(), !switch_only, "{}: {child}", m.key);
                    assert!(card.ids.contains(child), "{child} shares {parent}'s card");
                    assert_eq!(disclosure_parent(child), Some(*parent));
                }
            }
        }
    }

    #[test]
    fn hdr_disclosures_hold_catalogued_children_in_their_parents_card() {
        for m in MODELS {
            let has = |id: &str| m.id.catalog().iter().any(|s| s.id == id);
            for (parent, children) in HDR_DISCLOSURES {
                if !has(parent) {
                    assert!(children.iter().all(|child| !has(child)), "{} lacks {parent}", m.key);
                    continue;
                }
                let card = GROUPS.iter().find(|g| g.ids.contains(parent)).expect("placed");
                // A model may lack a child (the MPG 271QR QD-OLED X50 has no HDR Brightness); one it has sits here.
                for child in children.iter().filter(|c| has(c)) {
                    assert!(card.ids.contains(child), "{child} shares {parent}'s card");
                    assert_eq!(hdr_disclosure_parent(child), Some(*parent));
                }
            }
        }
        assert_eq!(category_of("hdr_brightness"), Some(Category::Gaming));
    }

    #[test]
    fn modes_hide_what_the_osd_leaves_out() {
        let fps = hidden_in_mode("fps", false);
        assert!(fps("saturation"));
        assert!(!fps("contrast") && !fps("six_axis_r") && !fps("brightness"));

        let bw = hidden_in_mode("black_white", false);
        assert!(bw("saturation") && SIX_AXIS.iter().all(|id| bw(id)));
        assert!(!bw("contrast") && !bw("low_blue_light"));

        // `hdr` is the OSD's sRGB.
        for mode in ["srgb", "adobe_rgb", "display_p3"] {
            let h = hidden_in_mode(mode, false);
            for id in ["contrast", "low_blue_light", "saturation"].into_iter().chain(SIX_AXIS) {
                assert!(h(id), "{mode} hides {id}");
            }
            assert!(!h("color_temperature") && !h("brightness") && !h("gamma"), "{mode}");
        }

        for mode in ["eco", "user", "premium_color", "racing", "rts", "rpg"] {
            let h = hidden_in_mode(mode, false);
            for s in MODELS[0].id.catalog() {
                assert!(!h(s.id), "{mode} hides nothing, not {}", s.id);
            }
        }

        // AI Light Sensor takes over color temperature (with its custom RGB), contrast and Low
        // Blue Light in every mode, on top of the mode's own exclusions.
        for &mode in MODELS[0].id.picture_modes() {
            let h = hidden_in_mode(mode, true);
            for id in ["contrast", "color_temperature", "color_r", "color_g", "color_b", "low_blue_light"] {
                assert!(h(id), "{mode} with the light sensor hides {id}");
            }
            assert!(!h("brightness"), "{mode}");
        }
        assert!(hidden_in_mode("fps", true)("saturation"));
        assert!(!hidden_in_mode("user", false)("color_temperature"));
    }

    #[test]
    fn mode_hiding_names_catalogued_settings_and_modes() {
        assert!(MODELS[0].id.catalog().iter().any(|s| s.id == "ai_light_sensor"));
        for (mode, _) in MODE_HIDDEN {
            assert!(MODELS[0].id.picture_modes().contains(mode), "{mode}");
        }
        for m in MODELS {
            if !menus_known(m.id) {
                continue;
            }
            let has = |id: &str| m.id.catalog().iter().any(|s| s.id == id);
            for (mode, ids) in MODE_HIDDEN {
                if !m.id.picture_modes().contains(mode) {
                    continue;
                }
                for id in *ids {
                    assert!(has(id), "{id}");
                    assert_eq!(category_of(id), Some(Category::Modes), "{id} lives on the Modes page");
                }
            }
            for id in LIGHT_SENSOR_HIDDEN {
                assert!(has(id), "{id}");
                assert_eq!(category_of(id), Some(Category::Modes), "{id} lives on the Modes page");
            }
        }
    }

    #[test]
    fn categories_follow_the_osd_and_each_has_content() {
        assert_eq!(Category::ALL[0], Category::AiNavigator);
        assert_eq!(Category::ALL[6], Category::General);
        for c in Category::ALL {
            assert!(groups(c).next().is_some(), "{c:?} is empty");
        }
        assert_eq!(category_of("mprt"), Some(Category::Gaming), "the OSD's SLMB, second under Gaming Features");
        assert_eq!(category_of("sdr_brightness_mode"), Some(Category::Gaming));
        assert_eq!(category_of("crosshair"), Some(Category::AiNavigator));
    }
}
