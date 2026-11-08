//! The public, safety-filtered setting catalog.
//!
//! Only settings listed here can be read or written through the API. Each entry fixes the
//! legal value domain (from `research/x24-field-domains.csv`: device-observed values or
//! values the application UI offers), a risk tier, and whether the app's UI exposes it.
//! Anything not listed (KVM masks, input source, PBP, hotkey bindings, OSD rotate, reserved
//! bytes, action buttons) cannot be written through this crate's high-level API.

use crate::fields::{cmd::*, num::*, Cmd, Num};
use serde::Serialize;

/// How a setting change can affect the user.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    /// Picture/OSD preference; fully reversible, no side effects on other settings.
    Safe,
    /// Reversible, but the app's interlock rules change *other* settings (e.g. clears
    /// Adaptive-Sync) or the screen briefly blanks/re-syncs. Requires explicit confirmation.
    SideEffects,
    /// Can disconnect video/control, cut USB-C power, lock the PC, or is untested on this
    /// unit. Never writable through the API.
    Blocked,
}

/// How strongly the value domain is backed by evidence.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Evidence {
    /// Every allowed value was observed on this device after a UI change.
    AllValuesObserved,
    /// End points observed; intermediate values inferred from UI list/slider.
    EndpointsObserved,
    /// Domain taken from the app UI; only some values were observed on the device.
    UiDomain,
}

#[derive(Copy, Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Domain {
    Bool,
    /// Inclusive integer range in *protocol* units.
    Range { min: i32, max: i32 },
    /// Enumerated protocol values with UI labels.
    Enum { options: &'static [(i32, &'static str)] },
    /// 4-digit decimal screen position (0..=9999 encodable); `max` is the safety limit.
    Position { max: i32 },
    /// 0..=255 colour channel (3-digit decimal).
    Color,
}

