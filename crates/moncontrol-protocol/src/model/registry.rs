//! Stable IDs, display names and discovery candidates. The device-reported GI index
//! distinguishes models sharing the same USB identity.

use crate::short_models::ShortModel;
use serde::{Deserialize, Serialize};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelId {
    Mpg322urQdOledX24,
    Mpg271qrQdOledX50,
    Mpg341cqrQdOledX36,
    Mag271kpd7,
    Mag322urd16,
    MegX,
    Mpgoled322urdy24,
    Mag401qr20,
    #[serde(untagged)]
    Short(ShortModel),
}

/// A USB HID identity: vendor/product ID and hidapi's `interface_number` (0 also for a single-interface device).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsbId {
    pub vid: u16,
    pub pid: u16,
    pub interface: i32,
}

/// 1462:3FA4 HID interface 0: MPG 322UR QD-OLED X24 (device evidence), MPG 271QR QD-OLED X50 (owner report).
const USB_1462_3FA4: &[UsbId] = &[UsbId { vid: 0x1462, pid: 0x3FA4, interface: 0 }];

/// MSI's own USB IDs from GI 0.1.4.9's `MonitorHelper.supportDevList`, interface 0 per
/// `MonitorHelper.FindDevice` (`MI_00` or no `MI_`). GI's non-MSI IDs (`0416:5020`, `1038:1126`)
/// await an owner report: discovery counts candidates before reading the model index.
const MSI_GI_USB_IDS: &[UsbId] =
    &[UsbId { vid: 0x1462, pid: 0x3FA3, interface: 0 }, UsbId { vid: 0x1462, pid: 0x3FA4, interface: 0 }];

#[derive(Debug)]
pub struct ModelInfo {
    pub id: ModelId,
    /// Stable persistence / CLI key.
    pub key: &'static str,
    /// Full marketing name.
    pub name: &'static str,
    /// UI title: series, model, suffix ("MPG 322UR X24"). Without the brand and the panel type (OLED);
    /// a "QD" that tells two models apart stays.
    pub short_name: &'static str,
    /// `MonitorFactory.ModelType` in Gaming Intelligence exports (`ModelIndex`).
    pub gi_model_index: i64,
    /// USB candidates only; the reported `gi_model_index` decides.
    pub usb_ids: &'static [UsbId],
    /// The manual OLED maintenance (Panel Protect) command is known for this model.
    pub panel_protect: bool,
    /// Writes are evidenced for this model. A model without it is read-only: every planner
    /// refuses with [`crate::Refusal::ReadOnlyModel`] and no profile is captured from it.
    pub writable: bool,
}

impl ModelInfo {
    pub fn matches_usb(&self, vid: u16, pid: u16, interface: i32) -> bool {
        self.usb_ids.contains(&UsbId { vid, pid, interface })
    }
}

const fn short(model: ShortModel, gi_model_index: i64, name: &'static str, short_name: &'static str) -> ModelInfo {
    ModelInfo {
        id: ModelId::Short(model),
        key: model.key(),
        name,
        short_name,
        gi_model_index,
        usb_ids: MSI_GI_USB_IDS,
        panel_protect: false,
        writable: false,
    }
}

