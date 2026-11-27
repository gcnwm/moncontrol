//! Model-independent Panel Protect reminder protocol types.
//!
//! Reminder polls and replies are decoded and validated here with zero I/O. Per-model
//! wire framing lives under `models::<model>::reminder` and is dispatched via [`ModelId`].

use crate::model::ModelId;
use serde::{Deserialize, Serialize};

/// Actionable Panel Protect reminder event reported by the monitor scaler.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderEvent {
    /// Short-interval reminder (wire code `1`, ASCII `b'1'`; live-captured 2026-11-26).
    ShortTime,
    /// Long-interval reminder (wire code `2`, ASCII `b'2'`).
    LongTime,
    /// Forced short-interval reminder (wire code `3`, ASCII `b'3'`).
    ForcedShortTime,
    /// Forced long-interval reminder (wire code `4`, ASCII `b'4'`).
    ForcedLongTime,
    /// Short-interval reminder with "Later" option (wire code `13`, ASCII `b'='` = `0x3D`).
    ShortTimeWithLater,
}

/// Explicit user reply to a Panel Protect reminder event.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderReply {
    Cancel,
    Execute,
    Later,
}

impl ReminderEvent {
    /// Replies permitted by the scaler protocol for this reminder event.
    pub fn allowed_replies(self) -> &'static [ReminderReply] {
        match self {
            ReminderEvent::ShortTime
            | ReminderEvent::LongTime
            | ReminderEvent::ForcedShortTime
            | ReminderEvent::ForcedLongTime => &[ReminderReply::Execute, ReminderReply::Cancel],
            ReminderEvent::ShortTimeWithLater => {
                &[ReminderReply::Execute, ReminderReply::Later, ReminderReply::Cancel]
            }
        }
    }
}

/// Decoded result of a Panel Protect reminder poll response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReminderPoll {
    /// Observed the zero reply (`6b00;30000\r` on X24).
    ///
    /// This is explicitly the ambiguous zero reply, NOT proven idle: the scaler returns
    /// `6b00;30000\r` both when no reminder is pending and immediately after a
    /// consume-on-read reminder frame (`6b00;30001\r`) has been read, and can also return
    /// zero on rejected requests. Callers must not clear an active pending reminder on
    /// `Zero`, and must emit neither a prompt nor a reply.
    Zero,
    /// Recognized actionable scaler reminder event.
    Event(ReminderEvent),
    /// Structurally valid reminder frame whose code is UI-only (`11`/`12`), unverified
    /// (`5..=10`, `14`, `15`), or outside `0..=15`. Must yield neither a prompt nor a reply.
    UnknownCode { byte: u8, code: Option<u8> },
    /// Wrong header, truncated payload, missing CR terminator, or non-zero trailing padding.
    Malformed,
}

/// Error returned when encoding a Panel Protect reminder reply is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReminderReplyError {
    UnsupportedModel { model: ModelId },
    DisallowedReply { event: ReminderEvent, reply: ReminderReply },
}

impl std::fmt::Display for ReminderReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReminderReplyError::UnsupportedModel { model } => {
                write!(f, "model {} does not support panel protect reminder replies", model.info().key)
            }
            ReminderReplyError::DisallowedReply { event, reply } => {
                write!(f, "reply {reply:?} is not allowed for reminder event {event:?}")
            }
        }
    }
}

impl std::error::Error for ReminderReplyError {}
