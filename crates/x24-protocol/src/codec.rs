//! Byte-exact ports of the X24 combined-report functions in GamingIntelligence 0.1.4.9
//! (`GamingMonitor...Behavior.Model.MPG322UR_QD_OLED_X24`):
//!
//! | Rust                 | App method                         |
//! |----------------------|------------------------------------|
//! | [`parse_values`]     | `SyncDataToProfile`                |
//! | [`parse_status`]     | `SyncStatusToProfile`              |
//! | [`build_values`]     | `SetLongCommand`                   |
//! | [`pre_send_sync`]    | `SyncDataBeforeSendLongCommand`    |
//!
//! Every function is pure. Offsets are payload offsets (the HID report adds a leading 0x11).
//! Conformance against the app itself is checked by `tests/golden.rs`.

use crate::fields::{cmd::*, num::*, Cmd, Num};
use crate::mode::Mode;
use crate::profile::{ModeList, Profile};

pub const PAYLOAD_LEN: usize = 256;
pub const REPORT_ID: u8 = 0x11;
pub const VALUES_HEADER: &[u8; 6] = b"5b001q";
pub const STATUS_HEADER: &[u8; 6] = b"5b00<1";
pub const VALUES_QUERY: &[u8; 8] = b"5800<00\r";
pub const STATUS_QUERY: &[u8; 8] = b"5800<10\r";
pub const VALUES_CR: usize = 197;
pub const STATUS_CR: usize = 138;

pub type Payload = [u8; PAYLOAD_LEN];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    BadHeader { expected: &'static str },
    MissingTerminator { offset: usize },
    /// `Convert.ToByte(value + 0x30)` would throw in the app.
    ByteOverflow { field: &'static str, value: i32 },
    /// Multi-digit decimal field outside what its digit count can hold.
    DigitsOverflow { field: &'static str, value: i32, max: i32 },
}

impl std::fmt::Display for CodecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CodecError::BadHeader { expected } => write!(f, "report header is not {expected:?}"),
            CodecError::MissingTerminator { offset } => write!(f, "report has no CR at payload offset {offset}"),
            CodecError::ByteOverflow { field, value } => write!(f, "{field}={value} cannot be encoded as value+0x30"),
            CodecError::DigitsOverflow { field, value, max } => write!(f, "{field}={value} outside 0..={max}"),
        }
    }
}
impl std::error::Error for CodecError {}

/// Validate a `5800<00` response payload (header + CR at 197).
pub fn check_values_report(p: &Payload) -> Result<(), CodecError> {
    if &p[..6] != VALUES_HEADER {
        return Err(CodecError::BadHeader { expected: "5b001q" });
    }
    if p[VALUES_CR] != b'\r' {
        return Err(CodecError::MissingTerminator { offset: VALUES_CR });
    }
    Ok(())
}

/// Validate a `5800<10` response payload (header + CR at 138).
pub fn check_status_report(p: &Payload) -> Result<(), CodecError> {
    if &p[..6] != STATUS_HEADER {
        return Err(CodecError::BadHeader { expected: "5b00<1" });
    }
    if p[STATUS_CR] != b'\r' {
        return Err(CodecError::MissingTerminator { offset: STATUS_CR });
    }
    Ok(())
}

/// `CheckUnDefineValue`.
pub fn undef(b: u8) -> i32 {
    (b as i32 - 0x30).max(0)
}
fn undef_min(b: u8) -> i32 {
    undef(b).min(99)
}
fn undef_sec(b: u8) -> i32 {
    undef(b).min(59)
}

/// `ConvertStatusToItemEnabled`.
pub fn status_item_enabled(b: u8) -> bool {
    !matches!(undef(b), 0 | 2)
}

/// `ConvertStatusToBaseCmd`.
fn apply_status(p: &mut Profile, c: Cmd, b: u8) {
    match undef(b) {
        0 => {
            p.set_enabled(c, false);
            p.set_visible(c, true);
        }
        2 => {
            p.set_enabled(c, false);
            p.set_visible(c, false);
        }
        _ => {
            p.set_enabled(c, true);
            p.set_visible(c, true);
        }
    }
}

/// `CheckDataStatusForSync`: only enabled fields take the device value.
fn sync(p: &mut Profile, c: Cmd, v: i32) {
    if p.enabled(c) {
        p.set_value(c, v);
    }
}

