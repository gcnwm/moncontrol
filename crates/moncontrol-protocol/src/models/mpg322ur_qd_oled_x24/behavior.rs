//! Interlock rules of the MPG 322UR QD-OLED X24 (`*_Behavior`, `UpdateBehavior`, `UpdateAllBehavior`).
//!
//! These are application-side rules: the app applies them to its profile *before* building
//! the combined write, so they decide what is sent. Ported statement by statement.

use super::fields::{cmd::*, num::*};
use super::mode::Mode;
use super::profile::{ModeList, Profile};

fn mprt(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_value(GAMING_ADAPTIVE_SYNC, 0);
    }
}

/// Shared tail of AdaptiveSync_Behavior and OptixScope_Behavior.
fn release_screen_size_options(p: &mut Profile) {
    if p.value(GAMING_DSC) == 0 {
        p.set_flag(IMAGE_SCREENSIZE_1610, true);
    }
    p.set_flag(IMAGE_SCREENSIZE_245, true);
    p.set_flag(IMAGE_SCREENSIZE_27, true);
    p.set_enabled(IMAGE_SCREEN_SIZE, true);
    p.set_enabled(GAMING_DSC, true);
    p.set_enabled(GLOBAL_HDMICEC, true);
    if matches!(p.value(IMAGE_SCREEN_SIZE), 3 | 7 | 8) {
        p.set_value(IMAGE_SCREEN_SIZE, 0);
    }
}

fn adaptive_sync(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_value(PERFESSIONAL_IMAGE_ANTI_BLUR, 0);
        p.set_value(GAMING_OPTIX_SCOPE, 0);
        p.set_value(PIPPBP_PIPSWITCH, 0);
        p.set_value(PIPPBP_PBPSWITCH, 0);
        release_screen_size_options(p);
    }
}

fn optix_scope(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_value(GAMING_ADAPTIVE_SYNC, 0);
        p.set_value(PIPPBP_PIPSWITCH, 0);
        p.set_value(PIPPBP_PBPSWITCH, 0);
        release_screen_size_options(p);
    }
}

fn set_pip_size_flags(p: &mut Profile, on: bool) {
    p.set_flag(IMAGE_SCREENSIZE_11, on);
    p.set_flag(IMAGE_SCREENSIZE_1610, on);
    p.set_flag(IMAGE_SCREENSIZE_245, on);
    p.set_flag(IMAGE_SCREENSIZE_27, on);
}

fn pip_switch(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_value(PIPPBP_PBPSWITCH, 0);
        p.set_enabled(GAMING_AI_VISION, true);
        p.set_value(GAMING_ADAPTIVE_SYNC, 0);
        p.set_value(GAMING_OPTIX_SCOPE, 0);
        p.set_value(GLOBAL_HDMICEC, 0);
        p.set_enabled(GLOBAL_HDMICEC, false);
        if matches!(p.value(IMAGE_SCREEN_SIZE), 3 | 5 | 7 | 8) {
            p.set_value(IMAGE_SCREEN_SIZE, 0);
        }
        set_pip_size_flags(p, false);
        p.set_value(GAMING_DSC, 0);
        p.set_enabled(GAMING_DSC, false);
        p.set_enabled(IMAGE_DISPLAY_HDR, false);
    } else if v == 0 {
        set_pip_size_flags(p, true);
        if p.value(PIPPBP_PBPSWITCH) == 0 {
            p.set_enabled(GLOBAL_HDMICEC, true);
            p.set_enabled(GAMING_DSC, true);
            p.set_enabled(IMAGE_DISPLAY_HDR, true);
        }
    }
}

fn pbp_switch(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_value(PIPPBP_PIPSWITCH, 0);
        set_pip_size_flags(p, true);
        p.set_value(GAMING_ADAPTIVE_SYNC, 0);
        p.set_value(GAMING_OPTIX_SCOPE, 0);
        p.set_value(GLOBAL_HDMICEC, 0);
        p.set_enabled(GLOBAL_HDMICEC, false);
        p.set_value(IMAGE_SCREEN_SIZE, 0);
        p.set_enabled(IMAGE_SCREEN_SIZE, false);
        p.set_value(GAMING_DSC, 0);
        p.set_enabled(GAMING_DSC, false);
        p.set_enabled(IMAGE_DISPLAY_HDR, false);
    } else if v == 0 {
        p.set_enabled(IMAGE_SCREEN_SIZE, true);
        if p.value(PIPPBP_PIPSWITCH) == 0 {
            p.set_enabled(GLOBAL_HDMICEC, true);
            p.set_enabled(GAMING_DSC, true);
            p.set_enabled(IMAGE_DISPLAY_HDR, true);
        }
    }
}

fn pbp_custom(p: &mut Profile, v: i32) {
    if v == 2 {
        if p.value(PIPPBP_PBPSWITCH) == 1 {
            p.set_enabled(GAMING_AI_VISION, false);
        }
        if p.value(PIPPBP_PBPSWITCH) == 0 {
            p.set_enabled(GAMING_AI_VISION, true);
        }
    } else if v < 2 {
        p.set_enabled(GAMING_AI_VISION, true);
    }
}

