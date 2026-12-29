//! Pure (I/O-free) protocol models for MSI monitors controlled over Gaming Intelligence
//! combined reports or short commands.
//!
//! * [`model`]: the model registry ([`ModelId`], [`ModelInfo`], [`MODELS`]) and the
//!   model-independent entry points (snapshot, planning, verification, profile capture).
//! * [`catalog`], [`plan`], [`profiles`], [`reminder`], [`error`]: model-independent types.
//! * [`short`] and [`short_models`]: one-setting commands and firmware-dependent model tables.
//! * `models`: per-model implementations for monitors with combined reports.
//!
//! No I/O happens here. The HID transport lives in `moncontrol-hid`.

pub mod catalog;
pub mod error;
pub mod model;
mod models;
/// Framing shared by the combined-report transport.
pub mod framing {
    pub use crate::models::mpg322ur_qd_oled_x24::codec::{
        PAYLOAD_LEN, REPORT_ID, STATUS_CR, STATUS_HEADER, STATUS_QUERY, VALUES_CR, VALUES_HEADER, VALUES_QUERY,
    };
}
/// Codec fixtures used by the workspace's offline reference tests.
#[cfg(feature = "test-fixtures")]
#[doc(hidden)]
pub mod fixtures {
    pub use crate::models::{
        mag271kpd7, mag322urd16, mag401qr20, meg_x, mpg271qr_qd_oled_x50, mpg322ur_qd_oled_x24, mpg341cqr_qd_oled_x36,
        mpgoled322urdy24,
    };
}
pub mod plan;
pub mod profiles;
pub mod reminder;
pub mod short;
pub mod short_models;

pub use catalog::SettingView;
pub use error::CodecError;
pub use model::{MODELS, ModelId, ModelInfo};
pub use plan::{Context, ExecutablePlan, PlanPreview, Refusal};
pub use reminder::{ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError};
