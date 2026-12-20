//! Port of the read side of Gaming Intelligence 0.1.4.9's `Behavior.Model.MEG_X`.
//! Static IL evidence: `research/docs/gi-model-families-2026-12-10.md`.

use crate::error::CodecError;
use crate::models::mpg322ur_x24::Profile;
use crate::models::mpg322ur_x24::codec::{
    Payload, STATUS_HEADER, VALUES_HEADER, apply_status, digits3, digits4, pip_action_buttons,
    status_item_enabled, sync, undef, undef_min, undef_sec,
};
use crate::models::mpg322ur_x24::fields::{Cmd, cmd::*, num::*};

/// GI's `SetLongCommand` puts the CR here; not yet confirmed on a device reply.
pub const VALUES_CR: usize = 245;
/// The status CR position is unknown. Require one after the last byte GI reads.
pub const STATUS_LAST_READ: usize = 158;

pub const MODE_STATUS_OFFSETS: [(&str, usize); 14] = [
    ("eco", 42),
    ("user", 43),
    ("premium_color", 44),
    ("fps", 45),
    ("racing", 46),
    ("rts", 47),
    ("rpg", 48),
    ("black_white", 49),
    ("srgb", 50),
    ("adobe_rgb", 51),
    ("display_p3", 52),
    ("moba", 149),
    ("arpg", 150),
    ("brg", 151),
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

/// `SyncDataToProfile(profile, values)`.
pub fn parse_values(p: &mut Profile, v: &Payload) -> Result<(), CodecError> {
    if &v[..6] != VALUES_HEADER {
        return Err(CodecError::BadHeader { expected: "5b001q" });
    }
    let s = |p: &mut Profile, c: Cmd, at: usize| sync(p, c, undef(v[at]));

    s(p, GAMING_AICROSSHAIR_SWITCH, 6);
    sync(p, GAMING_CROSSHAIR, undef(v[7]) - 1);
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
    let brightness = match undef(v[133]) {
        1 => 40,
        2 => 60,
        3 => 80,
        4 => 100,
        _ => 20,
    };
    sync(p, GLOBAL_RGBBRIGHTNESS, brightness);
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
    s(p, GAMING_SDRBRIGHTNESS, 174);
    s(p, GLOBAL_AUDIO_VOLUME, 176);
    s(p, GLOBAL_AUDIO_MUTE, 177);
    s(p, MSIOLEDCARE_MULTI_ICON_DETECTION, 178);
    s(p, MSIOLEDCARE_MULTI_ICON_DETECTION_REDUCING_LEVEL, 179);
    s(p, IMAGE_HDRBRIGHTNESS, 180);
    s(p, GAMING_CORNER_UNIFORMITY, 193);
    s(p, GAMING_FLICKER_REDUCTION, 194);
    s(p, GAMING_AISCENE, 199);
    s(p, GAMING_AIAUDIO_SCENE, 200);
    s(p, GAMING_AISR, 201);
    s(p, GAMING_AISRSIZE, 202);
    s(p, GAMING_AISRLOC, 203);
    if p.value(GAMING_AISR) == 1 && p.value(GAMING_AISRSIZE) != 3 {
        p.set_num(GAMING_AISRPOSITION_X, digits4(v, 204));
        p.set_num(GAMING_AISRPOSITION_Y, digits4(v, 208));
    }
    s(p, GAMING_AIGAUGE, 212);
    s(p, GAMING_AIGAUGE_RANGE, 213);
    p.set_num(GAMING_AIGAUGE_WIDTH, digits4(v, 214));
    p.set_num(GAMING_AIGAUGE_HEIGHT, digits4(v, 218));
    p.set_num(GAMING_AIGAUGE_POSITION_X, digits4(v, 223));
    p.set_num(GAMING_AIGAUGE_POSITION_Y, digits4(v, 227));
    s(p, GAMING_OPTIX_SCOPE_STYLE, 232);
    s(p, GAMING_OPTIX_SCOPE_VISION, 233);
    s(p, GAMING_OPTIX_SCOPE_FOCUSING, 234);
    s(p, PERFESSIONAL_SOUND_EQ_0, 235);
    s(p, PERFESSIONAL_SOUND_EQ_1, 236);
    s(p, PERFESSIONAL_SOUND_EQ_2, 237);
    s(p, PERFESSIONAL_SOUND_EQ_3, 238);
    s(p, PERFESSIONAL_SOUND_EQ_4, 239);
    s(p, GAMING_AISCENE_HUD, 240);
    Ok(())
}

/// `SyncStatusToProfile`. The mode list is read separately by `available_modes`:
/// the shared `ModeList` cannot represent MOBA, ARPG or BRG.
pub fn parse_status(p: &mut Profile, st: &Payload) -> Result<(), CodecError> {
    if &st[..6] != STATUS_HEADER {
        return Err(CodecError::BadHeader { expected: "5b00<1" });
    }
    apply_status(p, GAMING_AI_VISION, st[14]);
    if !status_item_enabled(st[15]) {
        for c in [
            GAMING_AICARE_SENSOR,
            GAMING_AICARE_SENSOR_ACTIVE_MODE,
            GAMING_AICARE_SENSOR_WO_A,
            GAMING_WOATIME_SETTING,
            GAMING_AICARE_SENSOR_LO_L,
            GAMING_LOLTIME_SETTING,
            GAMING_AICARE_SENSOR_ADAPTIVE_DIM,
        ] {
            p.set_enabled(c, false);
        }
    } else {
        p.set_enabled(GAMING_AICARE_SENSOR, true);
        apply_status(p, GAMING_AICARE_SENSOR_ACTIVE_MODE, st[16]);
        apply_status(p, GAMING_AICARE_SENSOR_WO_A, st[17]);
        apply_status(p, GAMING_AICARE_SENSOR_LO_L, st[18]);
        apply_status(p, GAMING_AICARE_SENSOR_ADAPTIVE_DIM, st[19]);
    }
    apply_status(p, GAMING_AIBRIGHTNESS, st[20]);
    apply_status(p, GAMING_AILIGHT_SENSOR, st[21]);
    apply_status(p, PERFESSIONAL_IMAGE_ANTI_BLUR, st[24]);
    apply_status(p, GAMING_OPTIX_SCOPE, st[25]);
    apply_status(p, GAMING_OPTIX_SCOPE_RATIO, st[25]);
    apply_status(p, IMAGE_DISPLAY_HDR, st[26]);
    apply_status(p, GAMING_DSC, st[27]);
    apply_status(p, GLOBAL_HDMI2_1, st[28]);
    apply_status(p, GAMING_ADAPTIVE_SYNC, st[29]);
    apply_status(p, GAMING_GAME_TIMER, st[30]);
    apply_status(p, GAMING_FPSCOUNTER, st[31]);
    for (n, at) in [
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
        p.set_flag(n, status_item_enabled(st[at]));
    }
    // GI discards the comparison at 41.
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
    apply_status(p, GLOBAL_MYSTIC_LIGHT, st[89]);
    apply_status(p, GLOBAL_OSDROTATE, st[91]);
    apply_status(p, GLOBAL_ULTRA_LOW_POWER, st[94]);
    apply_status(p, GLOBAL_INFORMATION, st[97]);
    apply_status(p, GAMING_AISCENE, st[142]);
    apply_status(p, GAMING_AISR, st[144]);
    apply_status(p, GAMING_AIGAUGE, st[145]);
    apply_status(p, GAMING_AISRSIZE, st[152]);
    apply_status(p, GAMING_AISRLOC, st[153]);
    p.set_flag(
        IMAGE_COLOR_TEMPERATURE_CUSTOM_ENABLE,
        status_item_enabled(st[98]),
    );
    for c in [
        PERFESSIONAL_SOUND_EQ_0,
        PERFESSIONAL_SOUND_EQ_1,
        PERFESSIONAL_SOUND_EQ_2,
        PERFESSIONAL_SOUND_EQ_3,
        PERFESSIONAL_SOUND_EQ_4,
    ] {
        apply_status(p, c, st[148]);
    }
    apply_status(p, GAMING_SDRBRIGHTNESS, st[99]);
    apply_status(p, IMAGE_HDRBRIGHTNESS, st[115]);
    p.set_flag(
        GLOBAL_SPECTRUM_BAR_ECHO_VISION_ENABLE,
        status_item_enabled(st[155]),
    );
    p.set_flag(
        GLOBAL_SPECTRUM_BAR_MYSTIC_LIGHT_ENABLE,
        status_item_enabled(st[156]),
    );
    p.set_flag(IMAGE_GAMMA_NATIVE, true);
    apply_status(p, GAMING_AISCENE_HUD, st[158]);
    Ok(())
}

pub fn available_modes(st: &Payload) -> Vec<&'static str> {
    MODE_STATUS_OFFSETS
        .into_iter()
        .filter_map(|(key, at)| status_item_enabled(st[at]).then_some(key))
        .collect()
}
