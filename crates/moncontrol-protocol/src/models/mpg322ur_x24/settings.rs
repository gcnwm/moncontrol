//! The public, safety-filtered setting catalog of the MPG322UR X24.
//!
//! Only settings listed here can be read or written through the API. Each entry fixes the
//! legal value domain (from `research/x24-field-domains.csv`: device-observed values or
//! values the application UI offers), a risk tier, and whether the app's UI exposes it.
//! Anything not listed (KVM masks, input source, PBP, hotkey bindings, OSD rotate, reserved
//! bytes, action buttons) cannot be written through this crate's high-level API.
//!
//! [`SETTINGS`] (model-independent description) and [`TARGETS`] (where the value lives in
//! the MPG322UR X24 profile) are parallel: entry `i` of one describes entry `i` of the other.

use std::ops::Range;

use super::codec::{self, Payload};
use super::fields::{cmd::*, num::*, Cmd, Num};
use super::profile::Profile;
use crate::catalog::{Domain, Evidence, Risk, SettingInfo};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Cmd(Cmd),
    Num(Num),
}

const ON_OFF: Domain = Domain::Bool;
const PCT: Domain = Domain::Range { min: 0, max: 100 };
/// Six-axis color sliders: device default 50, MSI's `FPS` preset writes `six_axis_g = 90`
/// (verified live on macOS 2026-11-14); limit to 0..90 observed in app presets.
const SIX_AXIS_SLIDER: Domain = Domain::Range { min: 0, max: 90 };
const POS_SCREEN: Domain = Domain::Position { max: 3840 };
const POS_OSD: Domain = Domain::Position { max: 100 };

const CORNER4: &[(i32, &str)] = &[(0, "Top left"), (1, "Top right"), (2, "Bottom left"), (3, "Bottom right"), (4, "Custom")];
const LEVEL4: &[(i32, &str)] = &[(0, "Level 1"), (1, "Level 2"), (2, "Level 3"), (3, "Level 4")];

/// Expands a list of `s!(id, label, group, target, domain, risk, evidence, ui_offset, notes)`
/// rows into the parallel [`SETTINGS`] and [`TARGETS`] tables.
macro_rules! table {
    ($( s!($id:literal, $label:literal, $group:literal, $t:expr, $d:expr, $r:ident, $e:ident, $off:literal, $notes:literal) ),* $(,)?) => {
        pub static SETTINGS: &[SettingInfo] = &[$(
            SettingInfo { id: $id, label: $label, group: $group, domain: $d, risk: Risk::$r, evidence: Evidence::$e, ui_offset: $off, notes: $notes }
        ),*];
        pub static TARGETS: &[Target] = &[$( $t ),*];
    };
}
use Target::{Cmd as C, Num as N};

