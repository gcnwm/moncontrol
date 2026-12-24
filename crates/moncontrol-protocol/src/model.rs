//! Model registry and model-independent entry points.
//!
//! Adding a model: implement `models::<name>`, add a [`ModelId`] variant, register a
//! [`ModelInfo`] row in [`MODELS`] and add one match arm per [`ModelId`] method. Callers
//! (CLI, app) only use this module and never need to change.

use crate::catalog::{SettingInfo, SettingView};
use crate::short_models::{self, ShortModel};
use crate::error::CodecError;
use crate::models::{
    mag271kpd7, mag322urd16, meg_x, mpg271qr_qd_oled_x50, mpg322ur_x24, mpg341cqr_qd_oled_x36,
    mag401qr20, mpgoled322urdy24,
};
use crate::plan::{Change, Confirmation, Context, Plan, PlanFingerprint, Refusal};
use crate::profiles::{ImportError, ModeProfile};
use crate::reminder::{ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError};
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
const USB_1462_3FA4: &[UsbId] = &[UsbId {
    vid: 0x1462,
    pid: 0x3FA4,
    interface: 0,
}];

/// MSI's own USB IDs from GI 0.1.4.9's `MonitorHelper.supportDevList`, interface 0 per
/// `MonitorHelper.FindDevice` (`MI_00` or no `MI_`). GI's non-MSI IDs (`0416:5020`, `1038:1126`)
/// await an owner report: discovery counts candidates before reading the model index.
const MSI_GI_USB_IDS: &[UsbId] = &[
    UsbId {
        vid: 0x1462,
        pid: 0x3FA3,
        interface: 0,
    },
    UsbId {
        vid: 0x1462,
        pid: 0x3FA4,
        interface: 0,
    },
];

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
    /// refuses with [`Refusal::ReadOnlyModel`] and no profile is captured from it.
    pub writable: bool,
}

