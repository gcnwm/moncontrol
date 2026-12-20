//! Read side of Gaming Intelligence 0.1.4.9's `GamingMonitor...Behavior.Model.MAG271KPD7`
//! (static IL, 2026-12-20). Values are unconditional, with no OLED Care or DisplayHDR fields.
//! Status covers nine modes, Optix Scope but not its ratio, HDMI CEC and four items at 138–141.

use crate::error::CodecError;
use crate::models::mpg322ur_x24::codec::{
    Payload, STATUS_HEADER, VALUES_HEADER, apply_status, digits3, digits4, pip_action_buttons,
    status_item_enabled, undef, undef_min, undef_sec,
};
use crate::models::mpg322ur_x24::fields::{Cmd, cmd::*, num::*};
use crate::models::mpg322ur_x24::{Mode, ModeList, Profile};

/// GI's `SetLongCommand` puts the CR here; not yet confirmed on a device reply.
pub const VALUES_CR: usize = 245;
/// The status CR position is unknown. Require one after the last byte GI reads.
pub const STATUS_LAST_READ: usize = 141;

const MODE_STATUS_OFFSETS: [(Mode, usize); 9] = [
    (Mode::Eco, 42),
    (Mode::User, 43),
    (Mode::Fps, 45),
    (Mode::Racing, 46),
    (Mode::Rts, 47),
    (Mode::Rpg, 48),
    (Mode::BlackWhite, 49),
    (Mode::Srgb, 50),
    (Mode::DisplayP3, 52),
];

pub fn check_values_report(p: &Payload) -> Result<(), CodecError> {
    if &p[..6] != VALUES_HEADER {
        return Err(CodecError::BadHeader { expected: "5b001q" });
    }
    if p[VALUES_CR] != b'\r' {
        return Err(CodecError::MissingTerminator { offset: VALUES_CR });
    }
    Ok(())
}

pub fn check_status_report(p: &Payload) -> Result<(), CodecError> {
    if &p[..6] != STATUS_HEADER {
        return Err(CodecError::BadHeader { expected: "5b00<1" });
    }
    if !p[STATUS_LAST_READ + 1..].contains(&b'\r') {
        return Err(CodecError::MissingTerminator {
            offset: STATUS_LAST_READ + 1,
        });
    }
    Ok(())
}

/// `SyncDataToProfile` never calls `CheckDataStatusForSync`, even for disabled fields.
pub fn parse_values(p: &mut Profile, v: &Payload) -> Result<(), CodecError> {
    if &v[..6] != VALUES_HEADER {
        return Err(CodecError::BadHeader { expected: "5b001q" });
    }
    let s = |p: &mut Profile, c: Cmd, at: usize| p.set_value(c, undef(v[at]));

    s(p, GAMING_AICROSSHAIR_SWITCH, 6);
    s(p, GAMING_CROSSHAIR, 7);
    s(p, GAMING_AICROSSHAIR_COLOR, 8);
    s(p, GAMING_AICROSSHAIR_ICON_SIZE, 12);
    p.set_num(GAMING_SCREEN_ASSISTANCE_PX, digits4(v, 13));
    p.set_num(GAMING_SCREEN_ASSISTANCE_PY, digits4(v, 17));
    s(p, GAMING_AI_VISION, 21);
    s(p, GAMING_KVM_UPSTREAM, 32);
    s(p, GAMING_KVM_TYPE_C, 33);
    s(p, GAMING_OPTIX_SCOPE, 35);
    s(p, GAMING_OPTIX_SCOPE_RATIO, 36);
    s(p, GAMING_DSC, 38);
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
    p.set_value(PIPPBP_AUDIO_SWITCH, 0);
    p.set_value(PIPPBP_DISPLAY_SWITCH, 0);
    s(p, PIPPBP_PBPSWITCH, 107);
    s(p, PIPPBP_PBPMODE, 108);
    p.set_value(PIPPBP_PBPCUSTOMIZE_ADJUSTMENT, 0);
    s(p, PIPPBP_PBPSOURCE, 110);
    s(p, GLOBAL_POWER_LED, 131);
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
    s(p, IMAGE_M_COLOR, 175);
    s(p, GLOBAL_AUDIO_VOLUME, 176);
    s(p, GLOBAL_AUDIO_MUTE, 177);
    s(p, GLOBAL_AI_DUAL_MODE, 195);
    s(p, GAMING_SLMBSYNC, 196);
    s(p, GAMING_RESPONSE_TIME, 197);
    s(p, PERFESSIONAL_HDCR, 198);
    Ok(())
}

