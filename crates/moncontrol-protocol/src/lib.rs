//! Pure (I/O-free) protocol models for MSI monitors controlled over the Gaming Intelligence
//! combined report.
//!
//! * [`model`]: the model registry ([`ModelId`], [`ModelInfo`], [`MODELS`]) and the
//!   model-independent entry points (snapshot, planning, verification, profile capture).
//! * [`catalog`], [`plan`], [`profiles`], [`reminder`], [`error`]: model-independent types.
//! * [`short`]: GI's one-setting read commands, for monitors without the combined report.
//! * [`models`]: per-model implementations (currently `mpg322ur_x24`, the MPG322UR X24).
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