impl ModelInfo {
    pub fn matches_usb(&self, vid: u16, pid: u16, interface: i32) -> bool {
        self.usb_ids.contains(&UsbId {
            vid,
            pid,
            interface,
        })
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
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg27c),
        key: "mpg27c", name: "MSI MPG27C", short_name: "MPG 27C",
        gi_model_index: 0, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg27cq),
        key: "mpg27cq", name: "MSI MPG27CQ", short_name: "MPG 27CQ",
        gi_model_index: 1, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag241c),
        key: "mag241c", name: "MSI MAG241C", short_name: "MAG 241C",
        gi_model_index: 2, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271c),
        key: "mag271c", name: "MSI MAG271C", short_name: "MAG 271C",
        gi_model_index: 3, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag241cr),
        key: "mag241cr", name: "MSI MAG241CR", short_name: "MAG 241CR",
        gi_model_index: 4, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271cr),
        key: "mag271cr", name: "MSI MAG271CR", short_name: "MAG 271CR",
        gi_model_index: 5, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271cqr),
        key: "mag271cqr", name: "MSI MAG271CQR", short_name: "MAG 271CQR",
        gi_model_index: 6, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg27cq2),
        key: "mpg27cq2", name: "MSI MPG27CQ2", short_name: "MPG 27CQ2",
        gi_model_index: 9, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag321cqr),
        key: "mag321cqr", name: "MSI MAG321CQR", short_name: "MAG 321CQR",
        gi_model_index: 10, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag321curv),
        key: "mag321curv", name: "MSI MAG321CURV", short_name: "MAG 321CURV",
        gi_model_index: 11, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271r),
        key: "mag271r", name: "MSI MAG271R", short_name: "MAG 271R",
        gi_model_index: 12, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag322cqrv),
        key: "mag322cqrv", name: "MSI MAG322CQRV", short_name: "MAG 322CQRV",
        gi_model_index: 13, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg341cqr),
        key: "mpg341cqr", name: "MSI MPG341CQR", short_name: "MPG 341CQR",
        gi_model_index: 14, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271v),
        key: "mag271v", name: "MSI MAG271V", short_name: "MAG 271V",
        gi_model_index: 16, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg341cqrv),
        key: "mpg341cqrv", name: "MSI MPG341CQRV", short_name: "MPG 341CQRV",
        gi_model_index: 17, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag251rx),
        key: "mag251rx", name: "MSI MAG251RX", short_name: "MAG 251RX",
        gi_model_index: 18, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271qr),
        key: "mag271qr", name: "MSI MAG271QR", short_name: "MAG 271QR",
        gi_model_index: 19, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272crx),
        key: "mag272crx", name: "MSI MAG272CRX", short_name: "MAG 272CRX",
        gi_model_index: 20, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272cqr),
        key: "mag272cqr", name: "MSI MAG272CQR", short_name: "MAG 272CQR",
        gi_model_index: 21, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272r),
        key: "mag272r", name: "MSI MAG272R", short_name: "MAG 272R",
        gi_model_index: 22, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272qr),
        key: "mag272qr", name: "MSI MAG272QR", short_name: "MAG 272QR",
        gi_model_index: 23, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag322cqr),
        key: "mag322cqr", name: "MSI MAG322CQR", short_name: "MAG 322CQR",
        gi_model_index: 24, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag322cr),
        key: "mag322cr", name: "MSI MAG322CR", short_name: "MAG 322CR",
        gi_model_index: 26, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272c),
        key: "mag272c", name: "MSI MAG272C", short_name: "MAG 272C",
        gi_model_index: 27, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272),
        key: "mag272", name: "MSI MAG272", short_name: "MAG 272",
        gi_model_index: 28, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag270cr),
        key: "mag270cr", name: "MSI MAG270CR", short_name: "MAG 270CR",
        gi_model_index: 29, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271cqp),
        key: "mag271cqp", name: "MSI MAG271CQP", short_name: "MAG 271CQP",
        gi_model_index: 30, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272qp),
        key: "mag272qp", name: "MSI MAG272QP", short_name: "MAG 272QP",
        gi_model_index: 31, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272cr),
        key: "mag272cr", name: "MSI MAG272CR", short_name: "MAG 272CR",
        gi_model_index: 32, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag322c),
        key: "mag322c", name: "MSI MAG322C", short_name: "MAG 322C",
        gi_model_index: 33, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag301cr),
        key: "mag301cr", name: "MSI MAG301CR", short_name: "MAG 301CR",
        gi_model_index: 34, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag273),
        key: "mag273", name: "MSI MAG273", short_name: "MAG 273",
        gi_model_index: 36, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag273r),
        key: "mag273r", name: "MSI MAG273R", short_name: "MAG 273R",
        gi_model_index: 37, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag240cr),
        key: "mag240cr", name: "MSI MAG240CR", short_name: "MAG 240CR",
        gi_model_index: 38, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274),
        key: "mag274", name: "MSI MAG274", short_name: "MAG 274",
        gi_model_index: 41, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274r),
        key: "mag274r", name: "MSI MAG274R", short_name: "MAG 274R",
        gi_model_index: 42, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag271vcr),
        key: "mag271vcr", name: "MSI MAG271VCR", short_name: "MAG 271VCR",
        gi_model_index: 48, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg343cqr),
        key: "mpg343cqr", name: "MSI MPG343CQR", short_name: "MPG 343CQR",
        gi_model_index: 50, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274qrf),
        key: "mag274qrf", name: "MSI MAG274QRF", short_name: "MAG 274QRF",
        gi_model_index: 52, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274qrfQd),
        key: "mag274qrf_qd", name: "MSI MAG274QRF QD", short_name: "MAG 274QRF QD",
        gi_model_index: 53, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Ag321cr),
        key: "ag321cr", name: "MSI AG321CR", short_name: "AG 321CR",
        gi_model_index: 54, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Ag321cqr),
        key: "ag321cqr", name: "MSI AG321CQR", short_name: "AG 321CQR",
        gi_model_index: 55, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag324cp),
        key: "mag324cp", name: "MSI MAG324CP", short_name: "MAG 324CP",
        gi_model_index: 56, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Pag304cr2),
        key: "pag304cr2", name: "MSI PAG304CR2", short_name: "PAG 304CR2",
        gi_model_index: 58, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272cqp),
        key: "mag272cqp", name: "MSI MAG272CQP", short_name: "MAG 272CQP",
        gi_model_index: 60, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag322cqp),
        key: "mag322cqp", name: "MSI MAG322CQP", short_name: "MAG 322CQP",
        gi_model_index: 61, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag301rf),
        key: "mag301rf", name: "MSI MAG301RF", short_name: "MAG 301RF",
        gi_model_index: 62, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag245r),
        key: "mag245r", name: "MSI MAG245R", short_name: "MAG 245R",
        gi_model_index: 63, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag275r),
        key: "mag275r", name: "MSI MAG275R", short_name: "MAG 275R",
        gi_model_index: 64, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag273r2),
        key: "mag273r2", name: "MSI MAG273R2", short_name: "MAG 273R2",
        gi_model_index: 66, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag301cr3),
        key: "mag301cr3", name: "MSI MAG301CR3", short_name: "MAG 301CR3",
        gi_model_index: 67, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274r2),
        key: "mag274r2", name: "MSI MAG274R2", short_name: "MAG 274R2",
        gi_model_index: 68, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag2742),
        key: "mag2742", name: "MSI MAG2742", short_name: "MAG 2742",
        gi_model_index: 69, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag2732),
        key: "mag2732", name: "MSI MAG2732", short_name: "MAG 2732",
        gi_model_index: 72, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag321qr),
        key: "mag321qr", name: "MSI MAG321QR", short_name: "MAG 321QR",
        gi_model_index: 75, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274qrx),
        key: "mag274qrx", name: "MSI MAG274QRX", short_name: "MAG 274QRX",
        gi_model_index: 76, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag245r2),
        key: "mag245r2", name: "MSI MAG245R2", short_name: "MAG 245R2",
        gi_model_index: 77, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag275r2),
        key: "mag275r2", name: "MSI MAG275R2", short_name: "MAG 275R2",
        gi_model_index: 78, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274cp),
        key: "mag274cp", name: "MSI MAG274CP", short_name: "MAG 274CP",
        gi_model_index: 79, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag281urf),
        key: "mag281urf", name: "MSI MAG281URF", short_name: "MAG 281URF",
        gi_model_index: 80, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag281urv),
        key: "mag281urv", name: "MSI MAG281URV", short_name: "MAG 281URV",
        gi_model_index: 81, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg273cqr),
        key: "mpg273cqr", name: "MSI MPG273CQR", short_name: "MPG 273CQR",
        gi_model_index: 43, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg273cqrxQd),
        key: "mpg273cqrx_qd", name: "MSI MPG273CQRX QD", short_name: "MPG 273CQRX QD",
        gi_model_index: 44, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg323cqr),
        key: "mpg323cqr", name: "MSI MPG323CQR", short_name: "MPG 323CQR",
        gi_model_index: 45, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag273cqr),
        key: "mag273cqr", name: "MSI MAG273CQR", short_name: "MAG 273CQR",
        gi_model_index: 49, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg341qr),
        key: "mpg341qr", name: "MSI MPG341QR", short_name: "MPG 341QR",
        gi_model_index: 65, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg321qrfQd),
        key: "mpg321qrf_qd", name: "MSI MPG321QRF QD", short_name: "MPG 321QRF QD",
        gi_model_index: 70, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg321urQd),
        key: "mpg321ur_qd", name: "MSI MPG321UR QD", short_name: "MPG 321UR QD",
        gi_model_index: 71, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg273cqrQd),
        key: "mpg273cqr_qd", name: "MSI MPG273CQR QD", short_name: "MPG 273CQR QD",
        gi_model_index: 82, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg321urQdXboxEdition),
        key: "mpg321ur_qd_xbox_edition", name: "MSI MPG321UR QD Xbox Edition", short_name: "MPG 321UR QD Xbox Edition",
        gi_model_index: 83, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag401qr),
        key: "mag401qr", name: "MSI MAG401QR", short_name: "MAG 401QR",
        gi_model_index: 91, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag321qrQd),
        key: "mag321qr_qd", name: "MSI MAG321QR QD", short_name: "MAG 321QR QD",
        gi_model_index: 94, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag275cqrxf),
        key: "mag275cqrxf", name: "MSI MAG275CQRXF", short_name: "MAG 275CQRXF",
        gi_model_index: 95, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Meg342cQdOled),
        key: "meg342c_qd_oled", name: "MSI MEG342C QD OLED", short_name: "MEG 342C",
        gi_model_index: 96, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag325cqrxf),
        key: "mag325cqrxf", name: "MSI MAG325CQRXF", short_name: "MAG 325CQRXF",
        gi_model_index: 97, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag325cqrfQd),
        key: "mag325cqrf_qd", name: "MSI MAG325CQRF QD", short_name: "MAG 325CQRF QD",
        gi_model_index: 98, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag275cqrfQd),
        key: "mag275cqrf_qd", name: "MSI MAG275CQRF QD", short_name: "MAG 275CQRF QD",
        gi_model_index: 99, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag323upf),
        key: "mag323upf", name: "MSI MAG323UPF", short_name: "MAG 323UPF",
        gi_model_index: 100, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274upf),
        key: "mag274upf", name: "MSI MAG274UPF", short_name: "MAG 274UPF",
        gi_model_index: 101, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag322upf),
        key: "mag322upf", name: "MSI MAG322UPF", short_name: "MAG 322UPF",
        gi_model_index: 104, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag341cqpQdOled),
        key: "mag341cqp_qd_oled", name: "MSI MAG341CQP QD OLED", short_name: "MAG 341CQP",
        gi_model_index: 105, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274qrfQdE2),
        key: "mag274qrf_qd_e2", name: "MSI MAG274QRF QD E2", short_name: "MAG 274QRF QD E2",
        gi_model_index: 106, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg491cqpQdOled),
        key: "mpg491cqp_qd_oled", name: "MSI MPG491CQP QD OLED", short_name: "MPG 491CQP",
        gi_model_index: 107, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg274urfQd),
        key: "mpg274urf_qd", name: "MSI MPG274URF QD", short_name: "MPG 274URF QD",
        gi_model_index: 109, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg275cqrxf),
        key: "mpg275cqrxf", name: "MSI MPG275CQRXF", short_name: "MPG 275CQRXF",
        gi_model_index: 114, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg325cqrxf),
        key: "mpg325cqrxf", name: "MSI MPG325CQRXF", short_name: "MPG 325CQRXF",
        gi_model_index: 115, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag274qrfQdE2Mh),
        key: "mag274qrf_qd_e2_mh", name: "MSI MAG274QRF QD E2 MH", short_name: "MAG 274QRF QD E2 MH",
        gi_model_index: 118, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag275cqrfQdE2),
        key: "mag275cqrf_qd_e2", name: "MSI MAG275CQRF QD E2", short_name: "MAG 275CQRF QD E2",
        gi_model_index: 119, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg345cqrQd),
        key: "mpg345cqr_qd", name: "MSI MPG345CQR QD", short_name: "MPG 345CQR QD",
        gi_model_index: 120, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag325cqrfQdE2),
        key: "mag325cqrf_qd_e2", name: "MSI MAG325CQRF QD E2", short_name: "MAG 325CQRF QD E2",
        gi_model_index: 123, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag322urdfe16),
        key: "mag322urdfe16", name: "MSI MAG322URDFE16", short_name: "MAG 322URDF E16",
        gi_model_index: 129, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mag272urdfe16),
        key: "mag272urdfe16", name: "MSI MAG272URDFE16", short_name: "MAG 272URDF E16",
        gi_model_index: 130, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg346cqrfx24),
        key: "mpg346cqrfx24", name: "MSI MPG346CQRFX24", short_name: "MPG 346CQRF X24",
        gi_model_index: 131, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg274urdfwe16m),
        key: "mpg274urdfwe16m", name: "MSI MPG274URDFWE16M", short_name: "MPG 274URDFW E16M",
        gi_model_index: 132, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg242rx60n),
        key: "mpg242rx60n", name: "MSI MPG242RX60N", short_name: "MPG 242R X60N",
        gi_model_index: 134, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg271qrx),
        key: "mpg271qrx_qd_oled", name: "MSI MPG271QRX QD OLED", short_name: "MPG 271QRX",
        gi_model_index: 110, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg321urx),
        key: "mpg321urx_qd_oled", name: "MSI MPG321URX QD OLED", short_name: "MPG 321URX",
        gi_model_index: 111, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg341cqpx),
        key: "mpg341cqpx_qd_oled", name: "MSI MPG341CQPX QD OLED", short_name: "MPG 341CQPX",
        gi_model_index: 117, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg491cqpx),
        key: "mpg491cqpx_qd_oled", name: "MSI MPG491CQPX QD OLED", short_name: "MPG 491CQPX",
        gi_model_index: 124, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg321curx),
        key: "mpg321curx_qd_oled", name: "MSI MPG321CURX QD OLED", short_name: "MPG 321CURX",
        gi_model_index: 125, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg322urx),
        key: "mpg322urx_qd_oled", name: "MSI MPG322URX QD OLED", short_name: "MPG 322URX",
        gi_model_index: 126, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg272urx),
        key: "mpg272urx_qd_oled", name: "MSI MPG272URX QD OLED", short_name: "MPG 272URX",
        gi_model_index: 127, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
    ModelInfo {
        id: ModelId::Short(ShortModel::Mpg321urxw),
        key: "mpg321urxw_qd_oled", name: "MSI MPG321URXW QD OLED", short_name: "MPG 321URXW",
        gi_model_index: 128, usb_ids: MSI_GI_USB_IDS, panel_protect: false, writable: false,
    },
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

