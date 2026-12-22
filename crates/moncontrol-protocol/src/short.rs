//! GI's short read commands: one setting per 64-byte report.
//!
//! Monitors without the combined report answer only these. Each query is `58` + a 5-byte command
//! code + CR; the answer is `5b` + the same code + three value bytes + CR, or `6b00;3…` when the
//! monitor has no such setting. Evidence: GI 0.1.4.11 (`Nuvoton.GetReturnValue`,
//! `ProfileInfo.BuildGetCommand`, `GlobalSetting.GetCmds`), checked against the
//! MPG 322UR QD-OLED X24's replies (`tests/short.rs`).
//!
//! [`READS`] is the whole list a probe may send. It holds reads only: GI's own load sequence also
//! writes ECOMode (99) and GameTimerSettingSelection (28), and that is never copied.

/// How the three value bytes are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueKind {
    /// Three digits (`070` is 70). A digit can exceed 9 (`00<` is 12).
    Decimal,
    /// Only the last byte counts.
    LastByte,
    /// Three separate values, such as red, green and blue.
    Bytes,
    /// A picture-mode code. Its meaning depends on the model.
    Mode,
}

/// One read command from GI's `CommandType` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortRead {
    /// `CommandType`.
    pub id: u16,
    pub name: &'static str,
    pub query: &'static [u8; 8],
    pub kind: ValueKind,
}

/// A decoded answer to a [`ShortRead`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortValue {
    Number(i32),
    Bytes([u8; 3]),
    Mode([u8; 2]),
    /// `6b00;3…`: the monitor has no value for this command.
    Refused,
}

/// UART version read, CommandType 62: `5b00150V20` is version 20.
pub const UART_VERSION_QUERY: &[u8; 8] = b"5800150\r";

const REFUSED_PREFIX: &[u8] = b"6b00;3";

const fn c(id: u16, name: &'static str, query: &'static [u8; 8], kind: ValueKind) -> ShortRead {
    ShortRead { id, name, query, kind }
}

use ValueKind::{Bytes, Decimal, LastByte, Mode};