table! {
    // ---- Image ----
    s!("brightness", "Brightness", "image", C(IMAGE_BRIGHTNESS), PCT, Safe, EndpointsObserved, 0, "Disabled while AI Brightness is Auto/Custom; in HDR the device mirrors HDR brightness."),
    s!("contrast", "Contrast", "image", C(IMAGE_CONTRAST), PCT, Safe, UiDomain, 0, "Disabled while AI Light Sensor is on and in sRGB/AdobeRGB/DisplayP3 modes."),
    s!("sharpness", "Sharpness", "image", C(IMAGE_SHARPNESS), Domain::Range { min: 0, max: 5 }, Safe, UiDomain, 0, ""),
    s!("image_enhancement", "Image Enhancement", "image", C(PERFESSIONAL_CONTRAST_ENHANCE),
        Domain::Enum { options: &[(0, "Off"), (1, "Level 1"), (2, "Level 2"), (3, "Level 3"), (4, "Level 4"), (5, "Level 5")] }, Safe, AllValuesObserved, 0, ""),
    s!("color_temperature", "Color Temperature", "image", C(IMAGE_COLOR_TEMPERAUTER),
        Domain::Enum { options: &[(0, "5000K"), (1, "6500K"), (2, "7500K"), (3, "9300K"), (4, "10000K"), (5, "Custom")] }, Safe, AllValuesObserved, 0, ""),
    s!("color_r", "Custom Color R", "image", C(IMAGE_COLOR_R), PCT, Safe, EndpointsObserved, 0, "Only effective with Color Temperature = Custom."),
    s!("color_g", "Custom Color G", "image", C(IMAGE_COLOR_G), PCT, Safe, EndpointsObserved, 0, "Only effective with Color Temperature = Custom."),
    s!("color_b", "Custom Color B", "image", C(IMAGE_COLOR_B), PCT, Safe, EndpointsObserved, 0, "Only effective with Color Temperature = Custom."),
    s!("low_blue_light", "Low Blue Light", "image", C(PERFESSIONAL_EYE_CARE), ON_OFF, Safe, AllValuesObserved, 0, ""),
    // 0..=100: the OSD offers 0-100, and Saturation 100 set on the OSD reads back as 100 at
    // offset 81 (operator, User mode, HDR off, 2026-11-28). GI's own slider stops at 70.
    s!("saturation", "Saturation", "image", C(IMAGE_SATURATION), PCT, Safe, UiDomain, 0, ""),
    s!("six_axis_r", "Six-axis Red", "image", C(IMAGE_SIX_AXIS_COLOR_R), SIX_AXIS_SLIDER, Safe, UiDomain, 0, ""),
    s!("six_axis_g", "Six-axis Green", "image", C(IMAGE_SIX_AXIS_COLOR_G), SIX_AXIS_SLIDER, Safe, UiDomain, 0, ""),
    s!("six_axis_b", "Six-axis Blue", "image", C(IMAGE_SIX_AXIS_COLOR_B), SIX_AXIS_SLIDER, Safe, UiDomain, 0, ""),
    s!("six_axis_c", "Six-axis Cyan", "image", C(IMAGE_SIX_AXIS_COLOR_C), SIX_AXIS_SLIDER, Safe, UiDomain, 0, ""),
    s!("six_axis_m", "Six-axis Magenta", "image", C(IMAGE_SIX_AXIS_COLOR_M), SIX_AXIS_SLIDER, Safe, UiDomain, 0, ""),
    s!("six_axis_y", "Six-axis Yellow", "image", C(IMAGE_SIX_AXIS_COLOR_Y), SIX_AXIS_SLIDER, Safe, UiDomain, 0, ""),
    s!("gamma", "Gamma", "image", C(IMAGE_GAMMA),
        Domain::Enum { options: &[(0, "Native"), (1, "1.8"), (2, "2.0"), (3, "2.2"), (4, "2.4"), (5, "2.6")] }, Safe, AllValuesObserved, 0, ""),
    s!("sdr_brightness_mode", "SDR Brightness", "image", C(GAMING_SDRBRIGHTNESS),
        Domain::Enum { options: &[(0, "Dynamic"), (1, "Uniform")] }, Safe, AllValuesObserved, 0, "Disabled while HDR is on."),
    s!("hdr_brightness", "HDR Brightness", "image", C(IMAGE_HDRBRIGHTNESS), PCT, Safe, EndpointsObserved, 0, "Only active while Windows HDR is on."),
    s!("display_hdr", "Display HDR", "image", C(IMAGE_DISPLAY_HDR),
        Domain::Enum { options: &[(0, "True Black 500"), (1, "Peak 1000 nits"), (2, "EOTF Boost")] }, Safe, AllValuesObserved, 0,
        "Custom curve modes (3/4) are excluded: their curve write was never tested."),
    s!("corner_uniformity", "Corner Uniformity", "image", C(GAMING_CORNER_UNIFORMITY), Domain::Enum { options: LEVEL4 }, Safe, AllValuesObserved, 1, "UI level 1..4 = protocol 0..3."),
    // 24.5" / 27" (7 / 8): the OSD reads back offset 70 = 0x37 / 0x38 with status 39 / 40 at 0x31
    // (research/captures/gi-capture-2026-11-29/flicker-screensize/RESULT.md, 2026-11-29), and
    // `set screen_size 7` / `8 --apply` verified on the monitor (operator, SDR, 2026-12-04;
    // research/docs/GI_PARITY.md), with Adaptive-Sync forced off and refused in HDR as planned.
    s!("screen_size", "Screen Size", "image", C(IMAGE_SCREEN_SIZE),
        Domain::Enum { options: &[(0, "Auto"), (1, "4:3"), (2, "16:9"), (5, "16:10 (forced)"), (7, "24.5\""), (8, "27\"")] }, SideEffects, AllValuesObserved, 0,
        "Screen blanks briefly while the scaler re-syncs; 24.5\"/27\" blank for about 6-10 s and reconnect the signal, and the host may come back at 60 Hz. 16:10 and 24.5\"/27\" turn Adaptive-Sync off and it is not restored automatically. 24.5\"/27\" are unavailable while HDR is on. 1:1/21:9/32:9 are blocked (hidden or greyed in the app)."),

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
    s!("alarm_clock_min_1", "Alarm Slot 1: Minutes", "gaming", N(GAMING_GAME_MIN_TIME1), Domain::Range { min: 0, max: 99 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_sec_1", "Alarm Slot 1: Seconds", "gaming", N(GAMING_GAME_SEC_TIME1), Domain::Range { min: 0, max: 59 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_min_2", "Alarm Slot 2: Minutes", "gaming", N(GAMING_GAME_MIN_TIME2), Domain::Range { min: 0, max: 99 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_sec_2", "Alarm Slot 2: Seconds", "gaming", N(GAMING_GAME_SEC_TIME2), Domain::Range { min: 0, max: 59 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_min_3", "Alarm Slot 3: Minutes", "gaming", N(GAMING_GAME_MIN_TIME3), Domain::Range { min: 0, max: 99 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_sec_3", "Alarm Slot 3: Seconds", "gaming", N(GAMING_GAME_SEC_TIME3), Domain::Range { min: 0, max: 59 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_min_4", "Alarm Slot 4: Minutes", "gaming", N(GAMING_GAME_MIN_TIME4), Domain::Range { min: 0, max: 99 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_sec_4", "Alarm Slot 4: Seconds", "gaming", N(GAMING_GAME_SEC_TIME4), Domain::Range { min: 0, max: 59 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_position", "Alarm Clock Position", "gaming", C(GAMING_GAME_TIMER_COUNTER_LOC), Domain::Enum { options: CORNER4 }, Safe, UiDomain, 0, ""),
    s!("alarm_clock_x", "Alarm Clock X", "gaming", N(GAMING_ALARM_CLOCK_PX), Domain::Position { max: 298 }, Safe, UiDomain, 0, "Only active when Alarm Clock is on and Position is Custom."),
    s!("alarm_clock_y", "Alarm Clock Y", "gaming", N(GAMING_ALARM_CLOCK_PY), Domain::Position { max: 114 }, Safe, UiDomain, 0, "Only active when Alarm Clock is on and Position is Custom."),
    s!("refresh_rate_overlay", "Refresh Rate Overlay", "gaming", C(GAMING_FPSCOUNTER), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("refresh_rate_position", "Refresh Rate Position", "gaming", C(GAMING_FPSCOUNTER_LOC), Domain::Enum { options: CORNER4 }, Safe, AllValuesObserved, 0, ""),
    s!("refresh_rate_x", "Refresh Rate X", "gaming", N(GAMING_REFRESH_RATE_PX), Domain::Position { max: 304 }, Safe, UiDomain, 0, "Only active when Refresh Rate Overlay is on and Position is Custom."),
    s!("refresh_rate_y", "Refresh Rate Y", "gaming", N(GAMING_REFRESH_RATE_PY), Domain::Position { max: 114 }, Safe, UiDomain, 0, "Only active when Refresh Rate Overlay is on and Position is Custom."),

    // ---- PIP ----
    s!("pip", "PIP", "pip", C(PIPPBP_PIPSWITCH), ON_OFF, SideEffects, AllValuesObserved, 0,
        "Turning on switches Adaptive-Sync, Optix Scope, HDMI CEC and DSC off and disables Display HDR; Adaptive-Sync is not restored when PIP closes."),
    s!("pip_size", "PIP Size", "pip", C(PIPPBP_PIPSIZE), Domain::Enum { options: &[(0, "Small"), (1, "Medium"), (2, "Large")] }, Safe, AllValuesObserved, 0, ""),
    s!("pip_ratio", "PIP Ratio", "pip", C(PIPPBP_PIPRATIO), Domain::Enum { options: &[(0, "Auto"), (1, "Full screen")] }, Safe, AllValuesObserved, 0, ""),
    s!("pip_position", "PIP Position", "pip", C(PIPPBP_PIPLOC), Domain::Enum { options: CORNER4 }, Safe, AllValuesObserved, 0, ""),
    s!("pip_x", "PIP X", "pip", N(PIPPBP_PIPPX), Domain::Position { max: 100 }, Safe, UiDomain, 0, "Only active when PIP is on and Position is Custom."),
    s!("pip_y", "PIP Y", "pip", N(PIPPBP_PIPPY), Domain::Position { max: 100 }, Safe, UiDomain, 0, "Only active when PIP is on and Position is Custom."),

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
    s!("multi_icon_detection", "Multi Icon Detection", "oled_care", C(MSIOLEDCARE_MULTI_ICON_DETECTION), ON_OFF, Safe, AllValuesObserved, 0, "Off reduces burn-in protection."),
    s!("multi_icon_level", "Multi Icon: Reducing Level", "oled_care", C(MSIOLEDCARE_MULTI_ICON_DETECTION_REDUCING_LEVEL),
        Domain::Enum { options: &[(0, "Level 1"), (1, "Level 2"), (2, "Level 3")] }, Safe, AllValuesObserved, 1, "UI level 1..3 = protocol 0..2."),
    s!("auto_dim", "Auto DIM Control", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("auto_dim_start", "Auto DIM: Starting Speed", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL_STARTING_SPEED), Domain::Enum { options: &[(0, "Slow"), (1, "Fast")] }, Safe, AllValuesObserved, 0, ""),
    s!("auto_dim_reduce", "Auto DIM: Reducing Speed", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_SPEED), Domain::Enum { options: &[(0, "Slow"), (1, "Fast")] }, Safe, AllValuesObserved, 0, ""),
    s!("auto_dim_level", "Auto DIM: Reducing Level", "oled_care", C(MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_LEVEL), Domain::Range { min: 0, max: 5 }, Safe, EndpointsObserved, 1, "UI level 1..6 = protocol 0..5."),

    // ---- AI / presence ----
    s!("ai_brightness", "AI Brightness", "ai", C(GAMING_AIBRIGHTNESS), Domain::Enum { options: &[(0, "Off"), (1, "Auto"), (2, "Custom")] }, SideEffects, AllValuesObserved, 0,
        "Auto/Custom takes over manual brightness and switches Adaptive Dim off."),
    s!("ai_brightness_custom", "AI Brightness Level", "ai", C(GAMING_AIBRIGHTNESS_CUSTOM), PCT, Safe, UiDomain, 0, "Only active when AI Brightness is Custom."),
    s!("ai_light_sensor", "AI Light Sensor", "ai", C(GAMING_AILIGHT_SENSOR), ON_OFF, SideEffects, AllValuesObserved, 0,
        "On forces Color Temperature to Custom and disables Contrast, Low Blue Light and the sRGB/AdobeRGB/DisplayP3 modes."),

    // ---- System ----
    s!("osd_transparency", "OSD Transparency", "system", C(GLOBAL_TRANSPARENCY), Domain::Range { min: 0, max: 5 }, Safe, EndpointsObserved, 0, ""),
    s!("osd_timeout", "OSD Timeout", "system", C(GLOBAL_OSDTIMER_OUT),
        Domain::Enum { options: &[(5, "5 s"), (10, "10 s"), (15, "15 s"), (20, "20 s"), (25, "25 s"), (30, "30 s")] }, Safe, AllValuesObserved, 0, ""),
    s!("osd_x", "OSD Position X", "system", N(GLOBAL_OSDPOSITION_X), POS_OSD, Safe, UiDomain, 0, ""),
    s!("osd_y", "OSD Position Y", "system", N(GLOBAL_OSDPOSITION_Y), POS_OSD, Safe, UiDomain, 0, ""),
    s!("info_on_screen", "Info On Screen", "system", C(GLOBAL_INFORMATION), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("power_led", "Power LED", "system", C(GLOBAL_POWER_LED), ON_OFF, Safe, AllValuesObserved, 0, ""),
    s!("rgb_led", "RGB LED", "system", C(GLOBAL_MYSTIC_LIGHT), ON_OFF, Safe, AllValuesObserved, 0, "Basic monitor LED switch (Glow Sync excluded); RGB effects are managed separately."),
    s!("rgb_brightness", "RGB Brightness", "system", C(GLOBAL_RGBBRIGHTNESS), Domain::Enum { options: &[(20, "20%"), (40, "40%"), (60, "60%"), (80, "80%"), (100, "100%")] }, Safe, UiDomain, 0, "Only active when RGB LED is on."),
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
    // Both 0 (x24-presence-monitor) and 1 (x24-presence-adaptive-dim-on) observed via GI UI;
    // left out of PROTECTED_OFFSETS so ai_brightness Auto/Custom can clear offset 28.
    s!("adaptive_dim", "Adaptive Dim", "blocked", C(GAMING_AICARE_SENSOR_ADAPTIVE_DIM), ON_OFF, Blocked, AllValuesObserved, 0,
        "Part of Presence Sensing (AI Care Sensor); read-only here, except AI Brightness Auto/Custom turns it off."),
    s!("mode", "Picture Mode", "blocked", C(CUR_MODE),
        Domain::Enum { options: &[(0, "ECO"), (1, "User"), (2, "Premium Color"), (3, "FPS"), (4, "Racing"), (5, "RTS"), (6, "RPG"), (7, "Black White"), (8, "sRGB"), (9, "AdobeRGB"), (10, "DisplayP3")] },
        Blocked, UiDomain, 0, "Single-byte writes are refused; switch with ModelId::plan_switch_mode and a stored profile."),
}

pub fn find(id: &str) -> Option<(&'static SettingInfo, Target)> {
    SETTINGS.iter().position(|s| s.id == id).map(|i| (&SETTINGS[i], TARGETS[i]))
}

/// Whether the status report offers Screen Size option `v` (flags parsed from status 32..40).
pub fn screen_size_option_available(p: &Profile, v: i32) -> bool {
    let flag = match v {
        0 => IMAGE_SCREENSIZE_AUTO,
        1 => IMAGE_SCREENSIZE_43,
        2 => IMAGE_SCREENSIZE_169,
        3 => IMAGE_SCREENSIZE_11,
        4 => IMAGE_SCREENSIZE_219,
        5 => IMAGE_SCREENSIZE_1610,
        6 => IMAGE_SCREENSIZE_329,
        7 => IMAGE_SCREENSIZE_245,
        8 => IMAGE_SCREENSIZE_27,
        _ => return false,
    };
    p.flag(flag)
}

/// Settings the monitor itself greys out while HDR is on (marked in its OSD): AI Vision, AI
/// Brightness, AI Light Sensor, Optix Scope, SDR Brightness, and the whole PIP/PBP menu, with
/// the children reached only through them. Evidence: the operator's description of the FW
/// `.015` OSD (2026-11-27/28). Refused while HDR is on (see [`refused_in_hdr`]).
pub fn disabled_in_hdr(id: &str) -> bool {
    matches!(
        id,
        "ai_vision"
            | "ai_brightness"
            | "ai_brightness_custom"
            | "ai_light_sensor"
            | "optix_scope"
            | "optix_scope_ratio"
            | "sdr_brightness_mode"
            | "pip"
            | "pip_size"
            | "pip_ratio"
            | "pip_position"
            | "pip_x"
            | "pip_y"
            | "pbp"
    )
}

/// Settings no write may touch while HDR is on: the OSD's HDR-disabled items plus the picture
/// settings GI's HDR path always sends as 0xFF (`codec::hdr_disables`) and the status report
/// disables in every HDR fixture (x24-hdr-on), so no HDR write of them is evidenced.
pub fn refused_in_hdr(id: &str) -> bool {
    disabled_in_hdr(id)
        || matches!(
            id,
            "brightness"
                | "contrast"
                | "color_temperature"
                | "low_blue_light"
                | "saturation"
                | "six_axis_r"
                | "six_axis_g"
                | "six_axis_b"
                | "six_axis_c"
                | "six_axis_m"
                | "six_axis_y"
                | "gamma"
        )
}

/// The settings each picture mode keeps for itself: a mode switch applies these from the stored
/// profile (plus the mode byte) and nothing else; every other setting is global and stays as the
/// device has it. Operator rule, 2026-11-28 (the OSD's picture settings per mode): Brightness,
/// Contrast, Sharpness, Image Enhancement, Color Temperature with its custom R/G/B, Low Blue
/// Light, Saturation, the six Six-Axis Color channels, and Gamma.
pub const MODE_SCOPED: &[&str] = &[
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
];

/// Protocol-level parent-state gates for child settings that have no status byte of their
/// own in `SyncStatusToProfile` and are only active when all parent predicates hold.
pub fn parent_gates(id: &str) -> &'static [(&'static str, i32)] {
    match id {
        "multi_icon_level" => &[("multi_icon_detection", 1)],
        "static_screen_start" | "static_screen_required" | "static_screen_level" => {
            &[("static_screen_detection", 1)]
        }
        "multi_logo_level" => &[("multi_logo_detection", 1)],
        "taskbar_level" => &[("taskbar_detection", 1)],
        "boundary_level" => &[("boundary_detection", 1)],
        "v_split_level" => &[("v_split_detection", 1)],
        "auto_dim_start" | "auto_dim_reduce" | "auto_dim_level" => &[("auto_dim", 1)],
        "pip_size" | "pip_ratio" | "pip_position" => &[("pip", 1)],
        "pip_x" | "pip_y" => &[("pip", 1), ("pip_position", 4)],
        "alarm_clock_x" | "alarm_clock_y" => &[("alarm_clock", 1), ("alarm_clock_position", 4)],
        "refresh_rate_x" | "refresh_rate_y" => {
            &[("refresh_rate_overlay", 1), ("refresh_rate_position", 4)]
        }
        "ai_brightness_custom" => &[("ai_brightness", 2)],
        "rgb_brightness" => &[("rgb_led", 1)],
        _ => &[],
    }
}

/// Byte span of a catalogued target inside the 256-byte combined values report (`5b001q`).
pub fn wire_span(t: Target) -> Range<usize> {
    match t {
        Target::Cmd(GAMING_AICROSSHAIR_SWITCH) => 6..7,
        Target::Cmd(GAMING_CROSSHAIR) => 7..8,
        Target::Cmd(GAMING_AICROSSHAIR_COLOR) => 8..9,
        Target::Cmd(GAMING_AICROSSHAIR_ICON_SIZE) => 12..13,
        Target::Num(GAMING_SCREEN_ASSISTANCE_PX) => 13..17,
        Target::Num(GAMING_SCREEN_ASSISTANCE_PY) => 17..21,
        Target::Cmd(GAMING_AI_VISION) => 21..22,
        Target::Cmd(GAMING_AICARE_SENSOR) => 22..23,
        Target::Cmd(GAMING_AICARE_SENSOR_ADAPTIVE_DIM) => 28..29,
        Target::Cmd(GAMING_AIBRIGHTNESS) => 29..30,
        Target::Cmd(GAMING_AIBRIGHTNESS_CUSTOM) => 30..31,
        Target::Cmd(GAMING_AILIGHT_SENSOR) => 31..32,
        Target::Cmd(GAMING_KVM_UPSTREAM) => 32..33,
        Target::Cmd(PERFESSIONAL_IMAGE_ANTI_BLUR) => 34..35,
        Target::Cmd(GAMING_OPTIX_SCOPE) => 35..36,
        Target::Cmd(GAMING_OPTIX_SCOPE_RATIO) => 36..37,
        Target::Cmd(IMAGE_DISPLAY_HDR) => 37..38,
        Target::Cmd(GAMING_DSC) => 38..39,
        Target::Cmd(GAMING_ADAPTIVE_SYNC) => 40..41,
        Target::Cmd(GAMING_GAME_TIMER) => 41..42,
        Target::Num(GAMING_GAME_MIN_TIME1) => 42..43,
        Target::Num(GAMING_GAME_SEC_TIME1) => 43..44,
        Target::Num(GAMING_GAME_MIN_TIME2) => 44..45,
        Target::Num(GAMING_GAME_SEC_TIME2) => 45..46,
        Target::Num(GAMING_GAME_MIN_TIME3) => 46..47,
        Target::Num(GAMING_GAME_SEC_TIME3) => 47..48,
        Target::Num(GAMING_GAME_MIN_TIME4) => 48..49,
        Target::Num(GAMING_GAME_SEC_TIME4) => 49..50,
        Target::Num(GAMING_GAME_TIMER_SELECTED_INDEX) => 50..51,
        Target::Cmd(GAMING_GAME_TIMER_COUNTER_LOC) => 51..52,
        Target::Num(GAMING_ALARM_CLOCK_PX) => 52..56,
        Target::Num(GAMING_ALARM_CLOCK_PY) => 56..60,
        Target::Cmd(GAMING_FPSCOUNTER) => 60..61,
        Target::Cmd(GAMING_FPSCOUNTER_LOC) => 61..62,
        Target::Num(GAMING_REFRESH_RATE_PX) => 62..66,
        Target::Num(GAMING_REFRESH_RATE_PY) => 66..70,
        Target::Cmd(IMAGE_SCREEN_SIZE) => 70..71,
        Target::Cmd(CUR_MODE) => 71..72,
        Target::Cmd(IMAGE_BRIGHTNESS) => 72..73,
        Target::Cmd(IMAGE_CONTRAST) => 73..74,
        Target::Cmd(IMAGE_SHARPNESS) => 74..75,
        Target::Cmd(PERFESSIONAL_CONTRAST_ENHANCE) => 75..76,
        Target::Cmd(IMAGE_COLOR_TEMPERAUTER) => 76..77,
        Target::Cmd(IMAGE_COLOR_R) => 77..78,
        Target::Cmd(IMAGE_COLOR_G) => 78..79,
        Target::Cmd(IMAGE_COLOR_B) => 79..80,
        Target::Cmd(PERFESSIONAL_EYE_CARE) => 80..81,
        Target::Cmd(IMAGE_SATURATION) => 81..82,
        Target::Cmd(IMAGE_SIX_AXIS_COLOR_R) => 82..83,
        Target::Cmd(IMAGE_SIX_AXIS_COLOR_G) => 83..84,
        Target::Cmd(IMAGE_SIX_AXIS_COLOR_B) => 84..85,
        Target::Cmd(IMAGE_SIX_AXIS_COLOR_C) => 85..86,
        Target::Cmd(IMAGE_SIX_AXIS_COLOR_M) => 86..87,
        Target::Cmd(IMAGE_SIX_AXIS_COLOR_Y) => 87..88,
        Target::Cmd(IMAGE_GAMMA) => 88..89,
        Target::Cmd(GLOBAL_INPUT_SOURCE) => 89..90,
        Target::Cmd(GLOBAL_TYPE_CPDCHARGE) => 90..91,
        Target::Cmd(GLOBAL_AUTOSCAN) => 91..92,
        Target::Cmd(PIPPBP_PIPSWITCH) => 92..93,
        Target::Cmd(PIPPBP_PIPSIZE) => 94..95,
        Target::Cmd(PIPPBP_PIPRATIO) => 95..96,
        Target::Cmd(PIPPBP_PIPLOC) => 96..97,
        Target::Num(PIPPBP_PIPPX) => 97..101,
        Target::Num(PIPPBP_PIPPY) => 101..105,
        Target::Cmd(PIPPBP_PBPSWITCH) => 107..108,
        Target::Cmd(MSIOLEDCARE_PIXEL_SHIFT) => 113..114,
        Target::Cmd(MSIOLEDCARE_PROTECT_NOTICE) => 114..115,
        Target::Cmd(MSIOLEDCARE_STATIC_SCREEN_DETECTION) => 115..116,
        Target::Cmd(MSIOLEDCARE_STATIC_SCREEN_DETECTION_STARTIN) => 116..117,
        Target::Cmd(MSIOLEDCARE_STATIC_SCREEN_DETECTION_TIMEREQUIRED) => 117..118,
        Target::Cmd(MSIOLEDCARE_STATIC_SCREEN_DETECTION_REDUCING_LEVEL) => 118..119,
        Target::Cmd(MSIOLEDCARE_MULTI_LOGO_DETECTION) => 119..120,
        Target::Cmd(MSIOLEDCARE_MULTI_LOGO_DETECTION_REDUCING_LEVEL) => 120..121,
        Target::Cmd(MSIOLEDCARE_TASKBAR_DETECTION) => 121..122,
        Target::Cmd(MSIOLEDCARE_TASKBAR_DETECTION_REDUCING_LEVEL) => 122..123,
        Target::Cmd(MSIOLEDCARE_BOUNDARY_DETECTION) => 123..124,
        Target::Cmd(MSIOLEDCARE_BOUNDARY_DETECTION_REDUCING_LEVEL) => 124..125,
        Target::Cmd(MSIOLEDCARE_V_SPLIT_DETECTION) => 125..126,
        Target::Cmd(MSIOLEDCARE_V_SPLIT_DETECTION_REDUCING_LEVEL) => 126..127,
        Target::Cmd(MSIOLEDCARE_AUTO_DIMCONTROL) => 127..128,
        Target::Cmd(MSIOLEDCARE_AUTO_DIMCONTROL_STARTING_SPEED) => 128..129,
        Target::Cmd(MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_SPEED) => 129..130,
        Target::Cmd(MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_LEVEL) => 130..131,
        Target::Cmd(GLOBAL_POWER_LED) => 131..132,
        Target::Cmd(GLOBAL_MYSTIC_LIGHT) => 132..133,
        Target::Cmd(GLOBAL_RGBBRIGHTNESS) => 133..134,
        Target::Num(GLOBAL_OSDPOSITION_X) => 134..138,
        Target::Num(GLOBAL_OSDPOSITION_Y) => 138..142,
        Target::Cmd(GLOBAL_TRANSPARENCY) => 143..144,
        Target::Cmd(GLOBAL_OSDTIMER_OUT) => 144..145,
        Target::Cmd(GLOBAL_ULTRA_LOW_POWER) => 145..146,
        Target::Cmd(GLOBAL_HDMICEC) => 146..147,
        Target::Cmd(GLOBAL_INFORMATION) => 151..152,
        Target::Cmd(GAMING_AICROSSHAIR_COLOR_R) => 152..155,
        Target::Cmd(GAMING_AICROSSHAIR_COLOR_G) => 155..158,
        Target::Cmd(GAMING_AICROSSHAIR_COLOR_B) => 158..161,
        Target::Cmd(GAMING_SDRBRIGHTNESS) => 174..175,
        Target::Cmd(GLOBAL_AUDIO_VOLUME) => 176..177,
        Target::Cmd(GLOBAL_AUDIO_MUTE) => 177..178,
        Target::Cmd(MSIOLEDCARE_MULTI_ICON_DETECTION) => 178..179,
        Target::Cmd(MSIOLEDCARE_MULTI_ICON_DETECTION_REDUCING_LEVEL) => 179..180,
        Target::Cmd(IMAGE_HDRBRIGHTNESS) => 180..181,
        Target::Cmd(GAMING_CORNER_UNIFORMITY) => 193..194,
        _ => unreachable!("uncatalogued target {t:?}"),
    }
}

/// Decode a catalogued target directly from the raw device values report (without
/// `SyncDataToProfile` status skipping or clamping).
pub fn raw_wire_value(t: Target, values: &Payload) -> i32 {
    let span = wire_span(t);
    match span.len() {
        1 => codec::undef(values[span.start]),
        3 => {
            codec::undef(values[span.start]) * 100
                + codec::undef(values[span.start + 1]) * 10
                + codec::undef(values[span.start + 2])
        }
        4 => {
            codec::undef(values[span.start]) * 1000
                + codec::undef(values[span.start + 1]) * 100
                + codec::undef(values[span.start + 2]) * 10
                + codec::undef(values[span.start + 3])
        }
        n => unreachable!("unexpected wire span width {n} for {t:?}"),
    }
}
