//! Pure (I/O-free) protocol models for MSI monitors controlled over Gaming Intelligence
//! combined reports or short commands.
//!
//! * [`model`]: the model registry ([`ModelId`], [`ModelInfo`], [`MODELS`]) and the
//!   model-independent entry points (snapshot, planning, verification, profile capture).
//! * [`catalog`], [`plan`], [`profiles`], [`reminder`], [`error`]: model-independent types.
//! * [`short`] and [`short_models`]: one-setting commands and firmware-dependent model tables.
//! * [`models`]: per-model implementations for monitors with combined reports.
//!
//! No I/O happens here. The HID transport lives in `moncontrol-hid`.

pub mod catalog;
pub mod error;
pub mod model;
pub mod models;
pub mod plan;
pub mod profiles;
pub mod reminder;
pub mod short;
pub mod short_models;

pub use catalog::SettingView;
pub use error::CodecError;
pub use model::{MODELS, ModelId, ModelInfo};
pub use plan::{Context, Plan, Refusal};
pub use reminder::{ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError};
