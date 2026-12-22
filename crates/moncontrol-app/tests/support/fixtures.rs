//! Synthetic MPG 322UR QD-OLED X24 reports and Gaming Intelligence export.
use super::{MODEL, TempFile};
use moncontrol_protocol::models::mpg322ur_x24::{codec::*, mode::Mode, profiles};
use serde_json::{Value, json};

type Reports = (Vec<u8>, Vec<u8>);

/// User mode, manual brightness 70. Values use the codec's 0x30 bias.
/// Status 1 enables controls and modes, except the two HDR indicators.
pub fn sdr() -> Reports {
    let mut v = vec![0; PAYLOAD_LEN];
    let mut s = vec![0; PAYLOAD_LEN];
    v[..6].copy_from_slice(VALUES_HEADER);
    v[6..VALUES_CR].fill(b'0');
    v[VALUES_CR] = b'\r';
    s[..6].copy_from_slice(STATUS_HEADER);
    s[6..STATUS_CR].fill(b'1');
    s[STATUS_CR] = b'\r';
    s[26] = b'0';
    s[115] = b'0';
    v[40] = b'1'; // Adaptive-Sync conflicts with SLMB.
    v[71] += Mode::User.index() as u8;
    v[72] += 70;
    v[73] += 70;
    v[74] += 2;
    v[77..80].fill(b'0' + 100);
    v[81..88].fill(b'0' + 50);
    v[88] += 2;
    v[89] = b'2'; // Current input.
    // Expand static screen, multi-logo, auto-dim and multi-icon controls.
    for offset in [115, 119, 127, 178] {
        v[offset] = b'1';
    }
    v[132] = b'1'; // RGB LED on.
    v[152..161].copy_from_slice(b"255255255"); // Crosshair RGB uses decimal digits.
    (v, s)
}

/// MPG 341CQR QD-OLED X36: the same fields in a shorter report. It parses a field only while the
/// status enables it; Brightness (70) and PBP are disabled, Contrast (70) isn't.
pub fn mpg341cqr_qd_oled_x36_disabled() -> Reports {
    let (mut v, mut s) = sdr();
    v[185] = b'\r';
    v[186..].fill(0);
    s[53] = b'0';
    s[66] = b'0';
    (v, s)
}

/// MPG 271QR QD-OLED X50: the same fields in a shorter report. Static Screen Detection and Auto
/// DIM Control are on, at the protocol levels 2 and 5.
pub fn mpg271qr_qd_oled_x50() -> Reports {
    let (mut v, s) = sdr();
    v[161] = b'\r';
    v[162..].fill(0);
    v[118] = b'2';
    v[130] = b'5';
    (v, s)
}

/// True Black 500 or EOTF Boost, with HDR brightness at 80.
pub fn hdr(boost: bool) -> Reports {
    let (mut v, mut s) = sdr();
    s[26] = b'1';
    s[115] = b'1';
    v[37] = if boost { b'2' } else { b'0' };
    v[180] += 80;
    (v, s)
}

/// Auto disables manual brightness but retains its wire value.
pub fn auto() -> Reports {
    let (mut v, mut s) = sdr();
    v[29] = b'1';
    s[53] = b'0';
    (v, s)
}

/// Presence sensing with adaptive dim enabled.
pub fn adaptive_dim() -> Reports {
    let (mut v, s) = sdr();
    v[22] = b'1';
    v[28] = b'1';
    (v, s)
}

/// Expand the protocol field paths into GI's nested command and scalar objects.
pub fn export() -> String {
    let (v, s) = sdr();
    let data = MODEL.capture_profile(&v, &s).unwrap().data;
    let profile = profiles::from_data(Mode::User, &data).unwrap();
    let mut item = json!({"ModelIndex":MODEL.info().gi_model_index});
    let mut put = |path: &str, value: Value| {
        if let Some((group, field)) = path.split_once('.') {
            item[group][field] = value;
        } else {
            item[path] = value;
        }
    };
    for (path, c) in profile.cmd_fields() {
        put(
            path,
            json!({"CmdValue":c.value,"Enabled":c.enabled,"Visible":c.visible}),
        );
    }
    for (path, flag, n) in profile.num_fields() {
        put(path, if flag { json!(n != 0) } else { json!(n) });
    }
    Value::Array(
        Mode::ALL
            .into_iter()
            .map(|mode| {
                let mut entry = item.clone();
                entry["Type"] = json!(mode.app_value());
                entry["CurMode"]["CmdValue"] = json!(mode.index());
                if mode == Mode::Rts {
                    entry["Image"]["Brightness"]["CmdValue"] = json!(90);
                }
                entry
            })
            .collect(),
    )
    .to_string()
}

pub fn export_file() -> TempFile {
    let file = TempFile::new("gi");
    std::fs::write(&file.0, export()).unwrap();
    file
}