impl Domain {
    pub fn contains(&self, v: i32) -> bool {
        match *self {
            Domain::Bool => v == 0 || v == 1,
            Domain::Range { min, max } => (min..=max).contains(&v),
            Domain::Enum { options } => options.iter().any(|(x, _)| *x == v),
            Domain::Position { max } => (0..=max).contains(&v),
            Domain::Color => (0..=255).contains(&v),
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub enum Target {
    Cmd(Cmd),
    Num(Num),
}

#[derive(Debug, Serialize)]
pub struct Setting {
    /// Stable API identifier.
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    #[serde(skip)]
    pub target: Target,
    pub domain: Domain,
    pub risk: Risk,
    pub evidence: Evidence,
    /// Protocol value = UI level - `ui_offset` (OLED care levels are 1-based in the UI).
    pub ui_offset: i32,
    /// Human-readable side effects, shown before confirming a write.
    pub notes: &'static str,
}

const ON_OFF: Domain = Domain::Bool;
const PCT: Domain = Domain::Range { min: 0, max: 100 };
/// Six-axis / saturation sliders: device default 50, app presets use 0..70; full range
/// unverified, so limit to what the app's own presets write.
const SLIDER_0_70: Domain = Domain::Range { min: 0, max: 70 };
const POS_SCREEN: Domain = Domain::Position { max: 3840 };
const POS_OSD: Domain = Domain::Position { max: 100 };

const CORNER4: &[(i32, &str)] = &[(0, "Top left"), (1, "Top right"), (2, "Bottom left"), (3, "Bottom right"), (4, "Custom")];
const LEVEL4: &[(i32, &str)] = &[(0, "Level 1"), (1, "Level 2"), (2, "Level 3"), (3, "Level 4")];

macro_rules! s {
    ($id:literal, $label:literal, $group:literal, $t:expr, $d:expr, $r:ident, $e:ident, $off:literal, $notes:literal) => {
        Setting { id: $id, label: $label, group: $group, target: $t, domain: $d, risk: Risk::$r, evidence: Evidence::$e, ui_offset: $off, notes: $notes }
    };
}
use Target::{Cmd as C, Num as N};

pub static SETTINGS: &[Setting] = &[
    // ---- Image ----
    s!("brightness", "Brightness", "image", C(IMAGE_BRIGHTNESS), PCT, Safe, EndpointsObserved, 0, "Disabled while AI Brightness is Auto/Custom; in HDR the device mirrors HDR brightness."),
    s!("contrast", "Contrast", "image", C(IMAGE_CONTRAST), PCT, Safe, UiDomain, 0, "Disabled while AI Light Sensor is on and in HDR/AdobeRGB/DisplayP3 modes."),
    s!("sharpness", "Sharpness", "image", C(IMAGE_SHARPNESS), Domain::Range { min: 0, max: 5 }, Safe, UiDomain, 0, ""),
    s!("image_enhancement", "Image Enhancement", "image", C(PERFESSIONAL_CONTRAST_ENHANCE),
        Domain::Enum { options: &[(0, "Off"), (1, "Level 1"), (2, "Level 2"), (3, "Level 3"), (4, "Level 4"), (5, "Level 5")] }, Safe, AllValuesObserved, 0, ""),
    s!("color_temperature", "Color Temperature", "image", C(IMAGE_COLOR_TEMPERAUTER),
        Domain::Enum { options: &[(0, "5000K"), (1, "6500K"), (2, "7500K"), (3, "9300K"), (4, "10000K"), (5, "Custom")] }, Safe, AllValuesObserved, 0, ""),
    s!("color_r", "Custom Color R", "image", C(IMAGE_COLOR_R), PCT, Safe, EndpointsObserved, 0, "Only effective with Color Temperature = Custom."),
    s!("color_g", "Custom Color G", "image", C(IMAGE_COLOR_G), PCT, Safe, EndpointsObserved, 0, "Only effective with Color Temperature = Custom."),
    s!("color_b", "Custom Color B", "image", C(IMAGE_COLOR_B), PCT, Safe, EndpointsObserved, 0, "Only effective with Color Temperature = Custom."),
    s!("low_blue_light", "Low Blue Light", "image", C(PERFESSIONAL_EYE_CARE), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("saturation", "Saturation", "image", C(IMAGE_SATURATION), SLIDER_0_70, Safe, UiDomain, 0, "Range limited to values the app's presets use."),
    s!("six_axis_r", "Six-axis Red", "image", C(IMAGE_SIX_AXIS_COLOR_R), SLIDER_0_70, Safe, UiDomain, 0, ""),
    s!("six_axis_g", "Six-axis Green", "image", C(IMAGE_SIX_AXIS_COLOR_G), SLIDER_0_70, Safe, UiDomain, 0, ""),
    s!("six_axis_b", "Six-axis Blue", "image", C(IMAGE_SIX_AXIS_COLOR_B), SLIDER_0_70, Safe, UiDomain, 0, ""),
    s!("six_axis_c", "Six-axis Cyan", "image", C(IMAGE_SIX_AXIS_COLOR_C), SLIDER_0_70, Safe, UiDomain, 0, ""),
    s!("six_axis_m", "Six-axis Magenta", "image", C(IMAGE_SIX_AXIS_COLOR_M), SLIDER_0_70, Safe, UiDomain, 0, ""),
    s!("six_axis_y", "Six-axis Yellow", "image", C(IMAGE_SIX_AXIS_COLOR_Y), SLIDER_0_70, Safe, UiDomain, 0, ""),
    s!("gamma", "Gamma", "image", C(IMAGE_GAMMA),
        Domain::Enum { options: &[(0, "Native"), (1, "1.8"), (2, "2.0"), (3, "2.2"), (4, "2.4"), (5, "2.6")] }, Safe, AllValuesObserved, 0, ""),
    s!("sdr_brightness_mode", "SDR Brightness", "image", C(GAMING_SDRBRIGHTNESS),
        Domain::Enum { options: &[(0, "Dynamic"), (1, "Uniform")] }, Safe, AllValuesObserved, 0, "Disabled while HDR is on."),
    s!("hdr_brightness", "HDR Brightness", "image", C(IMAGE_HDRBRIGHTNESS), PCT, Safe, EndpointsObserved, 0, "Only active while Windows HDR is on."),
    s!("display_hdr", "Display HDR", "image", C(IMAGE_DISPLAY_HDR),
        Domain::Enum { options: &[(0, "True Black 500"), (1, "Peak 1000 nits"), (2, "EOTF Boost")] }, Safe, AllValuesObserved, 0,
        "Custom curve modes (3/4) are excluded: their curve write was never tested."),
    s!("corner_uniformity", "Corner Uniformity", "image", C(GAMING_CORNER_UNIFORMITY), Domain::Enum { options: LEVEL4 }, Safe, AllValuesObserved, 1, "UI level 1..4 = protocol 0..3."),
    s!("screen_size", "Screen Size", "image", C(IMAGE_SCREEN_SIZE),
        Domain::Enum { options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (5, "16:10 (forced)")] }, SideEffects, AllValuesObserved, 0,
        "Screen blanks briefly while the scaler re-syncs. 16:10 turns Adaptive-Sync off and it is not restored automatically. 1:1/21:9/32:9/24.5/27 are blocked (hidden or greyed in the app)."),

    // ---- Gaming ----
    s!("adaptive_sync", "Adaptive-Sync", "gaming", C(GAMING_ADAPTIVE_SYNC), ON_OFF, SideEffects, AllValuesObserved, 0, "Turning on switches off MPRT, Optix Scope and PIP."),
    s!("mprt", "MPRT", "gaming", C(PERFESSIONAL_IMAGE_ANTI_BLUR), ON_OFF, SideEffects, AllValuesObserved, 0, "Turning on switches Adaptive-Sync off; it is not restored when MPRT is turned off."),
    s!("dsc", "DSC", "gaming", C(GAMING_DSC), ON_OFF, SideEffects, AllValuesObserved, 0, "Turning on closes PIP and disables Display HDR selection and 16:10."),
    s!("ai_vision", "AI Vision", "gaming", C(GAMING_AI_VISION),
        Domain::Enum { options: &[(0, "Off"), (1, "Level 1"), (2, "Level 2"), (3, "Level 3"), (4, "Level 4"), (5, "Level 5")] }, Safe, AllValuesObserved, 0, ""),
    s!("optix_scope", "Optix Scope", "gaming", C(GAMING_OPTIX_SCOPE), ON_OFF, SideEffects, AllValuesObserved, 0, "Turning on switches Adaptive-Sync and PIP off."),
    s!("optix_scope_ratio", "Optix Scope Ratio", "gaming", C(GAMING_OPTIX_SCOPE_RATIO),
        Domain::Enum { options: &[(0, "x1.5"), (1, "x2.0"), (2, "x2.5"), (3, "x3.0")] }, Safe, AllValuesObserved, 0, ""),
    s!("crosshair", "AI Crosshair", "gaming", C(GAMING_AICROSSHAIR_SWITCH), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("crosshair_icon", "Crosshair Icon", "gaming", C(GAMING_CROSSHAIR), Domain::Range { min: 0, max: 7 }, Safe, EndpointsObserved, 0, "Icon index 0..7 (0 = first, 6 = '+')."),
    s!("crosshair_color_mode", "Crosshair Color", "gaming", C(GAMING_AICROSSHAIR_COLOR), Domain::Enum { options: &[(0, "Adaptive"), (1, "Custom")] }, Safe, AllValuesObserved, 0, ""),
    s!("crosshair_size", "Crosshair Size", "gaming", C(GAMING_AICROSSHAIR_ICON_SIZE), Domain::Enum { options: &[(0, "x0.5"), (1, "x1.0"), (2, "x1.5")] }, Safe, AllValuesObserved, 0, ""),
    s!("crosshair_r", "Crosshair Red", "gaming", C(GAMING_AICROSSHAIR_COLOR_R), Domain::Color, Safe, UiDomain, 0, ""),
    s!("crosshair_g", "Crosshair Green", "gaming", C(GAMING_AICROSSHAIR_COLOR_G), Domain::Color, Safe, UiDomain, 0, ""),
    s!("crosshair_b", "Crosshair Blue", "gaming", C(GAMING_AICROSSHAIR_COLOR_B), Domain::Color, Safe, UiDomain, 0, ""),
    s!("crosshair_x", "Crosshair X", "gaming", N(GAMING_SCREEN_ASSISTANCE_PX), POS_SCREEN, Safe, UiDomain, 0, ""),
    s!("crosshair_y", "Crosshair Y", "gaming", N(GAMING_SCREEN_ASSISTANCE_PY), Domain::Position { max: 2160 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock", "Alarm Clock", "gaming", C(GAMING_GAME_TIMER), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("alarm_clock_preset", "Alarm Clock Preset", "gaming", N(GAMING_GAME_TIMER_SELECTED_INDEX), Domain::Range { min: 1, max: 4 }, Safe, AllValuesObserved, 0, "1-based preset slot."),
    s!("alarm_clock_position", "Alarm Clock Position", "gaming", C(GAMING_GAME_TIMER_COUNTER_LOC), Domain::Enum { options: CORNER4 }, Safe, UiDomain, 0, ""),
    s!("refresh_rate_overlay", "Refresh Rate Overlay", "gaming", C(GAMING_FPSCOUNTER), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("refresh_rate_position", "Refresh Rate Position", "gaming", C(GAMING_FPSCOUNTER_LOC), Domain::Enum { options: CORNER4 }, Safe, AllValuesObserved, 0, ""),

    // ---- PIP ----
    s!("pip", "PIP", "pip", C(PIPPBP_PIPSWITCH), ON_OFF, SideEffects, AllValuesObserved, 0,
        "Turning on switches Adaptive-Sync, Optix Scope, HDMI CEC and DSC off and disables Display HDR; Adaptive-Sync is not restored when PIP closes."),
    s!("pip_size", "PIP Size", "pip", C(PIPPBP_PIPSIZE), Domain::Enum { options: &[(0, "Small"), (1, "Medium"), (2, "Large")] }, Safe, AllValuesObserved, 0, ""),
    s!("pip_ratio", "PIP Ratio", "pip", C(PIPPBP_PIPRATIO), Domain::Enum { options: &[(0, "Auto"), (1, "Full screen")] }, Safe, AllValuesObserved, 0, ""),
    s!("pip_position", "PIP Position", "pip", C(PIPPBP_PIPLOC), Domain::Enum { options: CORNER4 }, Safe, AllValuesObserved, 0, ""),

    // ---- OLED care ----
    s!("pixel_shift", "Pixel Shift", "oled_care", C(MSIOLEDCARE_PIXEL_SHIFT), Domain::Enum { options: &[(0, "Slow"), (1, "Normal"), (2, "Fast")] }, Safe, AllValuesObserved, 0, ""),
    s!("protect_notice", "Panel Protect Notice", "oled_care", C(MSIOLEDCARE_PROTECT_NOTICE), Domain::Enum { options: &[(0, "Auto"), (1, "After 24 hours")] }, Safe, AllValuesObserved, 0, "Only the reminder policy; never starts Panel Protect."),
    s!("static_screen_detection", "Static Screen Detection", "oled_care", C(MSIOLEDCARE_STATIC_SCREEN_DETECTION), ON_OFF, Safe, AllValuesObserved, 0, "Off reduces burn-in protection."),
    s!("static_screen_start", "Static Screen: Starting In", "oled_care", C(MSIOLEDCARE_STATIC_SCREEN_DETECTION_STARTIN), Domain::Enum { options: &[(0, "50 s"), (1, "100 s")] }, Safe, AllValuesObserved, 0, ""),
    s!("static_screen_required", "Static Screen: Time Required", "oled_care", C(MSIOLEDCARE_STATIC_SCREEN_DETECTION_TIMEREQUIRED), Domain::Enum { options: &[(0, "120 s"), (1, "240 s")] }, Safe, AllValuesObserved, 0, ""),
    s!("static_screen_level", "Static Screen: Reducing Level", "oled_care", C(MSIOLEDCARE_STATIC_SCREEN_DETECTION_REDUCING_LEVEL), Domain::Range { min: 0, max: 6 }, Safe, EndpointsObserved, 1, "UI level 1..7 = protocol 0..6."),
    s!("multi_logo_detection", "Multi Logo Detection", "oled_care", C(MSIOLEDCARE_MULTI_LOGO_DETECTION), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("multi_logo_level", "Multi Logo: Reducing Level", "oled_care", C(MSIOLEDCARE_MULTI_LOGO_DETECTION_REDUCING_LEVEL), Domain::Enum { options: LEVEL4 }, Safe, EndpointsObserved, 1, "UI level 1..4 = protocol 0..3."),
    s!("taskbar_detection", "Taskbar Detection", "oled_care", C(MSIOLEDCARE_TASKBAR_DETECTION), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("taskbar_level", "Taskbar: Reducing Level", "oled_care", C(MSIOLEDCARE_TASKBAR_DETECTION_REDUCING_LEVEL), Domain::Enum { options: LEVEL4 }, Safe, EndpointsObserved, 1, "UI level 1..4 = protocol 0..3."),
    s!("boundary_detection", "Boundary Detection", "oled_care", C(MSIOLEDCARE_BOUNDARY_DETECTION), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("boundary_level", "Boundary: Reducing Level", "oled_care", C(MSIOLEDCARE_BOUNDARY_DETECTION_REDUCING_LEVEL), Domain::Enum { options: LEVEL4 }, Safe, EndpointsObserved, 1, "UI level 1..4 = protocol 0..3."),
    s!("v_split_detection", "V-Split Detection", "oled_care", C(MSIOLEDCARE_V_SPLIT_DETECTION), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("v_split_level", "V-Split: Reducing Level", "oled_care", C(MSIOLEDCARE_V_SPLIT_DETECTION_REDUCING_LEVEL), Domain::Enum { options: LEVEL4 }, Safe, EndpointsObserved, 1, "UI level 1..4 = protocol 0..3."),
    s!("multi_icon_level", "Multi Icon: Reducing Level", "oled_care", C(MSIOLEDCARE_MULTI_ICON_DETECTION_REDUCING_LEVEL),
        Domain::Enum { options: &[(0, "Level 1"), (1, "Level 2"), (2, "Level 3")] }, Safe, AllValuesObserved, 1, "UI level 1..3 = protocol 0..2."),
    s!("auto_dim", "Auto DIM Control", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("auto_dim_start", "Auto DIM: Starting Speed", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL_STARTING_SPEED), Domain::Enum { options: &[(0, "Slow"), (1, "Fast")] }, Safe, AllValuesObserved, 0, ""),
    s!("auto_dim_reduce", "Auto DIM: Reducing Speed", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_SPEED), Domain::Enum { options: &[(0, "Slow"), (1, "Fast")] }, Safe, AllValuesObserved, 0, ""),
    s!("auto_dim_level", "Auto DIM: Reducing Level", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_LEVEL), Domain::Range { min: 0, max: 5 }, Safe, EndpointsObserved, 1, "UI level 1..6 = protocol 0..5."),

    // ---- AI / presence ----
    s!("ai_brightness", "AI Brightness", "ai", C(GAMING_AIBRIGHTNESS), Domain::Enum { options: &[(0, "Off"), (1, "Auto"), (2, "Custom")] }, SideEffects, AllValuesObserved, 0,
        "Auto/Custom takes over manual brightness and switches Adaptive Dim off."),
    s!("ai_light_sensor", "AI Light Sensor", "ai", C(GAMING_AILIGHT_SENSOR), ON_OFF, SideEffects, AllValuesObserved, 0,
        "On forces Color Temperature to Custom and disables Contrast, Low Blue Light and the HDR/AdobeRGB/DisplayP3 modes."),

    // ---- System ----
    s!("osd_transparency", "OSD Transparency", "system", C(GLOBAL_TRANSPARENCY), Domain::Range { min: 0, max: 5 }, Safe, EndpointsObserved, 0, ""),
    s!("osd_timeout", "OSD Timeout", "system", C(GLOBAL_OSDTIMER_OUT),
        Domain::Enum { options: &[(5, "5 s"), (10, "10 s"), (15, "15 s"), (20, "20 s"), (25, "25 s"), (30, "30 s")] }, Safe, AllValuesObserved, 0, ""),
    s!("osd_x", "OSD Position X", "system", N(GLOBAL_OSDPOSITION_X), POS_OSD, Safe, UiDomain, 0, ""),
    s!("osd_y", "OSD Position Y", "system", N(GLOBAL_OSDPOSITION_Y), POS_OSD, Safe, UiDomain, 0, ""),
    s!("info_on_screen", "Info On Screen", "system", C(GLOBAL_INFORMATION), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("power_led", "Power LED", "system", C(GLOBAL_POWER_LED), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("auto_scan", "Input Auto Scan", "system", C(GLOBAL_AUTOSCAN), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("hdmi_cec", "HDMI CEC", "system", C(GLOBAL_HDMICEC), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("ultra_low_power", "Ultra Low Power", "system", C(GLOBAL_ULTRA_LOW_POWER), ON_OFF, Safe, AllValuesObserved, 0, "Standby behaviour change; wake path not tested."),
    s!("audio_volume", "Audio Volume", "system", C(GLOBAL_AUDIO_VOLUME), PCT, Safe, EndpointsObserved, 0, ""),
    s!("audio_mute", "Audio Mute", "system", C(GLOBAL_AUDIO_MUTE), ON_OFF, SideEffects, AllValuesObserved, 0, "Unmuting may play audio at the current volume immediately."),

    // ---- Blocked (read-only through the API) ----
    s!("input_source", "Input Source", "blocked", C(GLOBAL_INPUT_SOURCE), Domain::Enum { options: &[(2, "DisplayPort")] }, Blocked, UiDomain, 0,
        "Switching input can drop video and the control link; not tested."),
    s!("type_c_pd_charge", "Type-C PD Charge", "blocked", C(GLOBAL_TYPE_CPDCHARGE), ON_OFF, Blocked, AllValuesObserved, 0, "Cuts USB-C power to a connected laptop."),
    s!("kvm_upstream", "KVM upstream mask", "blocked", C(GAMING_KVM_UPSTREAM), Domain::Range { min: 0, max: 15 }, Blocked, UiDomain, 0,
        "Clearing the DP bit on the active DP input disconnects video. Must stay consistent with the Type-C mask."),
    s!("pbp", "PBP", "blocked", C(PIPPBP_PBPSWITCH), ON_OFF, Blocked, UiDomain, 0, "Enabling PBP garbled the screen on this unit."),
    s!("presence_sensing", "Presence Sensing", "blocked", C(GAMING_AICARE_SENSOR), ON_OFF, Blocked, AllValuesObserved, 0,
        "Blanks/locks the screen when the user is not detected; Lock on Leave can lock the PC session."),
    s!("mode", "Picture Mode", "blocked", C(CUR_MODE),
        Domain::Enum { options: &[(0, "ECO"), (1, "User"), (2, "Premium Color"), (3, "FPS"), (4, "Racing"), (5, "RTS"), (6, "RPG"), (7, "Black White"), (8, "HDR"), (9, "AdobeRGB"), (10, "DisplayP3")] },
        Blocked, UiDomain, 0, "Mode switching loads a different stored profile in the app; not ported."),
];

pub fn find(id: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.id == id)
}