fn dsc(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_value(PIPPBP_PIPSWITCH, 0);
        p.set_value(PIPPBP_PBPSWITCH, 0);
        p.set_enabled(PIPPBP_PIPPBPOFF, false);
        if p.value(IMAGE_SCREEN_SIZE) == 5 {
            p.set_value(IMAGE_SCREEN_SIZE, 0);
        }
        p.set_flag(IMAGE_SCREENSIZE_1610, false);
        p.set_flag(IMAGE_SCREENSIZE_245, true);
        p.set_flag(IMAGE_SCREENSIZE_27, true);
        p.set_enabled(IMAGE_SCREEN_SIZE, true);
        p.set_enabled(GLOBAL_HDMICEC, true);
        p.set_enabled(IMAGE_DISPLAY_HDR, true);
    } else if v == 0 {
        p.set_enabled(PIPPBP_PIPPBPOFF, true);
    }
}

fn screen_size(p: &mut Profile, v: i32) {
    match v {
        3 => {
            p.set_value(PIPPBP_PIPSWITCH, 0);
            p.set_value(PIPPBP_PBPSWITCH, 0);
            p.set_enabled(PIPPBP_PIPPBPOFF, true);
            p.set_value(GAMING_OPTIX_SCOPE, 0);
            p.set_enabled(GLOBAL_HDMICEC, true);
            p.set_value(GAMING_ADAPTIVE_SYNC, 0);
        }
        7 | 8 => {
            p.set_value(PIPPBP_PIPSWITCH, 0);
            p.set_value(PIPPBP_PBPSWITCH, 0);
            p.set_enabled(PIPPBP_PIPPBPOFF, true);
            p.set_value(GAMING_OPTIX_SCOPE, 0);
            p.set_flag(IMAGE_SCREENSIZE_11, true);
            p.set_enabled(IMAGE_SCREEN_SIZE, true);
            p.set_enabled(GLOBAL_HDMICEC, true);
            p.set_value(GAMING_ADAPTIVE_SYNC, 0);
        }
        5 => {
            p.set_value(PIPPBP_PIPSWITCH, 0);
            p.set_value(PIPPBP_PBPSWITCH, 0);
            p.set_enabled(PIPPBP_PIPPBPOFF, true);
            p.set_flag(IMAGE_SCREENSIZE_11, true);
            p.set_enabled(IMAGE_SCREEN_SIZE, true);
            p.set_enabled(GLOBAL_HDMICEC, true);
            p.set_value(GAMING_ADAPTIVE_SYNC, 0);
            p.set_value(GAMING_DSC, 0);
        }
        _ => {}
    }
}

const SIX_AXIS: [super::fields::Cmd; 6] = [
    IMAGE_SIX_AXIS_COLOR_R,
    IMAGE_SIX_AXIS_COLOR_G,
    IMAGE_SIX_AXIS_COLOR_B,
    IMAGE_SIX_AXIS_COLOR_C,
    IMAGE_SIX_AXIS_COLOR_M,
    IMAGE_SIX_AXIS_COLOR_Y,
];

/// `Mode_Behavior(profile, modeIndex)`.
fn mode(p: &mut Profile, index: i32) {
    // (index + 48) as byte, then ConvertUARTToMode(135, byte).
    let m = Mode::from_uart((index + 48) as u8);
    match m {
        Mode::Fps => p.set_enabled(IMAGE_SATURATION, false),
        Mode::Srgb | Mode::AdobeRgb | Mode::DisplayP3 => {
            p.set_value(GAMING_AILIGHT_SENSOR, 0);
            p.set_enabled(GAMING_AILIGHT_SENSOR, false);
            p.set_value(GAMING_AIBRIGHTNESS, 0);
            p.set_enabled(GAMING_AIBRIGHTNESS, false);
            p.set_enabled(IMAGE_CONTRAST, false);
            p.set_enabled(IMAGE_SATURATION, false);
            for c in SIX_AXIS {
                p.set_enabled(c, false);
            }
            p.set_flag(IMAGE_COLOR_TEMPERATURE_CUSTOM_ENABLE, false);
        }
        Mode::BlackWhite => {
            p.set_enabled(IMAGE_SATURATION, false);
            for c in SIX_AXIS {
                p.set_enabled(c, false);
            }
        }
        _ => {
            p.set_enabled(GAMING_AILIGHT_SENSOR, true);
            p.set_enabled(GAMING_AIBRIGHTNESS, true);
            if p.value(GAMING_AILIGHT_SENSOR) == 0 {
                p.set_enabled(IMAGE_CONTRAST, true);
            }
            p.set_enabled(IMAGE_SATURATION, true);
            for c in SIX_AXIS {
                p.set_enabled(c, true);
            }
            p.set_flag(IMAGE_COLOR_TEMPERATURE_CUSTOM_ENABLE, true);
        }
    }
}

