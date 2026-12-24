//! GI 0.1.4.11 ProfileInfo.BuildGetCommand + GlobalSetting.GetCmds.
//! Each row starts an inclusive UART range. V49 alone reads ECO.
use crate::{
    catalog::*,
    error::CodecError,
    model::Snapshot,
    short::{self, ShortValue},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ShortModel {
    #[serde(rename = "mpg271qrx_qd_oled")]
    Mpg271qrx,
    #[serde(rename = "mpg321urx_qd_oled")]
    Mpg321urx,
    #[serde(rename = "mpg341cqpx_qd_oled")]
    Mpg341cqpx,
    #[serde(rename = "mpg491cqpx_qd_oled")]
    Mpg491cqpx,
    #[serde(rename = "mpg321curx_qd_oled")]
    Mpg321curx,
    #[serde(rename = "mpg322urx_qd_oled")]
    Mpg322urx,
    #[serde(rename = "mpg272urx_qd_oled")]
    Mpg272urx,
    #[serde(rename = "mpg321urxw_qd_oled")]
    Mpg321urxw,
    #[serde(rename = "mpg273cqr")]
    Mpg273cqr,
    #[serde(rename = "mpg273cqrx_qd")]
    Mpg273cqrxQd,
    #[serde(rename = "mpg323cqr")]
    Mpg323cqr,
    #[serde(rename = "mag273cqr")]
    Mag273cqr,
    #[serde(rename = "mpg341qr")]
    Mpg341qr,
    #[serde(rename = "mpg321qrf_qd")]
    Mpg321qrfQd,
    #[serde(rename = "mpg321ur_qd")]
    Mpg321urQd,
    #[serde(rename = "mpg273cqr_qd")]
    Mpg273cqrQd,
    #[serde(rename = "mpg321ur_qd_xbox_edition")]
    Mpg321urQdXboxEdition,
    #[serde(rename = "mag401qr")]
    Mag401qr,
    #[serde(rename = "mag321qr_qd")]
    Mag321qrQd,
    #[serde(rename = "mag275cqrxf")]
    Mag275cqrxf,
    #[serde(rename = "meg342c_qd_oled")]
    Meg342cQdOled,
    #[serde(rename = "mag325cqrxf")]
    Mag325cqrxf,
    #[serde(rename = "mag325cqrf_qd")]
    Mag325cqrfQd,
    #[serde(rename = "mag275cqrf_qd")]
    Mag275cqrfQd,
    #[serde(rename = "mag323upf")]
    Mag323upf,
    #[serde(rename = "mag274upf")]
    Mag274upf,
    #[serde(rename = "mag322upf")]
    Mag322upf,
    #[serde(rename = "mag341cqp_qd_oled")]
    Mag341cqpQdOled,
    #[serde(rename = "mag274qrf_qd_e2")]
    Mag274qrfQdE2,
    #[serde(rename = "mpg491cqp_qd_oled")]
    Mpg491cqpQdOled,
    #[serde(rename = "mpg274urf_qd")]
    Mpg274urfQd,
    #[serde(rename = "mpg275cqrxf")]
    Mpg275cqrxf,
    #[serde(rename = "mpg325cqrxf")]
    Mpg325cqrxf,
    #[serde(rename = "mag274qrf_qd_e2_mh")]
    Mag274qrfQdE2Mh,
    #[serde(rename = "mag275cqrf_qd_e2")]
    Mag275cqrfQdE2,
    #[serde(rename = "mpg345cqr_qd")]
    Mpg345cqrQd,
    #[serde(rename = "mag325cqrf_qd_e2")]
    Mag325cqrfQdE2,
    #[serde(rename = "mag322urdfe16")]
    Mag322urdfe16,
    #[serde(rename = "mag272urdfe16")]
    Mag272urdfe16,
    #[serde(rename = "mpg346cqrfx24")]
    Mpg346cqrfx24,
    #[serde(rename = "mpg274urdfwe16m")]
    Mpg274urdfwe16m,
    #[serde(rename = "mpg242rx60n")]
    Mpg242rx60n,
    #[serde(rename = "mpg27c")]
    Mpg27c,
    #[serde(rename = "mpg27cq")]
    Mpg27cq,
    #[serde(rename = "mag241c")]
    Mag241c,
    #[serde(rename = "mag271c")]
    Mag271c,
    #[serde(rename = "mag241cr")]
    Mag241cr,
    #[serde(rename = "mag271cr")]
    Mag271cr,
    #[serde(rename = "mag271cqr")]
    Mag271cqr,
    #[serde(rename = "mpg27cq2")]
    Mpg27cq2,
    #[serde(rename = "mag321cqr")]
    Mag321cqr,
    #[serde(rename = "mag321curv")]
    Mag321curv,
    #[serde(rename = "mag271r")]
    Mag271r,
    #[serde(rename = "mag322cqrv")]
    Mag322cqrv,
    #[serde(rename = "mpg341cqr")]
    Mpg341cqr,
    #[serde(rename = "mag271v")]
    Mag271v,
    #[serde(rename = "mpg341cqrv")]
    Mpg341cqrv,
    #[serde(rename = "mag251rx")]
    Mag251rx,
    #[serde(rename = "mag271qr")]
    Mag271qr,
    #[serde(rename = "mag272crx")]
    Mag272crx,
    #[serde(rename = "mag272cqr")]
    Mag272cqr,
    #[serde(rename = "mag272r")]
    Mag272r,
    #[serde(rename = "mag272qr")]
    Mag272qr,
    #[serde(rename = "mag322cqr")]
    Mag322cqr,
    #[serde(rename = "mag322cr")]
    Mag322cr,
    #[serde(rename = "mag272c")]
    Mag272c,
    #[serde(rename = "mag272")]
    Mag272,
    #[serde(rename = "mag270cr")]
    Mag270cr,
    #[serde(rename = "mag271cqp")]
    Mag271cqp,
    #[serde(rename = "mag272qp")]
    Mag272qp,
    #[serde(rename = "mag272cr")]
    Mag272cr,
    #[serde(rename = "mag322c")]
    Mag322c,
    #[serde(rename = "mag301cr")]
    Mag301cr,
    #[serde(rename = "mag273")]
    Mag273,
    #[serde(rename = "mag273r")]
    Mag273r,
    #[serde(rename = "mag240cr")]
    Mag240cr,
    #[serde(rename = "mag274")]
    Mag274,
    #[serde(rename = "mag274r")]
    Mag274r,
    #[serde(rename = "mag271vcr")]
    Mag271vcr,
    #[serde(rename = "mpg343cqr")]
    Mpg343cqr,
    #[serde(rename = "mag274qrf")]
    Mag274qrf,
    #[serde(rename = "mag274qrf_qd")]
    Mag274qrfQd,
    #[serde(rename = "ag321cr")]
    Ag321cr,
    #[serde(rename = "ag321cqr")]
    Ag321cqr,
    #[serde(rename = "mag324cp")]
    Mag324cp,
    #[serde(rename = "pag304cr2")]
    Pag304cr2,
    #[serde(rename = "mag272cqp")]
    Mag272cqp,
    #[serde(rename = "mag322cqp")]
    Mag322cqp,
    #[serde(rename = "mag301rf")]
    Mag301rf,
    #[serde(rename = "mag245r")]
    Mag245r,
    #[serde(rename = "mag275r")]
    Mag275r,
    #[serde(rename = "mag273r2")]
    Mag273r2,
    #[serde(rename = "mag301cr3")]
    Mag301cr3,
    #[serde(rename = "mag274r2")]
    Mag274r2,
    #[serde(rename = "mag2742")]
    Mag2742,
    #[serde(rename = "mag2732")]
    Mag2732,
    #[serde(rename = "mag321qr")]
    Mag321qr,
    #[serde(rename = "mag274qrx")]
    Mag274qrx,
    #[serde(rename = "mag245r2")]
    Mag245r2,
    #[serde(rename = "mag275r2")]
    Mag275r2,
    #[serde(rename = "mag274cp")]
    Mag274cp,
    #[serde(rename = "mag281urf")]
    Mag281urf,
    #[serde(rename = "mag281urv")]
    Mag281urv,
}

// PageFactory.GetModeList and MonitorMode. GI explicitly labels 8 sRGB.
pub const MODES: &[&str] = &[
    "premium_color",
    "user",
    "fps",
    "racing",
    "rts",
    "rpg",
    "reader",
    "cinema",
    "designer",
    "srgb",
    "adobe_rgb",
    "display_p3",
    "eco",
];

struct Catalog {
    ids: Vec<(u16, usize)>,
    settings: Vec<SettingInfo>,
}

#[rustfmt::skip] // a table laid out by hand
mod data;
pub mod write;

// ConvertByteToModeValue implementations grouped by identical explicit returns.
// GI returns User on fall-through. Only 00 and 10 actually encode User.
#[derive(Clone, Copy)]
enum Converter {
    Base,
    Rgb,
    QdV2,
    Adobe,
    AlternateAdobe,
    Eco,
    DisplayP3,
    Full,
    Calibration,
    V2,
}

impl Converter {
    fn decode(self, pair: [u8; 2]) -> Option<&'static str> {
        use Converter::*;
        const KEYS: &[&str] = &[
            "user",
            "fps",
            "racing",
            "rts",
            "rpg",
            "reader",
            "cinema",
            "designer",
            "srgb",
            "adobe_rgb",
            "display_p3",
            "eco",
            "calibration_1",
            "calibration_2",
            "calibration_3",
            "premium_color",
        ];
        let index = match (self, pair) {
            (_, [b'0', n @ b'0'..=b'4']) => n - b'0',
            (_, [b'1', b'0']) => 0,
            (QdV2, [b'1', b':']) => return None,
            (V2 | QdV2, [b'0', b'5']) => 5,
            (V2 | QdV2, [b'1', n @ b'1'..=b':']) => n - b'1' + 6,
            (_, [b'1', n @ b'1'..=b'4']) => n - b'1' + 5,
            (Rgb, [b'1', n @ b'5'..=b'6']) => n - b'5' + 9,
            (Adobe, [b'1', b'5']) | (AlternateAdobe, [b'1', b'7']) => 9,
            (DisplayP3, [b'1', b'6']) => 10,
            (Eco | DisplayP3, [b'1', b'7']) => 11,
            (Full | Calibration, [b'1', n @ b'5'..=b'7']) => n - b'5' + 9,
            (Calibration, [b'1', n @ b'8'..=b':']) => n - b'8' + 12,
            _ => return None,
        };
        Some(KEYS[usize::from(index)])
    }
}