/// `SyncStatusToProfile(profile, modeList, status)`.
pub fn parse_status(p: &mut Profile, modes: &mut ModeList, st: &Payload) -> Result<(), CodecError> {
    if &st[..6] != STATUS_HEADER {
        return Err(CodecError::BadHeader { expected: "5b00<1" });
    }
    apply_status(p, GAMING_AI_VISION, st[14]);
    apply_status(p, GAMING_OPTIX_SCOPE, st[25]);
    apply_status(p, GAMING_DSC, st[27]);
    apply_status(p, GAMING_ADAPTIVE_SYNC, st[29]);
    apply_status(p, GAMING_GAME_TIMER, st[30]);
    apply_status(p, GAMING_FPSCOUNTER, st[31]);
    for (flag, at) in [
        (IMAGE_SCREENSIZE_AUTO, 32),
        (IMAGE_SCREENSIZE_43, 33),
        (IMAGE_SCREENSIZE_169, 34),
        (IMAGE_SCREENSIZE_11, 35),
        (IMAGE_SCREENSIZE_219, 36),
        (IMAGE_SCREENSIZE_1610, 37),
        (IMAGE_SCREENSIZE_329, 38),
        (IMAGE_SCREENSIZE_245, 39),
        (IMAGE_SCREENSIZE_27, 40),
    ] {
        p.set_flag(flag, status_item_enabled(st[at]));
    }
    for (mode, at) in MODE_STATUS_OFFSETS {
        modes.set(mode, status_item_enabled(st[at]));
    }
    apply_status(p, IMAGE_BRIGHTNESS, st[53]);
    apply_status(p, IMAGE_CONTRAST, st[54]);
    apply_status(p, IMAGE_SHARPNESS, st[55]);
    apply_status(p, PERFESSIONAL_CONTRAST_ENHANCE, st[56]);
    apply_status(p, IMAGE_COLOR_TEMPERAUTER, st[57]);
    apply_status(p, PERFESSIONAL_EYE_CARE, st[58]);
    apply_status(p, IMAGE_SATURATION, st[59]);
    for c in [
        IMAGE_SIX_AXIS_COLOR_R,
        IMAGE_SIX_AXIS_COLOR_G,
        IMAGE_SIX_AXIS_COLOR_B,
        IMAGE_SIX_AXIS_COLOR_C,
        IMAGE_SIX_AXIS_COLOR_M,
        IMAGE_SIX_AXIS_COLOR_Y,
    ] {
        apply_status(p, c, st[60]);
    }
    apply_status(p, IMAGE_GAMMA, st[61]);
    apply_status(p, GLOBAL_TYPE_CPDCHARGE, st[64]);
    apply_status(p, PIPPBP_PIPSWITCH, st[66]);
    apply_status(p, PIPPBP_PBPSWITCH, st[66]);
    pip_action_buttons(p);
    apply_status(p, GLOBAL_POWER_LED, st[88]);
    apply_status(p, GLOBAL_OSDROTATE, st[91]);
    apply_status(p, GLOBAL_ULTRA_LOW_POWER, st[94]);
    apply_status(p, GLOBAL_HDMICEC, st[95]);
    apply_status(p, GLOBAL_INFORMATION, st[97]);
    p.set_flag(
        IMAGE_COLOR_TEMPERATURE_CUSTOM_ENABLE,
        status_item_enabled(st[98]),
    );
    apply_status(p, IMAGE_M_COLOR, st[138]);
    apply_status(p, GAMING_SLMBSYNC, st[139]);
    apply_status(p, GAMING_RESPONSE_TIME, st[140]);
    apply_status(p, PERFESSIONAL_HDCR, st[141]);
    p.set_flag(IMAGE_GAMMA_NATIVE, true);
    p.set_flag(GLOBAL_SPECTRUM_BAR_ECHO_VISION_ENABLE, true);
    p.set_flag(GLOBAL_SPECTRUM_BAR_MYSTIC_LIGHT_ENABLE, true);
    Ok(())
}