/// Model-independent picture of a device state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    /// Current picture-mode key.
    pub mode: &'static str,
    /// Picture modes the status report currently enables.
    pub available_modes: Vec<&'static str>,
    pub settings: Vec<SettingView>,
}

/// The models share the MPG 322UR QD-OLED X24's 256-byte report type.
fn mpg322ur_x24_report(b: &[u8]) -> Result<&mpg322ur_x24::Payload, CodecError> {
    <&mpg322ur_x24::Payload>::try_from(b).map_err(|_| CodecError::BadLength {
        expected: mpg322ur_x24::PAYLOAD_LEN,
        got: b.len(),
    })
}

impl ModelId {
    pub fn info(self) -> &'static ModelInfo {
        MODELS
            .iter()
            .find(|m| m.id == self)
            .expect("every ModelId is registered")
    }

    pub fn catalog(self) -> &'static [SettingInfo] {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::settings::SETTINGS,
            ModelId::Mpg271qrQdOledX50 => mpg271qr_qd_oled_x50::settings(),
            ModelId::Mpg341cqrQdOledX36 => mpg341cqr_qd_oled_x36::settings(),
            ModelId::Mag271kpd7 => mag271kpd7::settings(),
            ModelId::Short(m) => m.catalog(),
            ModelId::Mag401qr20 => mag401qr20::settings(),
            ModelId::Mag322urd16 => mag322urd16::settings(),
            ModelId::MegX => meg_x::settings(),
            ModelId::Mpgoled322urdy24 => mpgoled322urdy24::settings(),
        }
    }

    /// Picture-mode keys in protocol index order.
    pub fn picture_modes(self) -> &'static [&'static str] {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mpgoled322urdy24 => &mpg322ur_x24::Mode::KEYS,
            ModelId::Mag271kpd7 => &mag271kpd7::MODE_KEYS,
            ModelId::Short(m) => m.picture_modes(),
            ModelId::Mag401qr20 => &mag401qr20::MODE_KEYS,
            ModelId::Mag322urd16 => &mag322urd16::MODE_KEYS,
            ModelId::MegX => &meg_x::MODE_KEYS,
        }
    }

    /// Resolve case-insensitive user input to a canonical picture-mode key.
    pub fn resolve_mode_key(self, input: &str) -> Option<&'static str> {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mpgoled322urdy24 => {
                mpg322ur_x24::Mode::resolve_key(input).map(|m| m.key())
            }
            ModelId::Mag271kpd7 => mpg322ur_x24::Mode::resolve_key(input)
                .map(|m| m.key())
                .filter(|k| mag271kpd7::MODE_KEYS.contains(k)),
            ModelId::Short(m) => m.picture_modes().iter().copied().find(|k| k.eq_ignore_ascii_case(input)),
            ModelId::Mag401qr20 => mpg322ur_x24::Mode::resolve_key(input)
                .map(|m| m.key())
                .filter(|k| mag401qr20::MODE_KEYS.contains(k)),
            ModelId::Mag322urd16 => mpg322ur_x24::Mode::resolve_key(input)
                .map(|m| m.key())
                .filter(|k| mag322urd16::MODE_KEYS.contains(k)),
            ModelId::MegX => meg_x::resolve_mode_key(input),
        }
    }

    /// Exact lowercase legacy keys accepted on profile/backup/storage load.
    pub fn mode_aliases(self) -> &'static [(&'static str, &'static str)] {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => mpg322ur_x24::Mode::KEY_ALIASES,
        }
    }

    /// The settings each picture mode keeps for itself: what a mode switch applies from a stored
    /// profile (everything else is global and keeps the device's value).
    pub fn mode_scoped_settings(self) -> &'static [&'static str] {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => mpg322ur_x24::settings::MODE_SCOPED,
        }
    }

    /// Protected payload offsets and field names that high-level writes may not alter.
    pub fn protected_offsets(self) -> &'static [(usize, &'static str)] {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::plan::PROTECTED_OFFSETS,
            // Nothing is written to a read-only model.
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => &[],
        }
    }

    /// Picture modes that may not be applied while HDR is on.
    pub fn mode_blocked_while_hdr(self, mode: &str) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                mpg322ur_x24::Mode::from_key(mode).is_some_and(|m| !m.allowed_while_hdr())
            }
        }
    }

    /// Settings the monitor's OSD greys out while HDR is on; the planners refuse them in HDR.
    pub fn disabled_in_hdr(self, id: &str) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => mpg322ur_x24::settings::disabled_in_hdr(id),
        }
    }

    /// Settings the planners refuse while HDR is on ([`Self::disabled_in_hdr`] plus the picture
    /// settings Gaming Intelligence's HDR path never sends).
    pub fn refused_in_hdr(self, id: &str) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => mpg322ur_x24::settings::refused_in_hdr(id),
        }
    }

    /// The parent predicates (`(parent id, required value)`) that must all hold for setting
    /// `id` to be active; empty when it has none.
    pub fn parent_gates(self, id: &str) -> &'static [(&'static str, i32)] {
        match self {
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => mpg322ur_x24::settings::parent_gates(id),
        }
    }

    /// Validate that `profile` belongs to `self`, names a picture mode of `self`, and has
    /// well-formed model-specific `data`.
    pub fn validate_profile(self, profile: &ModeProfile) -> Result<(), ImportError> {
        if profile.model != self {
            return Err(ImportError::BadField("model".into()));
        }
        if !self.picture_modes().contains(&profile.mode) {
            return Err(ImportError::BadField("mode".into()));
        }
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let mode = mpg322ur_x24::Mode::from_key(profile.mode)
                    .ok_or_else(|| ImportError::BadField("mode".into()))?;
                mpg322ur_x24::profiles::from_data(mode, &profile.data)?;
            }
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                return Err(ImportError::UnknownModel(self.info().gi_model_index));
            }
        }
        Ok(())
    }

    /// Validate a values report (`5800<00` reply) for this model: length, header, CR.
    pub fn check_values_report(self, values: &[u8]) -> Result<(), CodecError> {
        if let ModelId::Short(m) = self { return m.validate(values); }
        let v = mpg322ur_x24_report(values)?;
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::codec::check_values_report(v),
            ModelId::Mpg271qrQdOledX50 => mpg271qr_qd_oled_x50::codec::check_values_report(v),
            ModelId::Mpg341cqrQdOledX36 => mpg341cqr_qd_oled_x36::codec::check_values_report(v),
            ModelId::Mag271kpd7 => mag271kpd7::codec::check_values_report(v),
            ModelId::Short(_) => unreachable!(),
            ModelId::Mag401qr20 => mag401qr20::codec::check_values_report(v),
            ModelId::Mag322urd16 => mag322urd16::codec::check_values_report(v),
            ModelId::MegX => meg_x::codec::check_values_report(v),
            ModelId::Mpgoled322urdy24 => mpgoled322urdy24::codec::check_values_report(v),
        }
    }

    /// Validate a status report (`5800<10` reply) for this model.
    pub fn check_status_report(self, status: &[u8]) -> Result<(), CodecError> {
        if let ModelId::Short(_) = self { return short_models::check_status(status); }
        let s = mpg322ur_x24_report(status)?;
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::codec::check_status_report(s),
            ModelId::Mpg271qrQdOledX50 => mpg271qr_qd_oled_x50::codec::check_status_report(s),
            ModelId::Mpg341cqrQdOledX36 => mpg341cqr_qd_oled_x36::codec::check_status_report(s),
            ModelId::Mag271kpd7 => mag271kpd7::codec::check_status_report(s),
            ModelId::Short(_) => unreachable!(),
            ModelId::Mag401qr20 => mag401qr20::codec::check_status_report(s),
            ModelId::Mag322urd16 => mag322urd16::codec::check_status_report(s),
            ModelId::MegX => meg_x::codec::check_status_report(s),
            ModelId::Mpgoled322urdy24 => mpgoled322urdy24::codec::check_status_report(s),
        }
    }

    /// Validate an outgoing combined write for this model. A read-only model accepts none.
    pub fn check_write_payload(self, payload: &[u8]) -> Result<(), CodecError> {
        if !self.info().writable {
            return Err(CodecError::Unsupported { what: "writing" });
        }
        let p = mpg322ur_x24_report(payload)?;
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::codec::check_values_report(p),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                Err(CodecError::Unsupported { what: "writing" })
            }
        }
    }

    pub fn hdr_from_status(self, status: &[u8]) -> Result<Option<bool>, CodecError> {
        if let ModelId::Short(_) = self { return Ok(None); }
        match self {
            ModelId::Mpg322urQdOledX24 => Ok(mpg322ur_x24::plan::hdr_from_status(
                mpg322ur_x24_report(status)?,
            )),
            // None of the other read-only models reads 115, and no MAG model reads 26.
            // MEG X and MPGOLED322URDY24 read 26 and 115 like the X24, but their HDR encodings are
            // evidenced only on the X24.
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                mpg322ur_x24_report(status)?;
                Ok(None)
            }
        }
    }

    pub fn snapshot(self, values: &[u8], status: &[u8]) -> Result<Snapshot, CodecError> {
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mpg322ur_x24::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(m, _)| m.key())
                        .collect(),
                    settings: mpg322ur_x24::plan::snapshot(v, s)?,
                })
            }
            ModelId::Mpg271qrQdOledX50 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mpg271qr_qd_oled_x50::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(m, _)| m.key())
                        .collect(),
                    settings: mpg271qr_qd_oled_x50::snapshot(v, s)?,
                })
            }
            ModelId::Mpg341cqrQdOledX36 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mpg341cqr_qd_oled_x36::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(m, _)| m.key())
                        .collect(),
                    settings: mpg341cqr_qd_oled_x36::snapshot(v, s)?,
                })
            }
            ModelId::Mpgoled322urdy24 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mpgoled322urdy24::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(m, _)| m.key())
                        .collect(),
                    settings: mpgoled322urdy24::snapshot(v, s)?,
                })
            }
            ModelId::Mag271kpd7 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mag271kpd7::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(m, _)| m.key())
                        .collect(),
                    settings: mag271kpd7::snapshot(v, s)?,
                })
            }
            ModelId::Short(m) => m.snapshot(values, status),
            ModelId::Mag401qr20 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mag401qr20::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(m, _)| m.key())
                        .collect(),
                    settings: mag401qr20::snapshot(v, s)?,
                })
            }
            ModelId::Mag322urd16 => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                let (p, modes) = mag322urd16::load_state(v, s)?;
                Ok(Snapshot {
                    mode: p.mode.key(),
                    available_modes: modes
                        .iter()
                        .filter(|(_, on)| *on)
                        .map(|(m, _)| m.key())
                        .collect(),
                    settings: mag322urd16::snapshot(v, s)?,
                })
            }
            ModelId::MegX => {
                let (v, s) = (mpg322ur_x24_report(values)?, mpg322ur_x24_report(status)?);
                Ok(Snapshot {
                    settings: meg_x::snapshot(v, s)?,
                    mode: meg_x::mode_key(v),
                    available_modes: meg_x::codec::available_modes(s),
                })
            }
        }
    }

    pub fn plan_set(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        id: &str,
        value: i32,
        confirm: bool,
    ) -> Result<Plan, Refusal> {
        self.check_writable()?;
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::plan::plan_set(
                mpg322ur_x24_report(values)?,
                mpg322ur_x24_report(status)?,
                ctx,
                id,
                value,
                confirm,
            ),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                Err(Refusal::ReadOnlyModel { model: self })
            }
        }
    }

    /// Switch picture mode and restore `target`'s stored settings. Always needs `confirm`.
    pub fn plan_switch_mode(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        target: &ModeProfile,
        confirm: bool,
    ) -> Result<Plan, Refusal> {
        self.check_writable()?;
        if target.model != self {
            return Err(Refusal::WrongModel {
                expected: self,
                got: target.model,
            });
        }
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let mode =
                    mpg322ur_x24::Mode::from_key(target.mode).ok_or_else(|| Refusal::Codec {
                        message: format!("unknown picture mode {:?}", target.mode),
                    })?;
                let p = mpg322ur_x24::profiles::from_data(mode, &target.data).map_err(|e| {
                    Refusal::Codec {
                        message: e.to_string(),
                    }
                })?;
                mpg322ur_x24::plan::plan_switch_mode(
                    mpg322ur_x24_report(values)?,
                    mpg322ur_x24_report(status)?,
                    ctx,
                    &p,
                    confirm,
                )
            }
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                Err(Refusal::ReadOnlyModel { model: self })
            }
        }
    }

    /// [`Refusal::ReadOnlyModel`] for a model without evidenced writes, before anything else.
    fn check_writable(self) -> Result<(), Refusal> {
        if self.info().writable {
            Ok(())
        } else {
            Err(Refusal::ReadOnlyModel { model: self })
        }
    }

    /// Set `id` to `value` under `c`: a confirmed send carries exactly the reviewed plan or nothing.
    pub fn plan_set_with(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        id: &str,
        value: i32,
        c: Confirmation,
    ) -> Result<Plan, Refusal> {
        self.plan_with(values, c, false, |confirm| {
            self.plan_set(values, status, ctx, id, value, confirm)
        })
    }

    /// Like [`ModelId::plan_switch_mode`] under `c`.
    pub fn plan_switch_mode_with(
        self,
        values: &[u8],
        status: &[u8],
        ctx: Context,
        target: &ModeProfile,
        c: Confirmation,
    ) -> Result<Plan, Refusal> {
        self.plan_with(values, c, true, |confirm| {
            self.plan_switch_mode(values, status, ctx, target, confirm)
        })
    }

    fn plan_with(
        self,
        values: &[u8],
        c: Confirmation,
        is_switch: bool,
        mut plan: impl FnMut(bool) -> Result<Plan, Refusal>,
    ) -> Result<Plan, Refusal> {
        self.check_writable()?;
        match c {
            Confirmation::Preview => {
                self.recognized_mode(values)
                    .ok_or(Refusal::StartingModeUnknown)?;
                plan(true)
            }
            Confirmation::None => match plan(false) {
                Err(Refusal::NeedsConfirmation { .. }) => {
                    let from_mode = self
                        .recognized_mode(values)
                        .ok_or(Refusal::StartingModeUnknown)?;
                    let p = plan(true)?;
                    let fingerprint = Some(self.plan_fingerprint(values, &p));
                    Err(Refusal::NeedsConfirmation {
                        id: p.id,
                        effects: p.effects,
                        change: Some(p.change),
                        from_mode: Some(from_mode),
                        fingerprint,
                    })
                }
                other => other,
            },
            Confirmation::Reviewed(r) => {
                if let Some(expected) = r.from_mode {
                    let found = self.recognized_mode(values);
                    if found != Some(expected) {
                        return Err(Refusal::ModeChanged { expected, found });
                    }
                } else if is_switch {
                    return Err(Refusal::StartingModeUnknown);
                }
                let from_mode = self
                    .recognized_mode(values)
                    .ok_or(Refusal::StartingModeUnknown)?;
                let p = plan(true)?;
                if p.wire_changes.is_empty() {
                    return Ok(p);
                }
                let fingerprint = self.plan_fingerprint(values, &p);
                if fingerprint != r.fingerprint {
                    return Err(Refusal::PlanChanged {
                        id: p.id,
                        effects: p.effects,
                        change: p.change,
                        from_mode,
                        fingerprint,
                    });
                }
                Ok(p)
            }
        }
    }

    /// FNV-1a digest of what `plan` changes on a device reporting `values`: the model, the
    /// recognized picture mode, the request, its effects and the changed bytes. Unchanged
    /// payload bytes are left out so unrelated activity does not invalidate a review.
    pub fn plan_fingerprint(self, values: &[u8], plan: &Plan) -> PlanFingerprint {
        let mut h = Fnv1a::new();
        h.bytes(b"moncontrol-plan-v1\0");
        h.bytes(self.info().key.as_bytes());
        h.bytes(b"\0");
        h.bytes(self.recognized_mode(values).unwrap_or("").as_bytes());
        h.bytes(b"\0");
        h.bytes(plan.id.as_bytes());
        h.bytes(b"\0");
        h.bytes(&plan.value.to_le_bytes());
        match &plan.change {
            Change::Setting { id, from, to } => {
                h.bytes(b"setting\0");
                h.bytes(id.as_bytes());
                h.bytes(b"\0");
                h.bytes(&from.to_le_bytes());
                h.bytes(&to.to_le_bytes());
            }
            Change::Mode { from, to } => {
                h.bytes(b"mode\0");
                h.bytes(from.as_bytes());
                h.bytes(b"\0");
                h.bytes(to.as_bytes());
                h.bytes(b"\0");
            }
        }
        h.bytes(&(plan.effects.len() as u32).to_le_bytes());
        for e in &plan.effects {
            h.bytes(e.id.as_bytes());
            h.bytes(b"\0");
            h.bytes(&e.from.to_le_bytes());
            h.bytes(&e.to.to_le_bytes());
        }
        h.bytes(&(plan.wire_changes.len() as u32).to_le_bytes());
        for c in &plan.wire_changes {
            h.bytes(&(c.offset as u32).to_le_bytes());
            h.bytes(&[c.from, c.to]);
        }
        PlanFingerprint(h.0)
    }

    /// Offsets of `after_values` that disagree with the plan (empty = verified).
    pub fn verify(self, plan: &Plan, after_values: &[u8]) -> Vec<usize> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::plan::verify(plan, after_values),
            // Nothing is ever applied to a read-only model, so nothing can verify.
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                (0..after_values.len()).collect()
            }
        }
    }

    /// The picture-mode key `values` reports, or `None` when the mode byte is not one the model
    /// knows. [`ModelId::snapshot`] and [`ModelId::capture_profile`] fall back to a default mode
    /// for such a byte (as the vendor app does), so check this before trusting their mode.
    pub fn recognized_mode(self, values: &[u8]) -> Option<&'static str> {
        match self {
            // GI's ConvertUARTToMode sends 137 and 149 to the same mapping as 142.
            ModelId::Mpg322urQdOledX24
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mpgoled322urdy24 => {
                mpg322ur_x24::recognized_mode(mpg322ur_x24_report(values).ok()?).map(|m| m.key())
            }
            ModelId::Mpg271qrQdOledX50 => {
                mpg271qr_qd_oled_x50::recognized_mode(mpg322ur_x24_report(values).ok()?)
                    .map(|m| m.key())
            }
            // 144, 147 and 153 decode byte 71 like 142, but their list has no Premium Color or Adobe RGB.
            ModelId::Mag271kpd7 => {
                mag271kpd7::recognized_mode(mpg322ur_x24_report(values).ok()?).map(|m| m.key())
            }
            ModelId::Short(m) => m.mode(values),
            ModelId::Mag401qr20 => {
                mag401qr20::recognized_mode(mpg322ur_x24_report(values).ok()?).map(|m| m.key())
            }
            ModelId::Mag322urd16 => {
                mag322urd16::recognized_mode(mpg322ur_x24_report(values).ok()?).map(|m| m.key())
            }
            ModelId::MegX => meg_x::recognized_mode(mpg322ur_x24_report(values).ok()?),
        }
    }

    /// Where catalogued setting `id` keeps its value inside this model's [`ModeProfile::data`],
    /// as a JSON pointer (`serde_json::Value::pointer`). Lets model-independent code carry one
    /// setting's value between profiles without knowing the data layout.
    pub fn profile_value_pointer(self, id: &str) -> Option<String> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::profiles::value_pointer(id),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => None,
        }
    }

    /// Like [`ModelId::profile_value_pointer`], for the setting's whole field in the profile data
    /// (its value with any flags, e.g. whether it was observed when captured).
    pub fn profile_field_pointer(self, id: &str) -> Option<String> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::profiles::field_pointer(id),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => None,
        }
    }

    /// The device's current settings as a stored profile of its current mode.
    pub fn capture_profile(self, values: &[u8], status: &[u8]) -> Result<ModeProfile, CodecError> {
        match self {
            ModelId::Mpg322urQdOledX24 => {
                let (p, _) = mpg322ur_x24::load_state(
                    mpg322ur_x24_report(values)?,
                    mpg322ur_x24_report(status)?,
                )?;
                Ok(ModeProfile {
                    model: self,
                    mode: p.mode.key(),
                    data: mpg322ur_x24::profiles::to_data(&p),
                })
            }
            // A stored profile only feeds a mode switch, which a read-only model refuses.
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                Err(CodecError::Unsupported {
                    what: "profile capture",
                })
            }
        }
    }

    /// Short-report command to poll for a pending Panel Protect reminder, if supported.
    pub fn reminder_poll_command(self) -> Option<&'static [u8]> {
        match self {
            ModelId::Mpg322urQdOledX24 => Some(mpg322ur_x24::reminder::POLL_CMD),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => None,
        }
    }

    /// Decode a Panel Protect reminder poll response for this model, if supported.
    pub fn decode_reminder(self, raw: &[u8]) -> Option<ReminderPoll> {
        match self {
            ModelId::Mpg322urQdOledX24 => Some(mpg322ur_x24::reminder::decode(raw)),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => None,
        }
    }

    /// Encode an explicit reply command for a Panel Protect reminder event on this model.
    pub fn encode_reminder_reply(
        self,
        event: ReminderEvent,
        reply: ReminderReply,
    ) -> Result<&'static [u8], ReminderReplyError> {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::reminder::encode_reply(event, reply),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => {
                Err(ReminderReplyError::UnsupportedModel { model: self })
            }
        }
    }

    /// Returns `true` if `raw` is a valid Panel Protect reminder reply ACK for this model.
    pub fn is_reminder_ack(self, raw: &[u8]) -> bool {
        match self {
            ModelId::Mpg322urQdOledX24 => mpg322ur_x24::reminder::is_ack(raw),
            ModelId::Mpg271qrQdOledX50
            | ModelId::Mpg341cqrQdOledX36
            | ModelId::Mag271kpd7
            | ModelId::Short(_)
            | ModelId::Mag401qr20
            | ModelId::Mag322urd16
            | ModelId::MegX
            | ModelId::Mpgoled322urdy24 => false,
        }
    }
}

struct Fnv1a(u64);

impl Fnv1a {
    fn new() -> Self {
        Fnv1a(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}