impl ShortModel {
    pub fn picture_modes(self) -> &'static [&'static str] {
        self.modes(None)
    }

    pub fn modes_at(self, version: u8) -> &'static [&'static str] {
        if version > 99 {
            return &[];
        }
        self.modes(Some(version))
    }

    pub fn reads(self, uart: Option<u8>) -> &'static [u16] {
        self.ranges()
            .iter()
            .rev()
            .find(|(from, _)| uart.is_some_and(|u| u <= 99 && u >= *from))
            .map_or(&[], |(_, ids)| *ids)
    }

    // Catalog is the union over firmware revisions, in first-seen order.
    fn table(self) -> &'static Catalog {
        static TABLE: std::sync::LazyLock<std::collections::BTreeMap<ShortModel, Catalog>> =
            std::sync::LazyLock::new(|| {
                let mut all = std::collections::BTreeMap::new();
                for info in crate::model::MODELS {
                    let crate::model::ModelId::Short(m) = info.id else { continue };
                    let mut ids = Vec::new();
                    for &(_, reads) in m.ranges() {
                        for &id in reads {
                            if id != 50 && !ids.contains(&(id, 0)) {
                                let channels = if matches!(id, 40 | 158 | 159 | 161 | 162) { 3 } else { 1 };
                                ids.extend((0..channels).map(|channel| (id, channel)));
                            }
                        }
                    }
                    let settings = ids.iter().map(|&(id, channel)| setting(m, id, channel)).collect();
                    all.insert(m, Catalog { ids, settings });
                }
                all
            });
        &TABLE[&self]
    }

    pub fn catalog(self) -> &'static [SettingInfo] {
        &self.table().settings
    }

    // Dump/IPC values are UART followed by one 11-byte body per scheduled query.
    // A zero-filled slot is silence. There is no status report.
    pub fn validate(self, values: &[u8]) -> Result<(), CodecError> {
        check_len(values, 11 * (1 + self.reads(uart(values)).len()))
    }

    /// Command 83 is the dedicated HDR query. Only accept the known binary encodings.
    pub fn hdr(self, values: &[u8]) -> Option<bool> {
        match self.body(values, 83)? {
            b"5b00190000\r" => Some(false),
            b"5b00190001\r" => Some(true),
            _ => None,
        }
    }

    fn body(self, values: &[u8], id: u16) -> Option<&[u8]> {
        let index = self.reads(uart(values)).iter().position(|&n| n == id)?;
        values.get(11 * (index + 1)..11 * (index + 2))
    }

    fn value(self, values: &[u8], id: u16) -> Option<ShortValue> {
        short::by_id(id)?.decode(self.body(values, id)?)
    }

    pub fn mode(self, values: &[u8]) -> Option<&'static str> {
        self.validate(values).ok()?;
        let ShortValue::Mode(pair) = self.value(values, 50)? else { return None };
        let version = uart(values)?;
        let key = self.converter(version).decode(pair)?;
        let modes = self.modes_at(version);
        if key == "srgb" && modes.contains(&"hdr_mode") {
            return Some("hdr_mode");
        }
        modes.contains(&key).then_some(key)
    }

    pub fn snapshot(self, values: &[u8], status: &[u8]) -> Result<Snapshot, CodecError> {
        self.validate(values)?;
        check_status(status)?;
        let settings = self
            .table()
            .ids
            .iter()
            .zip(self.catalog())
            .map(|(&(id, channel), s)| {
                let value = match self.value(values, id) {
                    Some(ShortValue::Number(n)) => Some(n),
                    // Nuvoton.GetReturnValue: Color, Saturation and Hue carry RGB or CMY in wire order.
                    Some(ShortValue::Bytes(rgb)) => Some(i32::from(rgb[channel])),
                    _ => None,
                };
                let n = value.unwrap_or(-1);
                SettingView {
                    id: s.id,
                    label: s.label,
                    group: s.group,
                    domain: match id {
                        11 => screen_size(self, uart(values)),
                        12 => professional(self, uart(values)),
                        _ => s.domain,
                    },
                    risk: s.risk,
                    notes: s.notes,
                    value: n,
                    ui_value: value.map_or(-1, |v| v + s.ui_offset),
                    available: value.is_some(),
                    writable: false,
                }
            })
            .collect();
        Ok(Snapshot { mode: self.mode(values).unwrap_or("unknown"), available_modes: vec![], settings })
    }
}

