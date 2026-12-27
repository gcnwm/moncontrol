//! Read-side ports of the MPG 341CQR QD-OLED X36 combined-report functions in Gaming Intelligence
//! 0.1.4.9 (`GamingMonitor...Behavior.Model.MPG341CQR_QD_OLED_X36`):
//!
//! | Rust             | App method            |
//! |------------------|-----------------------|
//! | [`parse_values`] | `SyncDataToProfile`   |
//! | [`parse_status`] | `SyncStatusToProfile` |
//!
//! No write side. In GI's IL the values parser differs from the MPG 322UR QD-OLED X24's only
//! by adding HDMI 2.1 (39) and dropping SDR Brightness (174) and Corner Uniformity (193).
//! All 94 `CheckDataStatusForSync` fields are status-gated. The status parser adds Optix Scope
//! Ratio (25) and `DisplayHDR_Behavior` to the MPG 271QR QD-OLED X50's statements; it never
//! reads 99 or 115. `ConvertFactory.ConvertUARTToMode` uses the same mapping for 137, 135 and 142.

use crate::error::CodecError;
use crate::models::mpg322ur_qd_oled_x24::codec::{
    Payload, STATUS_HEADER, VALUES_HEADER, apply_status, digits3, digits4, parse_status_shared, sync, undef, undef_min,
    undef_sec,
};
use crate::models::mpg322ur_qd_oled_x24::fields::{Cmd, cmd::*, num::*};
use crate::models::mpg322ur_qd_oled_x24::{ModeList, Profile};

/// GI's MPG 341CQR QD-OLED X36 `SetLongCommand` writes the CR at 185. The MPG 322UR QD-OLED X24
/// (197) and MPG 271QR QD-OLED X50 (161) reply with the CR where GI writes it; this is not yet
/// confirmed on the MPG 341CQR QD-OLED X36.
pub const VALUES_CR: usize = 185;
/// Last status byte `SyncStatusToProfile` reads. Where the device puts the status CR on this
/// model is not evidenced, so the check only asks for one after the parsed bytes.
pub const STATUS_LAST_READ: usize = 98;

/// Validate a `5800<00` response payload (header + CR at 185).
pub fn check_values_report(p: &Payload) -> Result<(), CodecError> {
    if &p[..6] != VALUES_HEADER {
        return Err(CodecError::BadHeader { expected: "5b001q" });
    }
    if p[VALUES_CR] != b'\r' {
        return Err(CodecError::MissingTerminator { offset: VALUES_CR });
    }
    Ok(())
}

/// Validate a `5800<10` response payload (header + a CR after the last parsed byte).
pub fn check_status_report(p: &Payload) -> Result<(), CodecError> {
    if &p[..6] != STATUS_HEADER {
        return Err(CodecError::BadHeader { expected: "5b00<1" });
    }
    if !p[STATUS_LAST_READ + 1..].contains(&b'\r') {
        return Err(CodecError::MissingTerminator { offset: STATUS_LAST_READ + 1 });
    }
    Ok(())
}