#[rustfmt::skip] // a table laid out by hand
pub static MODELS: &[ModelInfo] = &[
    ModelInfo {
        id: ModelId::Mpg322urQdOledX24,
        key: "mpg322ur_qd_oled_x24",
        name: "MSI MPG 322UR QD-OLED X24",
        short_name: "MPG 322UR X24",
        gi_model_index: 142,
        usb_ids: USB_1462_3FA4,
        panel_protect: true,
        writable: true,
    },
    // Read-only until an owner provides an OSD read-back and a verified write (#66). Same USB
    // identity as the MPG 322UR QD-OLED X24 (owner report, storkme/msi-mpg-271qr-control); the device-reported
    // model index tells them apart.
    ModelInfo {
        id: ModelId::Mpg271qrQdOledX50,
        key: "mpg271qr_qd_oled_x50",
        name: "MSI MPG 271QR QD-OLED X50",
        short_name: "MPG 271QR X50",
        gi_model_index: 135,
        usb_ids: USB_1462_3FA4,
        panel_protect: false,
        writable: false,
    },
    // No owner-reported USB ID yet (#67). Only consider MSI's two GI IDs on interface 0
    // and require model index 137. No writes without device evidence.
    ModelInfo {
        id: ModelId::Mpg341cqrQdOledX36,
        key: "mpg341cqr_qd_oled_x36",
        name: "MSI MPG 341CQR QD-OLED X36",
        short_name: "MPG 341CQR X36",
        gi_model_index: 137,
        usb_ids: MSI_GI_USB_IDS,
        panel_protect: false,
        writable: false,
    },
    // No owner-reported USB ID yet (#68). Require index 144 on one of MSI's two GI IDs.
    ModelInfo {
        id: ModelId::Mag271kpd7,
        key: "mag271kpd7",
        name: "MSI MAG271KPD7",
        short_name: "MAG 271KPD7",
        gi_model_index: 144,
        usb_ids: MSI_GI_USB_IDS,
        panel_protect: false,
        writable: false,
    },
    // No owner-reported USB ID yet (#70). Require index 147 on one of MSI's two GI IDs.
    ModelInfo {
        id: ModelId::Mag322urd16,
        key: "mag322urd16",
        name: "MSI MAG322URD16",
        short_name: "MAG 322URD16",
        gi_model_index: 147,
        usb_ids: MSI_GI_USB_IDS,
        panel_protect: false,
        writable: false,
    },
    // No owner-reported USB ID yet (#69). Require index 145 on one of MSI's two GI IDs.
    ModelInfo {
        id: ModelId::MegX,
        key: "meg_x",
        name: "MSI MEG X",
        short_name: "MEG X",
        gi_model_index: 145,
        usb_ids: MSI_GI_USB_IDS,
        panel_protect: false,
        writable: false,
    },
    // No owner-reported USB ID yet (#71). Require index 149 on one of MSI's two GI IDs.
    ModelInfo {
        id: ModelId::Mpgoled322urdy24,
        key: "mpgoled322urdy24",
        name: "MSI MPGOLED322URDY24",
        short_name: "MPG 322URD Y24",
        gi_model_index: 149,
        usb_ids: MSI_GI_USB_IDS,
        panel_protect: false,
        writable: false,
    },
    // No owner-reported USB ID yet (#107). Require index 153 on one of MSI's two GI IDs.
    ModelInfo {
        id: ModelId::Mag401qr20,
        key: "mag401qr20",
        name: "MSI MAG401QR20",
        short_name: "MAG 401QR20",
        gi_model_index: 153,
        usb_ids: MSI_GI_USB_IDS,
        panel_protect: false,
        writable: false,
    },
    short(ShortModel::Mpg27c, 0, "MSI MPG27C", "MPG 27C"),
    short(ShortModel::Mpg27cq, 1, "MSI MPG27CQ", "MPG 27CQ"),
    short(ShortModel::Mag241c, 2, "MSI MAG241C", "MAG 241C"),
    short(ShortModel::Mag271c, 3, "MSI MAG271C", "MAG 271C"),
    short(ShortModel::Mag241cr, 4, "MSI MAG241CR", "MAG 241CR"),
    short(ShortModel::Mag271cr, 5, "MSI MAG271CR", "MAG 271CR"),
    short(ShortModel::Mag271cqr, 6, "MSI MAG271CQR", "MAG 271CQR"),
    short(ShortModel::Mpg27cq2, 9, "MSI MPG27CQ2", "MPG 27CQ2"),
    short(ShortModel::Mag321cqr, 10, "MSI MAG321CQR", "MAG 321CQR"),
    short(ShortModel::Mag321curv, 11, "MSI MAG321CURV", "MAG 321CURV"),
    short(ShortModel::Mag271r, 12, "MSI MAG271R", "MAG 271R"),
    short(ShortModel::Mag322cqrv, 13, "MSI MAG322CQRV", "MAG 322CQRV"),
    short(ShortModel::Mpg341cqr, 14, "MSI MPG341CQR", "MPG 341CQR"),
    short(ShortModel::Mag271v, 16, "MSI MAG271V", "MAG 271V"),
    short(ShortModel::Mpg341cqrv, 17, "MSI MPG341CQRV", "MPG 341CQRV"),
    short(ShortModel::Mag251rx, 18, "MSI MAG251RX", "MAG 251RX"),
    short(ShortModel::Mag271qr, 19, "MSI MAG271QR", "MAG 271QR"),
    short(ShortModel::Mag272crx, 20, "MSI MAG272CRX", "MAG 272CRX"),
    short(ShortModel::Mag272cqr, 21, "MSI MAG272CQR", "MAG 272CQR"),
    short(ShortModel::Mag272r, 22, "MSI MAG272R", "MAG 272R"),
    short(ShortModel::Mag272qr, 23, "MSI MAG272QR", "MAG 272QR"),
    short(ShortModel::Mag322cqr, 24, "MSI MAG322CQR", "MAG 322CQR"),
    short(ShortModel::Mag322cr, 26, "MSI MAG322CR", "MAG 322CR"),
    short(ShortModel::Mag272c, 27, "MSI MAG272C", "MAG 272C"),
    short(ShortModel::Mag272, 28, "MSI MAG272", "MAG 272"),
    short(ShortModel::Mag270cr, 29, "MSI MAG270CR", "MAG 270CR"),
    short(ShortModel::Mag271cqp, 30, "MSI MAG271CQP", "MAG 271CQP"),
    short(ShortModel::Mag272qp, 31, "MSI MAG272QP", "MAG 272QP"),
    short(ShortModel::Mag272cr, 32, "MSI MAG272CR", "MAG 272CR"),
    short(ShortModel::Mag322c, 33, "MSI MAG322C", "MAG 322C"),
    short(ShortModel::Mag301cr, 34, "MSI MAG301CR", "MAG 301CR"),
    short(ShortModel::Mag273, 36, "MSI MAG273", "MAG 273"),
    short(ShortModel::Mag273r, 37, "MSI MAG273R", "MAG 273R"),
    short(ShortModel::Mag240cr, 38, "MSI MAG240CR", "MAG 240CR"),
    short(ShortModel::Mag274, 41, "MSI MAG274", "MAG 274"),
    short(ShortModel::Mag274r, 42, "MSI MAG274R", "MAG 274R"),
    short(ShortModel::Mag271vcr, 48, "MSI MAG271VCR", "MAG 271VCR"),
    short(ShortModel::Mpg343cqr, 50, "MSI MPG343CQR", "MPG 343CQR"),
    short(ShortModel::Mag274qrf, 52, "MSI MAG274QRF", "MAG 274QRF"),
    short(ShortModel::Mag274qrfQd, 53, "MSI MAG274QRF QD", "MAG 274QRF QD"),
    short(ShortModel::Ag321cr, 54, "MSI AG321CR", "AG 321CR"),
    short(ShortModel::Ag321cqr, 55, "MSI AG321CQR", "AG 321CQR"),
    short(ShortModel::Mag324cp, 56, "MSI MAG324CP", "MAG 324CP"),
    short(ShortModel::Pag304cr2, 58, "MSI PAG304CR2", "PAG 304CR2"),
    short(ShortModel::Mag272cqp, 60, "MSI MAG272CQP", "MAG 272CQP"),
    short(ShortModel::Mag322cqp, 61, "MSI MAG322CQP", "MAG 322CQP"),
    short(ShortModel::Mag301rf, 62, "MSI MAG301RF", "MAG 301RF"),
    short(ShortModel::Mag245r, 63, "MSI MAG245R", "MAG 245R"),
    short(ShortModel::Mag275r, 64, "MSI MAG275R", "MAG 275R"),
    short(ShortModel::Mag273r2, 66, "MSI MAG273R2", "MAG 273R2"),
    short(ShortModel::Mag301cr3, 67, "MSI MAG301CR3", "MAG 301CR3"),
    short(ShortModel::Mag274r2, 68, "MSI MAG274R2", "MAG 274R2"),
    short(ShortModel::Mag2742, 69, "MSI MAG2742", "MAG 2742"),
    short(ShortModel::Mag2732, 72, "MSI MAG2732", "MAG 2732"),
    short(ShortModel::Mag321qr, 75, "MSI MAG321QR", "MAG 321QR"),
    short(ShortModel::Mag274qrx, 76, "MSI MAG274QRX", "MAG 274QRX"),
    short(ShortModel::Mag245r2, 77, "MSI MAG245R2", "MAG 245R2"),
    short(ShortModel::Mag275r2, 78, "MSI MAG275R2", "MAG 275R2"),
    short(ShortModel::Mag274cp, 79, "MSI MAG274CP", "MAG 274CP"),
    short(ShortModel::Mag281urf, 80, "MSI MAG281URF", "MAG 281URF"),
    short(ShortModel::Mag281urv, 81, "MSI MAG281URV", "MAG 281URV"),
    short(ShortModel::Mpg273cqr, 43, "MSI MPG273CQR", "MPG 273CQR"),
    short(ShortModel::Mpg273cqrxQd, 44, "MSI MPG273CQRX QD", "MPG 273CQRX QD"),
    short(ShortModel::Mpg323cqr, 45, "MSI MPG323CQR", "MPG 323CQR"),
    short(ShortModel::Mag273cqr, 49, "MSI MAG273CQR", "MAG 273CQR"),
    short(ShortModel::Mpg341qr, 65, "MSI MPG341QR", "MPG 341QR"),
    short(ShortModel::Mpg321qrfQd, 70, "MSI MPG321QRF QD", "MPG 321QRF QD"),
    short(ShortModel::Mpg321urQd, 71, "MSI MPG321UR QD", "MPG 321UR QD"),
    short(ShortModel::Mpg273cqrQd, 82, "MSI MPG273CQR QD", "MPG 273CQR QD"),
    short(ShortModel::Mpg321urQdXboxEdition, 83, "MSI MPG321UR QD Xbox Edition", "MPG 321UR QD Xbox Edition"),
    short(ShortModel::Mag401qr, 91, "MSI MAG401QR", "MAG 401QR"),
    short(ShortModel::Mag321qrQd, 94, "MSI MAG321QR QD", "MAG 321QR QD"),
    short(ShortModel::Mag275cqrxf, 95, "MSI MAG275CQRXF", "MAG 275CQRXF"),
    short(ShortModel::Meg342cQdOled, 96, "MSI MEG342C QD OLED", "MEG 342C"),
    short(ShortModel::Mag325cqrxf, 97, "MSI MAG325CQRXF", "MAG 325CQRXF"),
    short(ShortModel::Mag325cqrfQd, 98, "MSI MAG325CQRF QD", "MAG 325CQRF QD"),
    short(ShortModel::Mag275cqrfQd, 99, "MSI MAG275CQRF QD", "MAG 275CQRF QD"),
    short(ShortModel::Mag323upf, 100, "MSI MAG323UPF", "MAG 323UPF"),
    short(ShortModel::Mag274upf, 101, "MSI MAG274UPF", "MAG 274UPF"),
    short(ShortModel::Mag322upf, 104, "MSI MAG322UPF", "MAG 322UPF"),
    short(ShortModel::Mag341cqpQdOled, 105, "MSI MAG341CQP QD OLED", "MAG 341CQP"),
    short(ShortModel::Mag274qrfQdE2, 106, "MSI MAG274QRF QD E2", "MAG 274QRF QD E2"),
    short(ShortModel::Mpg491cqpQdOled, 107, "MSI MPG491CQP QD OLED", "MPG 491CQP"),
    short(ShortModel::Mpg274urfQd, 109, "MSI MPG274URF QD", "MPG 274URF QD"),
    short(ShortModel::Mpg275cqrxf, 114, "MSI MPG275CQRXF", "MPG 275CQRXF"),
    short(ShortModel::Mpg325cqrxf, 115, "MSI MPG325CQRXF", "MPG 325CQRXF"),
    short(ShortModel::Mag274qrfQdE2Mh, 118, "MSI MAG274QRF QD E2 MH", "MAG 274QRF QD E2 MH"),
    short(ShortModel::Mag275cqrfQdE2, 119, "MSI MAG275CQRF QD E2", "MAG 275CQRF QD E2"),
    short(ShortModel::Mpg345cqrQd, 120, "MSI MPG345CQR QD", "MPG 345CQR QD"),
    short(ShortModel::Mag325cqrfQdE2, 123, "MSI MAG325CQRF QD E2", "MAG 325CQRF QD E2"),
    short(ShortModel::Mag322urdfe16, 129, "MSI MAG322URDFE16", "MAG 322URDF E16"),
    short(ShortModel::Mag272urdfe16, 130, "MSI MAG272URDFE16", "MAG 272URDF E16"),
    short(ShortModel::Mpg346cqrfx24, 131, "MSI MPG346CQRFX24", "MPG 346CQRF X24"),
    short(ShortModel::Mpg274urdfwe16m, 132, "MSI MPG274URDFWE16M", "MPG 274URDFW E16M"),
    short(ShortModel::Mpg242rx60n, 134, "MSI MPG242RX60N", "MPG 242R X60N"),
    short(ShortModel::Mpg271qrx, 110, "MSI MPG271QRX QD OLED", "MPG 271QRX"),
    short(ShortModel::Mpg321urx, 111, "MSI MPG321URX QD OLED", "MPG 321URX"),
    short(ShortModel::Mpg341cqpx, 117, "MSI MPG341CQPX QD OLED", "MPG 341CQPX"),
    short(ShortModel::Mpg491cqpx, 124, "MSI MPG491CQPX QD OLED", "MPG 491CQPX"),
    short(ShortModel::Mpg321curx, 125, "MSI MPG321CURX QD OLED", "MPG 321CURX"),
    short(ShortModel::Mpg322urx, 126, "MSI MPG322URX QD OLED", "MPG 322URX"),
    short(ShortModel::Mpg272urx, 127, "MSI MPG272URX QD OLED", "MPG 272URX"),
    short(ShortModel::Mpg321urxw, 128, "MSI MPG321URXW QD OLED", "MPG 321URXW"),
];