fn digits4(v: &Payload, at: usize) -> i32 {
    undef(v[at]) * 1000 + undef(v[at + 1]) * 100 + undef(v[at + 2]) * 10 + undef(v[at + 3])
}
fn digits3(v: &Payload, at: usize) -> i32 {
    undef(v[at]) * 100 + undef(v[at + 1]) * 10 + undef(v[at + 2])
}

const MODE_STATUS_OFFSETS: [(Mode, usize); Mode::COUNT] = [
    (Mode::Eco, 42),
    (Mode::User, 43),
    (Mode::PremiumColor, 44),
    (Mode::Fps, 45),
    (Mode::Racing, 46),
    (Mode::Rts, 47),
    (Mode::Rpg, 48),
    (Mode::BlackWhite, 49),
    (Mode::Hdr, 50),
    (Mode::AdobeRgb, 51),
    (Mode::DisplayP3, 52),
];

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
    s(p, GAMING_SDRBRIGHTNESS, 174);
    s(p, GLOBAL_AUDIO_VOLUME, 176);
    s(p, GLOBAL_AUDIO_MUTE, 177);
    s(p, MSIOLEDCARE_MULTI_ICON_DETECTION, 178);
    s(p, MSIOLEDCARE_MULTI_ICON_DETECTION_REDUCING_LEVEL, 179);
    s(p, IMAGE_HDRBRIGHTNESS, 180);
    s(p, GAMING_CORNER_UNIFORMITY, 193);
    Ok(())
}

