//! Shared read side for combined-report models with the MPG 322UR QD-OLED X24 field layout.
//! Each reader supplies its own framing, mode map and decoding order. There is no write callback.

use super::mpg322ur_qd_oled_x24::{
    ModeList, Payload, Profile,
    plan::{read_setting, setting_available},
    settings::{self, Target},
};
use crate::catalog::{Domain, Evidence, Risk, SettingInfo, SettingView};
use crate::error::CodecError;
use crate::model::Snapshot;

pub(crate) struct Reader {
    pub catalog: fn() -> &'static [SettingInfo],
    pub modes: &'static [&'static str],
    pub recognized_mode: fn(&Payload) -> Option<&'static str>,
    pub check_values: fn(&Payload) -> Result<(), CodecError>,
    pub check_status: fn(&Payload) -> Result<(), CodecError>,
    pub snapshot: fn(&Payload, &Payload) -> Result<Snapshot, CodecError>,
}

pub(crate) fn snapshot(profile: &Profile, modes: &ModeList, settings: Vec<SettingView>) -> Snapshot {
    Snapshot {
        mode: profile.mode.key(),
        available_modes: modes.iter().filter(|(_, on)| *on).map(|(m, _)| m.key()).collect(),
        settings,
    }
}

// Only fields evidenced by the model's decoder belong in its catalog. Keep these
// groups explicit: new MPG 322UR QD-OLED X24 settings must not appear on other models by default.
pub(super) const COMMON: &[&str] = &[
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
    "six_axis_r",
    "six_axis_g",
    "six_axis_b",
    "six_axis_c",
    "six_axis_m",
    "six_axis_y",
    "gamma",
    "screen_size",
    "adaptive_sync",
    "dsc",
    "ai_vision",
    "crosshair",
    "crosshair_icon",
    "crosshair_color_mode",
    "crosshair_size",
    "crosshair_r",
    "crosshair_g",
    "crosshair_b",
    "crosshair_x",
    "crosshair_y",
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
    "refresh_rate_overlay",
    "refresh_rate_position",
    "refresh_rate_x",
    "refresh_rate_y",
    "pip",
    "pip_size",
    "pip_ratio",
    "pip_position",
    "osd_transparency",
    "osd_timeout",
    "osd_x",
    "osd_y",
    "info_on_screen",
    "power_led",
    "auto_scan",
    "hdmi_cec",
    "ultra_low_power",
    "input_source",
    "type_c_pd_charge",
    "kvm_upstream",
    "pbp",
    "mode",
];
pub(super) const SCOPE: &[&str] = &["optix_scope", "optix_scope_ratio"];
pub(super) const PIP_COORDINATES: &[&str] = &["pip_x", "pip_y"];
pub(super) const AUDIO: &[&str] = &["audio_volume", "audio_mute"];
pub(super) const RGB: &[&str] = &["rgb_led", "rgb_brightness"];
pub(super) const SENSORS: &[&str] =
    &["ai_brightness", "ai_brightness_custom", "ai_light_sensor", "presence_sensing", "adaptive_dim"];
pub(super) const OLED_CARE: &[&str] = &[
    "pixel_shift",
    "protect_notice",
    "static_screen_detection",
    "multi_logo_detection",
    "taskbar_detection",
    "boundary_detection",
    "auto_dim",
];
pub(super) const OLED_LEVELS: &[&str] = &[
    "static_screen_start",
    "static_screen_required",
    "static_screen_level",
    "multi_logo_level",
    "taskbar_level",
    "boundary_level",
    "v_split_detection",
    "v_split_level",
    "auto_dim_start",
    "auto_dim_reduce",
    "auto_dim_level",
];
pub(super) const MULTI_ICON: &[&str] = &["multi_icon_detection", "multi_icon_level"];

/// GI's GetModeList for MAG models 144, 147 and 153 skips Premium Color and Adobe RGB.
pub(super) const MAG_MODES: [&str; 9] =
    ["eco", "user", "fps", "racing", "rts", "rpg", "black_white", "srgb", "display_p3"];
pub(super) const MAG_MODE_DOMAIN: Domain = Domain::Enum {
    options: &[
        (0, "ECO"),
        (1, "User"),
        (3, "FPS"),
        (4, "Racing"),
        (5, "RTS"),
        (6, "RPG"),
        (7, "Black White"),
        (8, "sRGB"),
        (10, "DisplayP3"),
    ],
};

pub(super) struct Catalog {
    pub settings: Vec<SettingInfo>,
    targets: Vec<Target>,
}

// GI 0.1.4.11 UpdateUI_DisplayHDR. MEG X offers Uniform HDR from firmware 24.
// We only name reported values here, without assuming a firmware version.
pub(super) const HDR_1300: &[(i32, &str)] = &[
    (0, "True Black 500"),
    (1, "Peak 1300 nits"),
    (2, "EOTF Boost"),
    (3, "Cust. (True Black 500)"),
    (4, "Cust. (Peak 1300)"),
    (5, "Uniform HDR"),
];

impl Catalog {
    pub fn with_options(mut self, id: &str, options: &'static [(i32, &'static str)]) -> Self {
        self.settings.iter_mut().find(|s| s.id == id).expect("setting in read list").domain = Domain::Enum { options };
        self
    }

    pub fn new(groups: &[&[&str]], screen_size: Domain, mode: Option<Domain>) -> Self {
        // Preserve the public catalog order, independent of how the model groups its fields.
        let (settings, targets): (Vec<_>, Vec<_>) = settings::SETTINGS
            .iter()
            .zip(settings::TARGETS)
            .filter(|(s, _)| groups.iter().any(|ids| ids.contains(&s.id)))
            .map(|(s, &target)| {
                let info = SettingInfo {
                    domain: match s.id {
                        "screen_size" => screen_size,
                        "mode" => mode.unwrap_or(s.domain),
                        _ => s.domain,
                    },
                    risk: Risk::Blocked,
                    evidence: Evidence::UiDomain,
                    notes: "",
                    ..s.clone()
                };
                (info, target)
            })
            .unzip();
        assert_eq!(settings.len(), groups.iter().map(|ids| ids.len()).sum::<usize>(), "unknown or duplicate field");
        Self { settings, targets }
    }

    pub fn views(&self, p: &Profile) -> Vec<SettingView> {
        self.views_with(p, |view| view.available)
    }

    pub fn views_with(&self, p: &Profile, available: impl Fn(&SettingView) -> bool) -> Vec<SettingView> {
        self.settings
            .iter()
            .zip(&self.targets)
            .map(|(s, &target)| {
                let value = read_setting(target, p);
                let mut view = SettingView {
                    id: s.id,
                    label: s.label,
                    group: s.group,
                    value,
                    ui_value: value + s.ui_offset,
                    available: setting_available(s.id, target, p),
                    writable: false,
                    risk: s.risk,
                    domain: s.domain,
                    notes: s.notes,
                };
                view.available = available(&view);
                view
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_only_exposes_fields_it_selected() {
        // Other valid targets such as brightness stay out until the reader opts in.
        let catalog = Catalog::new(&[&["contrast"]], Domain::Numeric, None);
        let views = catalog.views(&Profile::new(crate::models::mpg322ur_qd_oled_x24::Mode::User));
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].id, "contrast");
        assert_eq!(views[0].risk, Risk::Blocked);
        assert!(!views[0].writable);
    }
}