pub fn uart(values: &[u8]) -> Option<u8> {
    short::decode_uart_version(values.get(..11)?)
}

fn check_len(bytes: &[u8], expected: usize) -> Result<(), CodecError> {
    if bytes.len() == expected { Ok(()) } else { Err(CodecError::BadLength { expected, got: bytes.len() }) }
}

pub fn check_status(status: &[u8]) -> Result<(), CodecError> {
    check_len(status, 0)
}

// GetModeTemplate 4036, 5D5B, 61D4, 591C, 686A and 70E2.
// GetModeList omits ECO on some models (including MAG272URDFE16 since V21)
// and also sRGB on MPG346CQRFX24.
fn professional(model: ShortModel, version: Option<u8>) -> Domain {
    const OPTIONS: &[(i32, &str)] =
        &[(0, "User"), (1, "Reader"), (2, "Cinema"), (3, "Designer"), (4, "sRGB"), (5, "ECO")];
    let modes = model.modes(version);
    if modes.contains(&"hdr_mode") {
        return Domain::Enum { options: &[(0, "User"), (1, "Reader"), (2, "Cinema"), (3, "Designer"), (4, "HDR")] };
    }
    let len = 4 + usize::from(modes.contains(&"srgb")) + usize::from(modes.contains(&"eco"));
    Domain::Enum { options: &OPTIONS[..len] }
}