/// `SyncStatusToProfile(profile, modeList, status)`.
pub fn parse_status(p: &mut Profile, modes: &mut ModeList, st: &Payload) -> Result<(), CodecError> {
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
    apply_status(p, GAMING_ADAPTIVE_SYNC, st[29]);
    apply_status(p, GAMING_GAME_TIMER, st[30]);
    apply_status(p, GAMING_FPSCOUNTER, st[31]);
    let flags: [(Num, usize); 9] = [
        (IMAGE_SCREENSIZE_AUTO, 32),
        (IMAGE_SCREENSIZE_43, 33),
        (IMAGE_SCREENSIZE_169, 34),
        (IMAGE_SCREENSIZE_11, 35),
        (IMAGE_SCREENSIZE_219, 36),
        (IMAGE_SCREENSIZE_1610, 37),
        (IMAGE_SCREENSIZE_329, 38),
        (IMAGE_SCREENSIZE_245, 39),
        (IMAGE_SCREENSIZE_27, 40),
    ];
    for (n, at) in flags {
        p.set_flag(n, status_item_enabled(st[at]));
    }
    for (m, at) in MODE_STATUS_OFFSETS {
        modes.set(m, status_item_enabled(st[at]));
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

    let input = p.value(GLOBAL_INPUT_SOURCE);
    let actions = if p.value(PIPPBP_PIPSWITCH) == 1 {
        Some(input != p.value(PIPPBP_PIPSOURCE))
    } else if p.value(PIPPBP_PBPSWITCH) == 1 {
        Some(input != p.value(PIPPBP_PBPSOURCE))
    } else if p.value(PIPPBP_PIPSWITCH) == 0 && p.value(PIPPBP_PBPSWITCH) == 0 {
        Some(false)
    } else {
        None
    };
    if let Some(on) = actions {
        p.set_enabled(PIPPBP_DISPLAY_SWITCH, on);
        p.set_enabled(PIPPBP_AUDIO_SWITCH, on);
    }

    apply_status(p, GLOBAL_POWER_LED, st[88]);
    apply_status(p, GLOBAL_MYSTIC_LIGHT, st[89]);
    apply_status(p, GLOBAL_OSDROTATE, st[91]);
    apply_status(p, GLOBAL_ULTRA_LOW_POWER, st[94]);
    apply_status(p, GLOBAL_INFORMATION, st[97]);
    p.set_flag(IMAGE_COLOR_TEMPERATURE_CUSTOM_ENABLE, status_item_enabled(st[98]));
    apply_status(p, IMAGE_HDRBRIGHTNESS, st[115]);
    apply_status(p, GAMING_SDRBRIGHTNESS, st[99]);
    p.set_flag(IMAGE_GAMMA_NATIVE, true);
    p.set_flag(GLOBAL_SPECTRUM_BAR_ECHO_VISION_ENABLE, true);
    p.set_flag(GLOBAL_SPECTRUM_BAR_MYSTIC_LIGHT_ENABLE, true);
    Ok(())
}

/// `ConvertToByte`: `Convert.ToByte(value + 0x30)`.
fn to_byte(field: &'static str, v: i32) -> Result<u8, CodecError> {
    u8::try_from(v + 0x30).map_err(|_| CodecError::ByteOverflow { field, value: v })
}

/// `ConvertProfileCMDToByte`: disabled fields are written as 0xFF.
fn cmd_byte(p: &Profile, c: Cmd) -> Result<u8, CodecError> {
    if p.enabled(c) {
        to_byte(Profile::path(c), p.value(c))
    } else {
        Ok(0xFF)
    }
}

/// `NumberIn` + `AddThousandsValueCMD` / `AddColorCMD`: fixed-width decimal digits.
/// The app silently keeps only the low digits; we refuse instead.
fn put_digits(buf: &mut Payload, at: usize, width: usize, field: &'static str, v: i32) -> Result<(), CodecError> {
    let max = 10_i32.pow(width as u32) - 1;
    if !(0..=max).contains(&v) {
        return Err(CodecError::DigitsOverflow { field, value: v, max });
    }
    let mut x = v;
    for i in (0..width).rev() {
        buf[at + i] = b'0' + (x % 10) as u8;
        x /= 10;
    }
    Ok(())
}

/// `SetLongCommand(profile)`: the 256-byte combined write payload.
pub fn build_values(p: &Profile) -> Result<Payload, CodecError> {
    let mut b = [0u8; PAYLOAD_LEN];
    b[..6].copy_from_slice(VALUES_HEADER);
    let c = |b: &mut Payload, at: usize, f: Cmd| -> Result<(), CodecError> {
        b[at] = cmd_byte(p, f)?;
        Ok(())
    };
    let n = |b: &mut Payload, at: usize, f: Num| -> Result<(), CodecError> {
        b[at] = to_byte(num_path(f), p.num(f))?;
        Ok(())
    };
    let d4 = |b: &mut Payload, at: usize, f: Num| put_digits(b, at, 4, num_path(f), p.num(f));

    c(&mut b, 6, GAMING_AICROSSHAIR_SWITCH)?;
    c(&mut b, 7, GAMING_CROSSHAIR)?;
    c(&mut b, 8, GAMING_AICROSSHAIR_COLOR)?;
    // 9..=11 are never written (stay 0x00).
    c(&mut b, 12, GAMING_AICROSSHAIR_ICON_SIZE)?;
    d4(&mut b, 13, GAMING_SCREEN_ASSISTANCE_PX)?;
    d4(&mut b, 17, GAMING_SCREEN_ASSISTANCE_PY)?;
    c(&mut b, 21, GAMING_AI_VISION)?;
    c(&mut b, 22, GAMING_AICARE_SENSOR)?;
    c(&mut b, 23, GAMING_AICARE_SENSOR_ACTIVE_MODE)?;
    c(&mut b, 24, GAMING_AICARE_SENSOR_WO_A)?;
    c(&mut b, 25, GAMING_WOATIME_SETTING)?;
    c(&mut b, 26, GAMING_AICARE_SENSOR_LO_L)?;
    c(&mut b, 27, GAMING_LOLTIME_SETTING)?;
    c(&mut b, 28, GAMING_AICARE_SENSOR_ADAPTIVE_DIM)?;
    c(&mut b, 29, GAMING_AIBRIGHTNESS)?;
    c(&mut b, 30, GAMING_AIBRIGHTNESS_CUSTOM)?;
    c(&mut b, 31, GAMING_AILIGHT_SENSOR)?;
    c(&mut b, 32, GAMING_KVM_UPSTREAM)?;
    c(&mut b, 33, GAMING_KVM_TYPE_C)?;
    c(&mut b, 34, PERFESSIONAL_IMAGE_ANTI_BLUR)?;
    c(&mut b, 35, GAMING_OPTIX_SCOPE)?;
    c(&mut b, 36, GAMING_OPTIX_SCOPE_RATIO)?;
    c(&mut b, 37, IMAGE_DISPLAY_HDR)?;
    c(&mut b, 38, GAMING_DSC)?;
    b[39] = 0xFF;
    c(&mut b, 40, GAMING_ADAPTIVE_SYNC)?;
    c(&mut b, 41, GAMING_GAME_TIMER)?;
    n(&mut b, 42, GAMING_GAME_MIN_TIME1)?;
    n(&mut b, 43, GAMING_GAME_SEC_TIME1)?;
    n(&mut b, 44, GAMING_GAME_MIN_TIME2)?;
    n(&mut b, 45, GAMING_GAME_SEC_TIME2)?;
    n(&mut b, 46, GAMING_GAME_MIN_TIME3)?;
    n(&mut b, 47, GAMING_GAME_SEC_TIME3)?;
    n(&mut b, 48, GAMING_GAME_MIN_TIME4)?;
    n(&mut b, 49, GAMING_GAME_SEC_TIME4)?;
    n(&mut b, 50, GAMING_GAME_TIMER_SELECTED_INDEX)?;
    c(&mut b, 51, GAMING_GAME_TIMER_COUNTER_LOC)?;
    d4(&mut b, 52, GAMING_ALARM_CLOCK_PX)?;
    d4(&mut b, 56, GAMING_ALARM_CLOCK_PY)?;
    c(&mut b, 60, GAMING_FPSCOUNTER)?;
    c(&mut b, 61, GAMING_FPSCOUNTER_LOC)?;
    d4(&mut b, 62, GAMING_REFRESH_RATE_PX)?;
    d4(&mut b, 66, GAMING_REFRESH_RATE_PY)?;
    c(&mut b, 70, IMAGE_SCREEN_SIZE)?;
    b[71] = to_byte("ProfileInfo.Type", p.mode.index())?;
    c(&mut b, 72, IMAGE_BRIGHTNESS)?;
    c(&mut b, 73, IMAGE_CONTRAST)?;
    c(&mut b, 74, IMAGE_SHARPNESS)?;
    c(&mut b, 75, PERFESSIONAL_CONTRAST_ENHANCE)?;
    c(&mut b, 76, IMAGE_COLOR_TEMPERAUTER)?;
    c(&mut b, 77, IMAGE_COLOR_R)?;
    c(&mut b, 78, IMAGE_COLOR_G)?;
    c(&mut b, 79, IMAGE_COLOR_B)?;
    c(&mut b, 80, PERFESSIONAL_EYE_CARE)?;
    c(&mut b, 81, IMAGE_SATURATION)?;
    c(&mut b, 82, IMAGE_SIX_AXIS_COLOR_R)?;
    c(&mut b, 83, IMAGE_SIX_AXIS_COLOR_G)?;
    c(&mut b, 84, IMAGE_SIX_AXIS_COLOR_B)?;
    c(&mut b, 85, IMAGE_SIX_AXIS_COLOR_C)?;
    c(&mut b, 86, IMAGE_SIX_AXIS_COLOR_M)?;
    c(&mut b, 87, IMAGE_SIX_AXIS_COLOR_Y)?;
    c(&mut b, 88, IMAGE_GAMMA)?;
    c(&mut b, 89, GLOBAL_INPUT_SOURCE)?;
    c(&mut b, 90, GLOBAL_TYPE_CPDCHARGE)?;
    c(&mut b, 91, GLOBAL_AUTOSCAN)?;
    c(&mut b, 92, PIPPBP_PIPSWITCH)?;
    c(&mut b, 93, PIPPBP_PIPSOURCE)?;
    c(&mut b, 94, PIPPBP_PIPSIZE)?;
    c(&mut b, 95, PIPPBP_PIPRATIO)?;
    c(&mut b, 96, PIPPBP_PIPLOC)?;
    d4(&mut b, 97, PIPPBP_PIPPX)?;
    d4(&mut b, 101, PIPPBP_PIPPY)?;
    c(&mut b, 105, PIPPBP_DISPLAY_SWITCH)?;
    c(&mut b, 106, PIPPBP_AUDIO_SWITCH)?;
    c(&mut b, 107, PIPPBP_PBPSWITCH)?;
    c(&mut b, 108, PIPPBP_PBPMODE)?;
    c(&mut b, 109, PIPPBP_PBPCUSTOMIZE_ADJUSTMENT)?;
    c(&mut b, 110, PIPPBP_PBPSOURCE)?;
    c(&mut b, 111, PIPPBP_DISPLAY_SWITCH)?;
    c(&mut b, 112, PIPPBP_AUDIO_SWITCH)?;
    c(&mut b, 113, MSIOLEDCARE_PIXEL_SHIFT)?;
    c(&mut b, 114, MSIOLEDCARE_PROTECT_NOTICE)?;
    c(&mut b, 115, MSIOLEDCARE_STATIC_SCREEN_DETECTION)?;
    c(&mut b, 116, MSIOLEDCARE_STATIC_SCREEN_DETECTION_STARTIN)?;
    c(&mut b, 117, MSIOLEDCARE_STATIC_SCREEN_DETECTION_TIMEREQUIRED)?;
    c(&mut b, 118, MSIOLEDCARE_STATIC_SCREEN_DETECTION_REDUCING_LEVEL)?;
    c(&mut b, 119, MSIOLEDCARE_MULTI_LOGO_DETECTION)?;
    c(&mut b, 120, MSIOLEDCARE_MULTI_LOGO_DETECTION_REDUCING_LEVEL)?;
    c(&mut b, 121, MSIOLEDCARE_TASKBAR_DETECTION)?;
    c(&mut b, 122, MSIOLEDCARE_TASKBAR_DETECTION_REDUCING_LEVEL)?;
    c(&mut b, 123, MSIOLEDCARE_BOUNDARY_DETECTION)?;
    c(&mut b, 124, MSIOLEDCARE_BOUNDARY_DETECTION_REDUCING_LEVEL)?;
    c(&mut b, 125, MSIOLEDCARE_V_SPLIT_DETECTION)?;
    c(&mut b, 126, MSIOLEDCARE_V_SPLIT_DETECTION_REDUCING_LEVEL)?;
    c(&mut b, 127, MSIOLEDCARE_AUTO_DIMCONTROL)?;
    c(&mut b, 128, MSIOLEDCARE_AUTO_DIMCONTROL_STARTING_SPEED)?;
    c(&mut b, 129, MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_SPEED)?;
    c(&mut b, 130, MSIOLEDCARE_AUTO_DIMCONTROL_REDUCING_LEVEL)?;
    c(&mut b, 131, GLOBAL_POWER_LED)?;
    c(&mut b, 132, GLOBAL_MYSTIC_LIGHT)?;
    c(&mut b, 133, GLOBAL_RGBBRIGHTNESS)?;
    d4(&mut b, 134, GLOBAL_OSDPOSITION_X)?;
    d4(&mut b, 138, GLOBAL_OSDPOSITION_Y)?;
    c(&mut b, 142, GLOBAL_OSDROTATE)?;
    c(&mut b, 143, GLOBAL_TRANSPARENCY)?;
    c(&mut b, 144, GLOBAL_OSDTIMER_OUT)?;
    c(&mut b, 145, GLOBAL_ULTRA_LOW_POWER)?;
    c(&mut b, 146, GLOBAL_HDMICEC)?;
    c(&mut b, 147, GLOBAL_FIVE_WAY_HOTKEY_UP)?;
    c(&mut b, 148, GLOBAL_FIVE_WAY_HOTKEY_DOWN)?;
    c(&mut b, 149, GLOBAL_FIVE_WAY_HOTKEY_LEFT)?;
    c(&mut b, 150, GLOBAL_FIVE_WAY_HOTKEY_RIGHT)?;
    c(&mut b, 151, GLOBAL_INFORMATION)?;
    for (at, f) in [
        (152, GAMING_AICROSSHAIR_COLOR_R),
        (155, GAMING_AICROSSHAIR_COLOR_G),
        (158, GAMING_AICROSSHAIR_COLOR_B),
    ] {
        put_digits(&mut b, at, 3, Profile::path(f), p.value(f))?;
    }
    b[161..174].fill(0xFF);
    c(&mut b, 174, GAMING_SDRBRIGHTNESS)?;
    b[175] = 0xFF;
    c(&mut b, 176, GLOBAL_AUDIO_VOLUME)?;
    c(&mut b, 177, GLOBAL_AUDIO_MUTE)?;
    c(&mut b, 178, MSIOLEDCARE_MULTI_ICON_DETECTION)?;
    c(&mut b, 179, MSIOLEDCARE_MULTI_ICON_DETECTION_REDUCING_LEVEL)?;
    c(&mut b, 180, IMAGE_HDRBRIGHTNESS)?;
    b[181..193].fill(0xFF);
    c(&mut b, 193, GAMING_CORNER_UNIFORMITY)?;
    b[194..197].fill(0xFF);
    b[VALUES_CR] = b'\r';
    // 198..=255 stay zero.
    Ok(b)
}

fn num_path(n: Num) -> &'static str {
    crate::fields::NUM_FIELDS[n.0 as usize].path
}