/// `SyncDataToProfile(profile, values)`.
pub fn parse_values(p: &mut Profile, v: &Payload) -> Result<(), CodecError> {
    if &v[..6] != VALUES_HEADER {
        return Err(CodecError::BadHeader { expected: "5b001q" });
    }
    let s = |p: &mut Profile, c: Cmd, at: usize| sync(p, c, undef(v[at]));

    s(p, GAMING_AICROSSHAIR_SWITCH, 6);
    s(p, GAMING_CROSSHAIR, 7);
    s(p, GAMING_AICROSSHAIR_COLOR, 8);
    s(p, GAMING_AICROSSHAIR_ICON_SIZE, 12);
    p.set_num(GAMING_SCREEN_ASSISTANCE_PX, digits4(v, 13));
    p.set_num(GAMING_SCREEN_ASSISTANCE_PY, digits4(v, 17));
    s(p, GAMING_AI_VISION, 21);
    s(p, GAMING_AICARE_SENSOR, 22);
    if p.value(GAMING_AICARE_SENSOR) == 1 {
        s(p, GAMING_AICARE_SENSOR_ACTIVE_MODE, 23);
    }
    s(p, GAMING_AICARE_SENSOR_WO_A, 24);
    s(p, GAMING_WOATIME_SETTING, 25);
    s(p, GAMING_AICARE_SENSOR_LO_L, 26);
    s(p, GAMING_LOLTIME_SETTING, 27);
    s(p, GAMING_AICARE_SENSOR_ADAPTIVE_DIM, 28);
    s(p, GAMING_AIBRIGHTNESS, 29);
    s(p, GAMING_AIBRIGHTNESS_CUSTOM, 30);
    s(p, GAMING_AILIGHT_SENSOR, 31);
    s(p, GAMING_KVM_UPSTREAM, 32);
    s(p, GAMING_KVM_TYPE_C, 33);
    s(p, PERFESSIONAL_IMAGE_ANTI_BLUR, 34);
    s(p, GAMING_OPTIX_SCOPE, 35);
    s(p, GAMING_OPTIX_SCOPE_RATIO, 36);
    s(p, IMAGE_DISPLAY_HDR, 37);
    s(p, GAMING_DSC, 38);
    s(p, GLOBAL_HDMI2_1, 39);
    s(p, GAMING_ADAPTIVE_SYNC, 40);
    s(p, GAMING_GAME_TIMER, 41);
    p.set_num(GAMING_GAME_MIN_TIME1, undef_min(v[42]));
    p.set_num(GAMING_GAME_SEC_TIME1, undef_sec(v[43]));
    p.set_num(GAMING_GAME_MIN_TIME2, undef_min(v[44]));
    p.set_num(GAMING_GAME_SEC_TIME2, undef_sec(v[45]));
    p.set_num(GAMING_GAME_MIN_TIME3, undef_min(v[46]));
    p.set_num(GAMING_GAME_SEC_TIME3, undef_sec(v[47]));
    p.set_num(GAMING_GAME_MIN_TIME4, undef_min(v[48]));
    p.set_num(GAMING_GAME_SEC_TIME4, undef_sec(v[49]));
    p.set_num(GAMING_GAME_TIMER_SELECTED_INDEX, undef(v[50]));
    s(p, GAMING_GAME_TIMER_COUNTER_LOC, 51);
    p.set_num(GAMING_ALARM_CLOCK_PX, digits4(v, 52));
    p.set_num(GAMING_ALARM_CLOCK_PY, digits4(v, 56));
    s(p, GAMING_FPSCOUNTER, 60);
    s(p, GAMING_FPSCOUNTER_LOC, 61);
    p.set_num(GAMING_REFRESH_RATE_PX, digits4(v, 62));
    p.set_num(GAMING_REFRESH_RATE_PY, digits4(v, 66));
    s(p, IMAGE_SCREEN_SIZE, 70);
    s(p, CUR_MODE, 71);
    s(p, IMAGE_BRIGHTNESS, 72);
    s(p, IMAGE_CONTRAST, 73);
    s(p, IMAGE_SHARPNESS, 74);
    s(p, PERFESSIONAL_CONTRAST_ENHANCE, 75);
    s(p, IMAGE_COLOR_TEMPERAUTER, 76);
    s(p, IMAGE_COLOR_R, 77);
    s(p, IMAGE_COLOR_G, 78);
    s(p, IMAGE_COLOR_B, 79);
    s(p, PERFESSIONAL_EYE_CARE, 80);
    s(p, IMAGE_SATURATION, 81);
    s(p, IMAGE_SIX_AXIS_COLOR_R, 82);
    s(p, IMAGE_SIX_AXIS_COLOR_G, 83);
    s(p, IMAGE_SIX_AXIS_COLOR_B, 84);
    s(p, IMAGE_SIX_AXIS_COLOR_C, 85);
    s(p, IMAGE_SIX_AXIS_COLOR_M, 86);
    s(p, IMAGE_SIX_AXIS_COLOR_Y, 87);
    s(p, IMAGE_GAMMA, 88);
    s(p, GLOBAL_INPUT_SOURCE, 89);
    s(p, GLOBAL_TYPE_CPDCHARGE, 90);
    s(p, GLOBAL_AUTOSCAN, 91);
    s(p, PIPPBP_PIPSWITCH, 92);
    s(p, PIPPBP_PIPSOURCE, 93);
    s(p, PIPPBP_PIPSIZE, 94);
    s(p, PIPPBP_PIPRATIO, 95);
    s(p, PIPPBP_PIPLOC, 96);
    p.set_num(PIPPBP_PIPPX, digits4(v, 97));
    p.set_num(PIPPBP_PIPPY, digits4(v, 101));
    // Action buttons are never read back as state.
    p.set_value(PIPPBP_AUDIO_SWITCH, 0);
    p.set_value(PIPPBP_DISPLAY_SWITCH, 0);
    s(p, PIPPBP_PBPSWITCH, 107);
    s(p, PIPPBP_PBPMODE, 108);
    p.set_value(PIPPBP_PBPCUSTOMIZE_ADJUSTMENT, 0);
    s(p, PIPPBP_PBPSOURCE, 110);
    s(p, MSIOLEDCARE_PIXEL_SHIFT, 113);
    s(p, MSIOLEDCARE_PROTECT_NOTICE, 114);
    s(p, MSIOLEDCARE_STATIC_SCREEN_DETECTION, 115);
    s(p, MSIOLEDCARE_STATIC_SCREEN_DETECTION_STARTIN, 116);
    s(p, MSIOLEDCARE_STATIC_SCREEN_DETECTION_TIMEREQUIRED, 117);
    s(p, MSIOLEDCARE_STATIC_SCREEN_DETECTION_REDUCING_LEVEL, 118);
    s(p, MSIOLEDCARE_MULTI_LOGO_DETECTION, 119);
    s(p, MSIOLEDCARE_MULTI_LOGO_DETECTION_REDUCING_LEVEL, 120);
    s(p, MSIOLEDCARE_TASKBAR_DETECTION, 121);
    s(p, MSIOLEDCARE_TASKBAR_DETECTION_REDUCING_LEVEL, 122);
    s(p, MSIOLEDCARE_BOUNDARY_DETECTION, 123);
    s(p, MSIOLEDCARE_BOUNDARY_DETECTION_REDUCING_LEVEL, 124);
    s(p, MSIOLEDCARE_V_SPLIT_DETECTION, 125);
    s(p, MSIOLEDCARE_V_SPLIT_DETECTION_REDUCING_LEVEL, 126);
    s(p, MSIOLEDCARE_AUTO_DIMCONTROL, 127);
    s(p, MSIOLEDCARE_AUTO_DIMCONTROL_STARTING_SPEED, 128);
    s(p, MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_SPEED, 129);
    s(p, MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_LEVEL, 130);
    s(p, GLOBAL_POWER_LED, 131);
    s(p, GLOBAL_MYSTIC_LIGHT, 132);
    s(p, GLOBAL_RGBBRIGHTNESS, 133);
    p.set_num(GLOBAL_OSDPOSITION_X, digits4(v, 134));
    p.set_num(GLOBAL_OSDPOSITION_Y, digits4(v, 138));
    s(p, GLOBAL_OSDROTATE, 142);
    s(p, GLOBAL_TRANSPARENCY, 143);
    s(p, GLOBAL_OSDTIMER_OUT, 144);
    s(p, GLOBAL_ULTRA_LOW_POWER, 145);
    s(p, GLOBAL_HDMICEC, 146);
    s(p, GLOBAL_FIVE_WAY_HOTKEY_UP, 147);
    s(p, GLOBAL_FIVE_WAY_HOTKEY_DOWN, 148);
    s(p, GLOBAL_FIVE_WAY_HOTKEY_LEFT, 149);
    s(p, GLOBAL_FIVE_WAY_HOTKEY_RIGHT, 150);
    s(p, GLOBAL_INFORMATION, 151);
    p.set_value(GAMING_AICROSSHAIR_COLOR_R, digits3(v, 152));
    p.set_value(GAMING_AICROSSHAIR_COLOR_G, digits3(v, 155));
    p.set_value(GAMING_AICROSSHAIR_COLOR_B, digits3(v, 158));
    s(p, GLOBAL_AUDIO_VOLUME, 176);
    s(p, GLOBAL_AUDIO_MUTE, 177);
    s(p, MSIOLEDCARE_MULTI_ICON_DETECTION, 178);
    s(p, MSIOLEDCARE_MULTI_ICON_DETECTION_REDUCING_LEVEL, 179);
    s(p, IMAGE_HDRBRIGHTNESS, 180);
    Ok(())
}

/// `SyncStatusToProfile(profile, modeList, status)`.
pub fn parse_status(p: &mut Profile, modes: &mut ModeList, st: &Payload) -> Result<(), CodecError> {
    parse_status_shared(p, modes, st)?;
    apply_status(p, GAMING_OPTIX_SCOPE_RATIO, st[25]);
    // DisplayHDR_Behavior, which GI calls after item 98: only HDR Brightness's flag changes.
    let on = p.enabled(IMAGE_DISPLAY_HDR) && p.value(IMAGE_DISPLAY_HDR) != 2;
    p.set_enabled(IMAGE_HDRBRIGHTNESS, on);
    Ok(())
}
