//! Panel Protect reminder short-report codec for MSI MPG 322UR QD-OLED X24.
//!
//! Wire format verified against the 2026-11-26 live capture (`6800;30\r` poll,
//! `6b00;30001\r` consume-on-read `ShortTime` event, `5b00;30000\r` `Cancel` reply,
//! `5600+\r` ACK, and `6b00;30000\r` zero reply).

use crate::reminder::{ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError};

/// Leading report ID byte on 64-byte short HID reports.
pub const SHORT_REPORT_ID: u8 = 0x01;

/// Poll command (`6800;30\r`) sent over short report ID `0x01`.
pub const POLL_CMD: &[u8] = b"6800;30\r";

/// Expected 9-byte reply prefix (`6b00;3000`) before the single event-code byte and `\r`.
pub const REPLY_PREFIX: &[u8] = b"6b00;3000";

/// Cancel reply command (`5b00;30000\r`), live-captured & ACKed 2026-11-26.
pub const CANCEL_CMD: &[u8] = b"5b00;30000\r";

/// Execute reply command (`5b00;30001\r`).
pub const EXECUTE_CMD: &[u8] = b"5b00;30001\r";

/// Later reply command (`5b00;30002\r`), permitted only for [`ReminderEvent::ShortTimeWithLater`].
pub const LATER_CMD: &[u8] = b"5b00;30002\r";

/// Expected 6-byte ACK prefix (`5600+\r`), live-captured 2026-11-26.
pub const ACK_PREFIX: &[u8] = b"5600+\r";

/// Strip an optional leading `0x01` report ID so both 64-byte wire buffers and
/// 63-byte report-ID-stripped buffers decode identically.
pub fn normalize_short_report(raw: &[u8]) -> &[u8] {
    raw.strip_prefix(&[SHORT_REPORT_ID]).unwrap_or(raw)
}

/// Strictly decode a Panel Protect reminder poll response.
///
/// Requires `body.len() >= 11`, `&body[..9] == b"6b00;3000"`, `body[10] == b'\r'`, and all
/// trailing bytes `body[11..]` equal to `0`. Any other framing returns [`ReminderPoll::Malformed`].
pub fn decode(raw: &[u8]) -> ReminderPoll {
    let body = normalize_short_report(raw);
    if body.len() < 11
        || &body[..9] != REPLY_PREFIX
        || body[10] != b'\r'
        || !body[11..].iter().all(|&b| b == 0)
    {
        return ReminderPoll::Malformed;
    }
    let byte = body[9];
    let code = byte.checked_sub(0x30);
    match code {
        Some(0) => ReminderPoll::Zero,
        Some(1) => ReminderPoll::Event(ReminderEvent::ShortTime),
        Some(2) => ReminderPoll::Event(ReminderEvent::LongTime),
        Some(3) => ReminderPoll::Event(ReminderEvent::ForcedShortTime),
        Some(4) => ReminderPoll::Event(ReminderEvent::ForcedLongTime),
        Some(13) => ReminderPoll::Event(ReminderEvent::ShortTimeWithLater),
        _ => ReminderPoll::UnknownCode { byte, code },
    }
}

/// Encode an explicit reminder reply command, verifying that `reply` is allowed for `event`.
pub fn encode_reply(
    event: ReminderEvent,
    reply: ReminderReply,
) -> Result<&'static [u8], ReminderReplyError> {
    if !event.allowed_replies().contains(&reply) {
        return Err(ReminderReplyError::DisallowedReply { event, reply });
    }
    Ok(match reply {
        ReminderReply::Cancel => CANCEL_CMD,
        ReminderReply::Execute => EXECUTE_CMD,
        ReminderReply::Later => LATER_CMD,
    })
}

/// Returns `true` when `raw` (with or without leading `0x01`) is a strict `5600+\r` ACK
/// followed solely by zero padding bytes.
pub fn is_ack(raw: &[u8]) -> bool {
    let body = normalize_short_report(raw);
    body.len() >= ACK_PREFIX.len()
        && &body[..ACK_PREFIX.len()] == ACK_PREFIX
        && body[ACK_PREFIX.len()..].iter().all(|&b| b == 0)
}