/// Every command GI reads from any of its 103 short-command models, by `CommandType`.
pub static READS: &[ShortRead] = &[
    c(1, "GamingMode", b"5800200\r", Decimal),
    c(2, "BlackEqualizer", b"5800210\r", Decimal),
    c(3, "ResponseTime", b"5800220\r", Decimal),
    c(5, "HDCR", b"5800240\r", Decimal),
    c(6, "GameLatencyFree", b"5800290\r", Decimal),
    c(7, "FPSCounter", b"5800250\r", Decimal),
    c(8, "GameTimer", b"5800260\r", Decimal),
    c(9, "Crosshair", b"5800270\r", LastByte),
    c(10, "AdaptiveSync", b"5800280\r", Decimal),
    c(11, "ScreenSize", b"58002:0\r", Decimal),
    c(12, "Perfessional", b"5800300\r", Decimal),
    c(13, "EyeCare", b"5800310\r", Decimal),
    c(14, "ImageAntiBlur", b"5800230\r", Decimal),
    c(15, "ContrastEnhance", b"5800340\r", Decimal),
    c(16, "Brightness", b"5800400\r", Decimal),
    c(17, "Contrast", b"5800410\r", Decimal),
    c(18, "Sharpness", b"5800420\r", Decimal),
    c(19, "ColorTemperature", b"5800430\r", Decimal),
    c(20, "InputSource", b"5800500\r", Decimal),
    c(24, "Transparency", b"5800810\r", Decimal),
    c(25, "OSDTimeOut", b"5800820\r", Decimal),
    c(27, "FPSCounterLoc", b"5800251\r", Decimal),
    c(30, "GameTimerCounterLoc", b"5800263\r", Decimal),
    c(34, "PIPPBPOff", b"5800600\r", Decimal),
    c(35, "PBPSource", b"5800610\r", Decimal),
    c(36, "PIPSource", b"5800620\r", Decimal),
    c(37, "PIPSize", b"5800630\r", Decimal),
    c(38, "PIPLoc", b"5800640\r", Decimal),
    c(39, "Information", b"5800830\r", Decimal),
    c(40, "Color", b"5800434\r", Bytes),
    c(44, "NaviKeyUp", b"5800900\r", Decimal),
    c(45, "NaviKeyDown", b"5800910\r", Decimal),
    c(46, "NaviKeyLeft", b"5800920\r", Decimal),
    c(47, "NaviKeyRight", b"5800930\r", Decimal),
    c(49, "AudioSelect", b"5800850\r", Decimal),
    c(50, "CurMode", b"5800120\r", Mode),
    c(61, "AspectRatio", b"5800435\r", Decimal),
    c(64, "FreeSyncStatus", b"5800160\r", Decimal),
    c(65, "RefreshRateHz", b"5800170\r", Decimal),
    c(77, "Nightvision", b"58002;0\r", Decimal),
    c(79, "P1Source", b"5800650\r", Decimal),
    c(80, "P2Source", b"5800660\r", Decimal),
    c(81, "P3Source", b"5800670\r", Decimal),
    c(82, "P4Source", b"5800680\r", Decimal),
    c(83, "HDR", b"5800190\r", Decimal),
    c(88, "DeepSleep", b"5800880\r", Decimal),
    c(89, "ECOFriendly", b"5800890\r", Decimal),
    c(92, "AutoScan", b"5800510\r", Decimal),
    c(93, "HDMICEC", b"58008:0\r", Decimal),
    c(94, "OptixScope", b"58002A0\r", Decimal),
    c(95, "OptixScopeSize", b"58002A1\r", Decimal),
    c(96, "OptixScopeRatio", b"58002A2\r", Decimal),
    c(98, "PBPMode", b"58006=0\r", Decimal),
    c(99, "ECOMode", b"58008?0\r", Decimal),
    c(102, "AutoBrightnessControl", b"58008<1\r", Decimal),
    c(103, "AmbientRGBLight", b"58008<2\r", Decimal),
    c(104, "SoundTune", b"58008=0\r", Decimal),
    c(105, "KVM", b"58008>0\r", Decimal),
    c(106, "SmartCrosshairColor", b"5800271\r", Decimal),
    c(107, "DPOverClocking", b"58008;0\r", Decimal),
    c(108, "AutoBrightnessCustom", b"58008<3\r", Decimal),
    c(110, "PBPSource1", b"5800611\r", Decimal),
    c(111, "PBPSource2", b"5800612\r", Decimal),
    c(113, "HDMI2_1", b"58008@0\r", Decimal),
    c(114, "LocalDimming", b"5800490\r", Decimal),
    c(115, "PixelShift", b"5800;00\r", Decimal),
    c(118, "StaticScreenDetection", b"5800;20\r", Decimal),
    c(119, "MysticLight", b"5800860\r", Decimal),
    c(120, "RGBBrightness", b"5800740\r", Decimal),
    c(121, "DisplayHDR", b"58004:0\r", Decimal),
    c(122, "TypeCPDCharge", b"58008A0\r", Decimal),
    c(123, "StaticScreenDetectionStartin", b"5800;21\r", Decimal),
    c(124, "StaticScreenDetectionTimerequired", b"5800;22\r", Decimal),
    c(125, "StaticScreenDetectionReducingLevel", b"5800;23\r", Decimal),
    c(136, "MultiLogoDetection", b"5800;50\r", Decimal),
    c(137, "MultiLogoDetectionReducingLevel", b"5800;51\r", Decimal),
    c(138, "TaskbarDetection", b"5800;60\r", Decimal),
    c(139, "TaskbarDetectionReducingLevel", b"5800;61\r", Decimal),
    c(140, "BoundaryDetection", b"5800;70\r", Decimal),
    c(141, "BoundaryDetectionReducingLevel", b"5800;71\r", Decimal),
    c(143, "AI_Vision", b"58002B0\r", Decimal),
    c(144, "ProtectNotice", b"5800;90\r", Decimal),
    c(148, "DSC", b"58002D0\r", Decimal),
    c(149, "PowerLED", b"58008B0\r", Decimal),
    c(150, "PanelResolutionType", b"58001;0\r", Decimal),
    c(151, "V_SplitDetection", b"5800;80\r", Decimal),
    c(152, "V_SplitDetectionReducingLevel", b"5800;81\r", Decimal),
    c(153, "AIDualMode", b"58002E0\r", Decimal),
    c(155, "HaloDimming", b"58004A0\r", Decimal),
    c(156, "BrightnessUniformity", b"58004?0\r", Decimal),
    c(157, "Saturation", b"58004;2\r", Decimal),
    c(158, "SaturationRGB", b"58004;0\r", Bytes),
    c(159, "SaturationCMY", b"58004;1\r", Bytes),
    c(160, "Hue", b"58004<2\r", Decimal),
    c(161, "HueRGB", b"58004<0\r", Bytes),
    c(162, "HueCMY", b"58004<1\r", Bytes),
    c(163, "Gamma", b"58004@0\r", Decimal),
    c(201, "LocalDimming_Custom", b"5800491\r", Decimal),
];

