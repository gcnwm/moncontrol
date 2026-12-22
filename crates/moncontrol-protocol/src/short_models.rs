//! GI 0.1.4.11 ProfileInfo.BuildGetCommand + GlobalSetting.GetCmds.
//! Each row starts an inclusive UART range. V49 alone reads ECO.
use crate::{catalog::*, error::CodecError, model::Snapshot, short::{self, ShortValue}};
use serde::{Serialize, Deserialize};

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
}

// PageFactory.GetModeList and MonitorMode. GI explicitly labels 8 sRGB.
pub const MODES: &[&str] = &["premium_color", "user", "fps", "racing", "rts", "rpg",
    "reader", "cinema", "designer", "srgb", "adobe_rgb", "display_p3", "eco"];

struct Catalog {
    ids: Vec<(u16, usize)>,
    settings: Vec<SettingInfo>,
}

impl ShortModel {
    fn ranges(self) -> &'static [(u8, &'static [u16])] {
        match self {
            Self::Mpg271qrx => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122]),
                (17, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122]),
                (21, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 119, 120, 122, 149]),
                (49, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 119, 120, 122, 149]),
                (50, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 119, 120, 122, 149]),
            ],
            Self::Mpg321urx => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122]),
                (17, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122]),
                (21, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (49, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149]),
                (50, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
            ],
            Self::Mpg341cqpx => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122]),
                (17, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 122]),
                (21, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122, 149]),
                (49, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122, 149]),
                (50, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122, 149]),
            ],
            Self::Mpg491cqpx => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122, 149]),
                (17, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122, 149]),
                (49, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 113, 122, 149]),
                (50, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 113, 122, 149]),
            ],
            Self::Mpg321curx => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (17, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (49, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149]),
                (50, &[50, 83, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
            ],
            Self::Mpg322urx => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (17, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (49, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149]),
                (50, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
            ],
            Self::Mpg272urx => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 151, 152, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (17, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 151, 152, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (49, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 151, 152, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149]),
                (50, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 13, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 151, 152, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
            ],
            Self::Mpg321urxw => &[
                (0, &[50, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (17, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
                (49, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 99, 105, 119, 120, 122, 149]),
                (50, &[50, 83, 150, 65, 1, 9, 7, 27, 8, 30, 10, 77, 94, 95, 96, 106, 143, 148, 12, 15, 5, 13, 14, 16, 17, 18, 19, 40, 11, 121, 34, 37, 38, 36, 98, 110, 111, 115, 118, 123, 124, 125, 136, 137, 138, 139, 140, 141, 144, 25, 20, 24, 44, 45, 46, 47, 88, 39, 92, 93, 105, 119, 120, 122, 149]),
            ],
        }
    }

    pub fn reads(self, uart: Option<u8>) -> &'static [u16] {
        self.ranges().iter().rev().find(|(from, _)| uart.is_some_and(|u| u <= 99 && u >= *from))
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
                                let channels = if id == 40 { 3 } else { 1 };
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
        // MonitorControlLibrary BaseTypeV2.ConvertByteToModeValue, excluding its
        // default-to-User fallback and calibration modes absent from GetModeList.
        Some(MODES[match pair {
            [b'0', n @ b'0'..=b'5'] => usize::from(n-b'0')+1,
            [b'1', b'0'] => 1,
            [b'1', n @ b'1'..=b'6'] => usize::from(n-b'1')+7,
            [b'1', b':'] => 0,
            _ => return None,
        }])
    }

    pub fn snapshot(self, values: &[u8], status: &[u8]) -> Result<Snapshot, CodecError> {
        self.validate(values)?;
        check_status(status)?;
        let settings = self.table().ids.iter().zip(self.catalog()).map(|(&(id, channel), s)| {
            let value = match self.value(values, id) {
                Some(ShortValue::Number(n)) => Some(n),
                // Nuvoton.GetReturnValue: Color carries R, G and B in wire order.
                Some(ShortValue::Bytes(rgb)) if id == 40 => Some(i32::from(rgb[channel])),
                _ => None,
            };
            let n = value.unwrap_or(-1);
            SettingView { id: s.id, label: s.label, group: s.group, domain: if id == 11 { screen_size(self, uart(values)) } else { s.domain },
                risk: s.risk, notes: s.notes, value: n, ui_value: value.map_or(-1, |v| v + s.ui_offset), available: value.is_some(), writable: false }
        }).collect();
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

// ScreenSizeItemConverter.ScreenSizeItemList (0990, 0AD1, 04C3, 0B74, 0A28,
// 0A82) and ValueConvertToItem. List order differs from the wire codes.
// The static catalog includes options added in V21. Snapshots narrow that list.
fn screen_size(model: ShortModel, version: Option<u8>) -> Domain {
    use ShortModel::*;
    const WIDE: &[(i32, &str)] = &[(0,"Auto"), (1,"4:3"), (2,"16:9"), (3,"1:1"), (4,"21:9"), (7,"24.5\""), (8,"27\"")];
    const STANDARD: &[(i32, &str)] = &[(0,"Auto"), (1,"4:3"), (2,"16:9"), (3,"1:1"), (5,"16:10"), (7,"24.5\""), (8,"27\"")];
    const SUPER: &[(i32, &str)] = &[(0,"Auto"), (1,"4:3"), (2,"16:9"), (3,"1:1"), (6,"32:9"), (7,"24.5\""), (8,"27\"")];
    let options = match model {
        Mpg341cqpx => WIDE,
        Mpg491cqpx => SUPER,
        Mpg271qrx | Mpg272urx => &STANDARD[..6],
        Mpg321urx | Mpg321curx | Mpg322urx | Mpg321urxw => STANDARD,
    };
    let limited = matches!(model, Mpg271qrx | Mpg321urx | Mpg341cqpx) && version.is_some_and(|v| v < 21);
    Domain::Enum { options: if limited { &options[..5] } else { options } }
}

// GI 0.1.4.11 ProfileInfo and the setting constructors bind CommandType to fields.
// Share presentation metadata only. In particular, the long-command option lists
// and write evidence do not describe this protocol.
fn setting(model: ShortModel, id: u16, channel: usize) -> SettingInfo {
    let (key, label, group, ui_offset) = match id {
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
        _ => unreachable!("unmapped short command"),
    };
    let domain = match id {
        // PageFactory.GetModeTemplate, short path 3FA1 onwards. Professional
        // indices differ from MonitorMode. Only name the evidenced entries.
        1 => Domain::Enum { options: &[(0,"User"), (1,"FPS"), (2,"Racing"), (3,"RTS"), (4,"RPG")] },
        12 => Domain::Enum { options: &[(0,"User"), (1,"Reader"), (2,"Cinema"), (3,"Designer"), (4,"sRGB"), (5,"ECO")] },
        11 => screen_size(model, None),
        // ProfileInfo.BuildPIPSpecialCMD: 1 selects PIPSource, 2 selects PBPSource.
        34 => Domain::Enum { options: &[(0,"Off"), (1,"PIP"), (2,"PBP")] },
        // Standard GI profile flags (GamingSetting, PerfessionalSetting,
        // GlobalSetting and MSIOLEDCare); CMDExecutor.Run tests ECO against 1.
        5 | 7 | 8 | 10 | 13 | 14 | 39 | 83 | 92 | 93 | 94 | 99 | 118 | 122
        | 136 | 138 | 140 | 148 | 149 | 151 => Domain::Bool,
        // GetModeTemplate uses percentage units. The common PageCtrlViewModel
        // constructor supplies transparencyList, osdTimeOutList, ratioList,
        // startingInList, timeRequiredList and reducingLevelList.
        16 | 17 => Domain::Range { min: 0, max: 100 },
        24 => Domain::Range { min: 0, max: 5 },
        25 => Domain::Enum { options: &[(5,"5 s"), (10,"10 s"), (15,"15 s"), (20,"20 s"), (25,"25 s"), (30,"30 s")] },
        96 => Domain::Enum { options: &[(0,"x1.5"), (1,"x2"), (2,"x4")] },
        123 => Domain::Enum { options: &[(0,"50 s"), (1,"100 s")] },
        124 => Domain::Enum { options: &[(0,"120 s"), (1,"240 s")] },
        125 => Domain::Range { min: 0, max: 6 },
        _ => Domain::Numeric,
    };
    SettingInfo { id: key, label, group, risk: Risk::Blocked, domain,
        evidence: Evidence::UiDomain, ui_offset, notes: "Read-only GI short command" }
}

fn shared(key: &'static str) -> (&'static str, &'static str, &'static str, i32) {
    let (s, _) = crate::models::mpg322ur_x24::settings::find(key).expect("shared catalog key");
    (s.id, s.label, s.group, s.ui_offset)
}