fn ai_light_sensor(p: &mut Profile, modes: &mut ModeList, v: i32) {
    if v == 1 {
        p.set_enabled(IMAGE_CONTRAST, false);
        p.set_enabled(IMAGE_COLOR_TEMPERAUTER, false);
        p.set_enabled(PERFESSIONAL_EYE_CARE, false);
        modes.set(Mode::Srgb, false);
        modes.set(Mode::DisplayP3, false);
        modes.set(Mode::AdobeRgb, false);
    } else {
        if !matches!(p.mode, Mode::Srgb | Mode::AdobeRgb | Mode::DisplayP3) {
            p.set_enabled(IMAGE_CONTRAST, true);
        }
        p.set_enabled(IMAGE_COLOR_TEMPERAUTER, true);
        p.set_enabled(PERFESSIONAL_EYE_CARE, true);
        modes.set(Mode::Srgb, true);
        modes.set(Mode::DisplayP3, true);
        modes.set(Mode::AdobeRgb, true);
    }
}

fn ai_brightness(p: &mut Profile, v: i32) {
    if v == 1 || v == 2 {
        p.set_value(GAMING_AICARE_SENSOR_ADAPTIVE_DIM, 0);
        p.set_enabled(IMAGE_BRIGHTNESS, false);
    } else if v == 0 {
        p.set_enabled(IMAGE_BRIGHTNESS, true);
    }
}

fn adaptive_dim(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_value(GAMING_AIBRIGHTNESS, 0);
        p.set_enabled(IMAGE_BRIGHTNESS, true);
    }
}

const PRESENCE_CHILDREN: [super::fields::Cmd; 5] = [
    GAMING_AICARE_SENSOR_LO_L,
    GAMING_LOLTIME_SETTING,
    GAMING_AICARE_SENSOR_WO_A,
    GAMING_WOATIME_SETTING,
    GAMING_AICARE_SENSOR_ADAPTIVE_DIM,
];

fn ai_care_sensor(p: &mut Profile, v: i32) {
    if v == 1 {
        p.set_enabled(GAMING_AICARE_SENSOR_ACTIVE_MODE, true);
        if p.value(GAMING_AICARE_SENSOR_ACTIVE_MODE) == 1 {
            for c in PRESENCE_CHILDREN {
                p.set_enabled(c, true);
            }
        }
    } else if v == 0 {
        p.set_enabled(GAMING_AICARE_SENSOR_ACTIVE_MODE, false);
        for c in PRESENCE_CHILDREN {
            p.set_enabled(c, false);
        }
    }
}

fn ai_care_sensor_active_mode(p: &mut Profile, v: i32) {
    if v == 1 {
        if p.value(GAMING_AICARE_SENSOR) == 1 {
            for c in PRESENCE_CHILDREN {
                p.set_enabled(c, true);
            }
        }
    } else if v == 0 {
        for c in PRESENCE_CHILDREN {
            p.set_enabled(c, false);
        }
    }
}

/// `UpdateBehavior(profile, commandType, modeList, value)`: dispatch on the CommandType
/// enum value of the field that changed.
pub fn update_behavior(p: &mut Profile, modes: &mut ModeList, command_type: u16, v: i32) {
    match command_type {
        10 => adaptive_sync(p, v),
        11 => screen_size(p, v),
        14 => mprt(p, v),
        50 => mode(p, v),
        94 => optix_scope(p, v),
        98 => pbp_custom(p, v),
        148 => dsc(p, v),
        173 => ai_care_sensor(p, v),
        174 => ai_care_sensor_active_mode(p, v),
        179 => adaptive_dim(p, v),
        180 => ai_brightness(p, v),
        182 => ai_light_sensor(p, modes, v),
        185 => pip_switch(p, v),
        186 => pbp_switch(p, v),
        _ => {}
    }
}

/// `UpdateAllBehavior(profile, modeList)`: run every rule with the current values, in app order.
pub fn update_all_behavior(p: &mut Profile, modes: &mut ModeList) {
    let v = p.value(PERFESSIONAL_IMAGE_ANTI_BLUR);
    mprt(p, v);
    let v = p.value(IMAGE_SCREEN_SIZE);
    screen_size(p, v);
    let v = p.value(GAMING_ADAPTIVE_SYNC);
    adaptive_sync(p, v);
    let v = p.value(GAMING_OPTIX_SCOPE);
    optix_scope(p, v);
    let v = p.value(PIPPBP_PIPSWITCH);
    pip_switch(p, v);
    let v = p.value(PIPPBP_PBPSWITCH);
    pbp_switch(p, v);
    let v = p.value(PIPPBP_PBPMODE);
    pbp_custom(p, v);
    let v = p.value(GAMING_DSC);
    dsc(p, v);
    let idx = p.mode.index();
    mode(p, idx);
    let v = p.value(GAMING_AILIGHT_SENSOR);
    ai_light_sensor(p, modes, v);
    let v = p.value(GAMING_AIBRIGHTNESS);
    ai_brightness(p, v);
    let v = p.value(GAMING_AICARE_SENSOR_ADAPTIVE_DIM);
    adaptive_dim(p, v);
    let v = p.value(GAMING_AICARE_SENSOR);
    ai_care_sensor(p, v);
    let v = p.value(GAMING_AICARE_SENSOR_ACTIVE_MODE);
    ai_care_sensor_active_mode(p, v);
}