pub fn by_id(id: u16) -> Option<&'static ShortRead> {
    READS.iter().find(|r| r.id == id)
}

/// The three value bytes of the answer to `query`, without the `0x30` offset removed.
/// `raw` may start with the report ID. `None` when it isn't a well-formed answer to `query`.
fn value_bytes(query: &[u8; 8], raw: &[u8]) -> Option<[u8; 3]> {
    let body = raw.strip_prefix(&[0x01]).unwrap_or(raw);
    let rest = body.strip_prefix(b"5b")?.strip_prefix(&query[2..7])?;
    match rest {
        [a, b, c, b'\r', padding @ ..] if padding.iter().all(|&p| p == 0) => Some([*a, *b, *c]),
        _ => None,
    }
}

/// Whether `raw` is the monitor's refusal. It doesn't say which command it answers.
pub fn is_refusal(raw: &[u8]) -> bool {
    raw.strip_prefix(&[0x01]).unwrap_or(raw).starts_with(REFUSED_PREFIX)
}

/// The UART version in an answer to [`UART_VERSION_QUERY`].
pub fn decode_uart_version(raw: &[u8]) -> Option<u8> {
    match value_bytes(UART_VERSION_QUERY, raw)? {
        [b'V', tens @ b'0'..=b'9', ones @ b'0'..=b'9'] => Some((tens - b'0') * 10 + (ones - b'0')),
        _ => None,
    }
}

impl ShortRead {
    /// Whether `raw` answers this command, whatever its value.
    pub fn is_answer(&self, raw: &[u8]) -> bool {
        let body = raw.strip_prefix(&[0x01]).unwrap_or(raw);
        body.strip_prefix(b"5b").is_some_and(|b| b.starts_with(&self.query[2..7]))
    }

    /// Decode an answer. `None` when it is malformed or answers another command.
    pub fn decode(&self, raw: &[u8]) -> Option<ShortValue> {
        if is_refusal(raw) {
            return Some(ShortValue::Refused);
        }
        let v = value_bytes(self.query, raw)?;
        if self.kind == Mode {
            return Some(ShortValue::Mode([v[1], v[2]]));
        }
        let d = [v[0].checked_sub(0x30)?, v[1].checked_sub(0x30)?, v[2].checked_sub(0x30)?];
        Some(match self.kind {
            Decimal => ShortValue::Number(i32::from(d[0]) * 100 + i32::from(d[1]) * 10 + i32::from(d[2])),
            LastByte => ShortValue::Number(i32::from(d[2])),
            Bytes | Mode => ShortValue::Bytes(d),
        })
    }
}