// ScreenSizeItemList in ValueConvertToItem wire order.
fn screen_size(model: ShortModel, version: Option<u8>) -> Domain {
    Domain::Enum { options: model.sizes(version) }
}

// GI 0.1.4.11 ProfileInfo and the setting constructors bind CommandType to fields.
// Share presentation metadata only. In particular, the long-command option lists
// and write evidence do not describe this protocol.
fn setting(model: ShortModel, id: u16, channel: usize) -> SettingInfo {
    let (key, label, group, ui_offset) = match id {
        2 => ("black_equalizer", "Black Equalizer", "gaming", 0),
        6 => ("game_latency_free", "Game Latency Free", "gaming", 0),
        61 => ("aspect_ratio", "Aspect Ratio", "image", 0),
        64 => ("free_sync_status", "FreeSync Status", "gaming", 0),
        79 => ("p1_source", "P1 Source", "pip", 0),
        80 => ("p2_source", "P2 Source", "pip", 0),
        81 => ("p3_source", "P3 Source", "pip", 0),
        82 => ("p4_source", "P4 Source", "pip", 0),
        1 => ("gaming_mode", "Gaming Mode", "gaming", 0),
        5 => ("hdcr", "HDCR", "image", 0),
        7 => shared("refresh_rate_overlay"),
        8 => shared("alarm_clock"),
        9 => shared("crosshair_icon"),
        10 => shared("adaptive_sync"),
        11 => shared("screen_size"),
        12 => ("professional_mode", "Professional Mode", "image", 0),
        13 => shared("low_blue_light"),
        14 => shared("mprt"),
        15 => shared("image_enhancement"),
        16 => shared("brightness"),
        17 => shared("contrast"),
        18 => shared("sharpness"),
        19 => shared("color_temperature"),
        20 => shared("input_source"),
        24 => shared("osd_transparency"),
        25 => shared("osd_timeout"),
        27 => shared("refresh_rate_position"),
        30 => shared("alarm_clock_position"),
        34 => ("pip_pbp_mode", "PIP/PBP Mode", "pip", 0),
        36 => ("pip_source", "PIP Source", "pip", 0),
        37 => shared("pip_size"),
        38 => shared("pip_position"),
        39 => shared("info_on_screen"),
        40 => shared(["color_r", "color_g", "color_b"][channel]),
        44 => ("navi_key_up", "Navi Key Up", "system", 0),
        45 => ("navi_key_down", "Navi Key Down", "system", 0),
        46 => ("navi_key_left", "Navi Key Left", "system", 0),
        47 => ("navi_key_right", "Navi Key Right", "system", 0),
        65 => ("refresh_rate_hz", "Refresh Rate (Hz)", "gaming", 0),
        77 => ("night_vision", "Night Vision", "gaming", 0),
        83 => ("hdr", "HDR Active", "image", 0),
        88 => ("power_button", "Power Button", "system", 0),
        92 => shared("auto_scan"),
        93 => shared("hdmi_cec"),
        94 => shared("optix_scope"),
        95 => ("optix_scope_size", "Optix Scope Size", "gaming", 0),
        96 => shared("optix_scope_ratio"),
        98 => ("pbp_mode", "PBP Mode", "pip", 0),
        99 => ("eco_mode", "ECO Mode", "system", 0),
        105 => shared("kvm_upstream"),
        106 => ("smart_crosshair_color", "Smart Crosshair Color", "gaming", 0),
        110 => ("pbp_source_1", "PBP Source 1", "pip", 0),
        111 => ("pbp_source_2", "PBP Source 2", "pip", 0),
        113 => ("hdmi_2_1", "HDMI 2.1", "system", 0),
        115 => shared("pixel_shift"),
        118 => shared("static_screen_detection"),
        119 => shared("rgb_led"),
        120 => shared("rgb_brightness"),
        121 => shared("display_hdr"),
        122 => shared("type_c_pd_charge"),
        123 => shared("static_screen_start"),
        124 => shared("static_screen_required"),
        125 => shared("static_screen_level"),
        136 => shared("multi_logo_detection"),
        137 => shared("multi_logo_level"),
        138 => shared("taskbar_detection"),
        139 => shared("taskbar_level"),
        140 => shared("boundary_detection"),
        141 => shared("boundary_level"),
        143 => shared("ai_vision"),
        144 => shared("protect_notice"),
        148 => shared("dsc"),
        149 => shared("power_led"),
        150 => ("panel_resolution_type", "Panel Resolution Type", "system", 0),
        151 => shared("v_split_detection"),
        152 => shared("v_split_level"),
        3 => ("response_time", "Response Time", "gaming", 0),
        35 => ("pbp_source", "PBP Source", "pip", 0),
        49 => ("audio_select", "Audio Select", "system", 0),
        89 => ("eco_friendly", "ECO Friendly", "system", 0),
        102 => ("auto_brightness_control", "Auto Brightness Control", "system", 0),
        103 => ("ambient_rgb_light", "Ambient RGB Light", "system", 0),
        104 => ("sound_tune", "Sound Tune", "system", 0),
        107 => ("dp_overclocking", "DP Overclocking", "system", 0),
        108 => ("auto_brightness_custom", "Auto Brightness Custom", "system", 0),
        114 => ("local_dimming", "Local Dimming", "image", 0),
        153 => ("ai_dual_mode", "AI Dual Mode", "system", 0),
        155 => ("halo_dimming", "Halo Dimming", "image", 0),
        156 => ("brightness_uniformity", "Brightness Uniformity", "image", 0),
        160 => ("hue", "Hue", "image", 0),
        201 => ("local_dimming_custom", "Local Dimming Custom", "image", 0),
        158 => [
            ("saturation_r", "Saturation Red", "image", 0),
            ("saturation_g", "Saturation Green", "image", 0),
            ("saturation_b", "Saturation Blue", "image", 0),
        ][channel],
        159 => [
            ("saturation_c", "Saturation Cyan", "image", 0),
            ("saturation_m", "Saturation Magenta", "image", 0),
            ("saturation_y", "Saturation Yellow", "image", 0),
        ][channel],
        161 => {
            [("hue_r", "Hue Red", "image", 0), ("hue_g", "Hue Green", "image", 0), ("hue_b", "Hue Blue", "image", 0)]
                [channel]
        }
        162 => [
            ("hue_c", "Hue Cyan", "image", 0),
            ("hue_m", "Hue Magenta", "image", 0),
            ("hue_y", "Hue Yellow", "image", 0),
        ][channel],
        157 => shared("saturation"),
        163 => shared("gamma"),
        _ => unreachable!("unmapped short command"),
    };
    let domain = match id {
        // PageFactory.GetModeTemplate, short path 3FA1 onwards. Professional
        // indices differ from MonitorMode. Only name the evidenced entries.
        1 => Domain::Enum { options: &[(0, "User"), (1, "FPS"), (2, "Racing"), (3, "RTS"), (4, "RPG")] },
        12 => professional(model, None),
        11 => screen_size(model, None),
        // AspectRatioItemList default branch 093D.
        61 => Domain::Enum { options: &[(0, "4:3"), (1, "16:9")] },
        // ProfileInfo.BuildPIPSpecialCMD: 1 selects PIPSource, 2 selects PBPSource.
        34 => Domain::Enum { options: &[(0, "Off"), (1, "PIP"), (2, "PBP")] },
        // Standard GI profile flags (GamingSetting, PerfessionalSetting,
        // GlobalSetting and MSIOLEDCare); CMDExecutor.Run tests ECO against 1.
        5 | 7 | 8 | 10 | 13 | 14 | 39 | 83 | 92 | 93 | 94 | 99 | 118 | 122 | 136 | 138 | 140 | 148 | 149 | 151 => {
            Domain::Bool
        }
        // GetModeTemplate uses percentage units. The common PageCtrlViewModel
        // constructor supplies transparencyList, osdTimeOutList, ratioList,
        // startingInList, timeRequiredList and reducingLevelList.
        16 | 17 => Domain::Range { min: 0, max: 100 },
        24 => Domain::Range { min: 0, max: 5 },
        25 => Domain::Enum {
            options: &[(5, "5 s"), (10, "10 s"), (15, "15 s"), (20, "20 s"), (25, "25 s"), (30, "30 s")],
        },
        96 => Domain::Enum { options: &[(0, "x1.5"), (1, "x2"), (2, "x4")] },
        123 => Domain::Enum { options: &[(0, "50 s"), (1, "100 s")] },
        124 => Domain::Enum { options: &[(0, "120 s"), (1, "240 s")] },
        125 => Domain::Range { min: 0, max: 6 },
        _ => Domain::Numeric,
    };
    SettingInfo {
        id: key,
        label,
        group,
        risk: Risk::Blocked,
        domain,
        evidence: Evidence::UiDomain,
        ui_offset,
        notes: "Read-only GI short command",
    }
}

fn shared(key: &'static str) -> (&'static str, &'static str, &'static str, i32) {
    let (s, _) = crate::models::mpg322ur_x24::settings::find(key).expect("shared catalog key");
    (s.id, s.label, s.group, s.ui_offset)
}