/// The first registered model listing this USB ID. Several models can share one, so this is
/// only a candidate; `moncontrol-hid` checks the reported model index when it opens the device.
pub fn by_usb(vid: u16, pid: u16, interface: i32) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.matches_usb(vid, pid, interface))
}

pub fn by_gi_index(index: i64) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.gi_model_index == index)
}

pub fn by_key(key: &str) -> Option<&'static ModelInfo> {
    MODELS.iter().find(|m| m.key == key)
}

impl ModelId {
    pub fn info(self) -> &'static ModelInfo {
        MODELS.iter().find(|m| m.id == self).expect("every ModelId is registered")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::Risk;
    use std::collections::HashSet;

    #[test]
    fn registry_and_serialized_keys_are_one_to_one() {
        for model in ShortModel::ALL {
            assert_eq!(by_key(model.key()).unwrap().id, ModelId::Short(*model));
        }
        for info in MODELS {
            let id = info.id;
            assert_eq!(id.info().key, info.key);
            assert_eq!(by_key(info.key).unwrap().id, id);
            assert_eq!(by_gi_index(info.gi_model_index).unwrap().id, id);
            assert_eq!(serde_json::to_value(id).unwrap(), info.key);
            assert_eq!(serde_json::from_value::<ModelId>(serde_json::json!(info.key)).unwrap(), id);
        }
        assert_eq!(MODELS.iter().map(|m| m.id).collect::<HashSet<_>>().len(), MODELS.len());
    }

    #[test]
    fn each_catalog_and_mode_list_belongs_to_its_reader() {
        for info in MODELS {
            let id = info.id;
            let mut ids = HashSet::new();
            assert!(!id.catalog().is_empty(), "{id:?}");
            for setting in id.catalog() {
                assert!(ids.insert(setting.id), "{id:?} repeats {}", setting.id);
                if !info.writable {
                    assert_eq!(setting.risk, Risk::Blocked, "{id:?} {}", setting.id);
                }
            }
            for &key in id.picture_modes() {
                assert_eq!(id.resolve_mode_key(&key.to_ascii_uppercase()), Some(key), "{id:?}");
            }
            assert_eq!(info.writable, matches!(id.protocol(), crate::model::Protocol::Mpg322urQdOledX24));
            assert_eq!(info.panel_protect, id.reminder_poll_command().is_some());
        }
    }
}