/// Result of [`pre_send_sync`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreSend {
    /// Payload the app sends first (then waits 5 s) to switch off features that
    /// conflict with the requested change. `None` when not needed.
    pub preliminary: Option<Payload>,
}

/// `SyncDataBeforeSendLongCommand(profile, values, status, hdrStatus, out disabled)`.
///
/// Runs after the main payload has been built (the app builds it in `OnLongCMDChanged`),
/// and may mutate the profile (UI-side state only in the app).
pub fn pre_send_sync(p: &mut Profile, values: &Payload, status: &Payload, hdr_status: i32) -> Result<PreSend, CodecError> {
    if &values[..6] != VALUES_HEADER {
        return Ok(PreSend { preliminary: None });
    }
    let dev = |at: usize| undef(values[at]);
    let mut pre: Option<Payload> = None;
    // Lazily build from the profile *as it is at the first trigger*, then patch bytes to '0'.
    fn patch(pre: &mut Option<Payload>, p: &Profile, offs: &[usize]) -> Result<(), CodecError> {
        if pre.is_none() {
            *pre = Some(build_values(p)?);
        }
        let b = pre.as_mut().expect("just built");
        for &o in offs {
            b[o] = b'0';
        }
        Ok(())
    }

    if hdr_status == 1 {
        for c in [
            GAMING_AI_VISION,
            GAMING_AICARE_SENSOR_ADAPTIVE_DIM,
            GAMING_AIBRIGHTNESS,
            GAMING_AIBRIGHTNESS_CUSTOM,
            GAMING_AILIGHT_SENSOR,
            GAMING_OPTIX_SCOPE,
            GAMING_OPTIX_SCOPE_RATIO,
            IMAGE_BRIGHTNESS,
            IMAGE_CONTRAST,
            IMAGE_COLOR_TEMPERAUTER,
            PERFESSIONAL_EYE_CARE,
            IMAGE_SATURATION,
            IMAGE_SIX_AXIS_COLOR_R,
            IMAGE_SIX_AXIS_COLOR_G,
            IMAGE_SIX_AXIS_COLOR_B,
            IMAGE_SIX_AXIS_COLOR_C,
            IMAGE_SIX_AXIS_COLOR_M,
            IMAGE_SIX_AXIS_COLOR_Y,
            IMAGE_GAMMA,
        ] {
            p.set_enabled(c, false);
        }
        p.set_value(PIPPBP_AUDIO_SWITCH, 0);
        p.set_value(PIPPBP_DISPLAY_SWITCH, 0);
        p.set_enabled(GAMING_SDRBRIGHTNESS, false);
    } else {
        let pbp_or_pip = dev(107) == 1 || dev(92) == 1;
        if p.value(GAMING_AI_VISION) > 0 && p.enabled(GAMING_AI_VISION) && dev(107) == 1 && dev(108) == 2 {
            patch(&mut pre, p, &[21, 107, 108])?;
        }
        if p.value(GLOBAL_HDMICEC) == 1 && p.enabled(GLOBAL_HDMICEC) && pbp_or_pip {
            patch(&mut pre, p, &[146, 107, 92])?;
        }
        if p.value(IMAGE_SCREEN_SIZE) == 3 {
            // The app compares the raw status byte with 31 (0x1F), not with '1'.
            if status[35] == 31 {
                if pbp_or_pip {
                    patch(&mut pre, p, &[70, 107, 92])?;
                }
            } else {
                p.set_value(IMAGE_SCREEN_SIZE, dev(70));
            }
        }
        if p.value(IMAGE_SCREEN_SIZE) == 5 && (pbp_or_pip || dev(38) == 1) {
            patch(&mut pre, p, &[70, 107, 92, 38])?;
        }
        let ss = p.value(IMAGE_SCREEN_SIZE);
        if (ss == 7 || ss == 8) && pbp_or_pip {
            patch(&mut pre, p, &[70, 107, 92])?;
        }
        if p.value(GAMING_DSC) == 1 && pbp_or_pip {
            patch(&mut pre, p, &[38, 107, 92])?;
        }
        if p.enabled(GLOBAL_HDMI2_1) && (pbp_or_pip || dev(70) == 5) {
            patch(&mut pre, p, &[107, 92, 70])?;
        }
        if (p.value(PIPPBP_PIPSWITCH) == 1 || p.value(PIPPBP_PBPSWITCH) == 1) && dev(38) == 1 {
            patch(&mut pre, p, &[107, 92, 38, 40])?;
        }
    }
    if status[24] == b'0' {
        p.set_value(PERFESSIONAL_IMAGE_ANTI_BLUR, dev(34));
    }
    p.set_value(PIPPBP_PBPCUSTOMIZE_ADJUSTMENT, 0);
    Ok(PreSend { preliminary: pre })
}
