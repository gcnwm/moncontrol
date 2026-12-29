//! Panel Protect reminder protocol codec & dispatch tests.
//!
//! Replays exact 64-byte frames captured on 2026-11-26 from an MSI MPG 322UR QD-OLED X24
//! (`research/panel-reminder-live-2026-11-26-retry/event-sequence.jsonl`) and verifies strict
//! framing, event-code classification, ACK validation, and reply enforcement.

use moncontrol_protocol::fixtures::mpg322ur_qd_oled_x24::reminder;
use moncontrol_protocol::{ModelId, ReminderEvent, ReminderPoll, ReminderReply, ReminderReplyError};

const MPG322UR_QD_OLED_X24: ModelId = ModelId::Mpg322urQdOledX24;

// Exact 64-byte frames from 2026-11-26 live capture (`event-sequence.jsonl`).
const CAPTURED_POLL_OUT_HEX: &str = "01363830303B33300D00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";
const CAPTURED_SHORT_TIME_IN_HEX: &str = "01366230303B33303030310D00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";
const CAPTURED_BUTTON_SCAN_IN_HEX: &str = "01356230303131303030300D00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";
const CAPTURED_CANCEL_OUT_HEX: &str = "01356230303B33303030300D00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";
const CAPTURED_ACK_IN_HEX: &str = "01353630302B0D000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";
const CAPTURED_ZERO_IN_HEX: &str = "01366230303B33303030300D00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";

fn parse_hex_64(hex: &str) -> [u8; 64] {
    assert_eq!(hex.len(), 128);
    let mut out = [0u8; 64];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("valid hex");
    }
    out
}

fn pad_short_report(cmd: &[u8]) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[0] = 0x01;
    buf[1..1 + cmd.len()].copy_from_slice(cmd);
    buf
}

fn make_poll_frame(code_byte: u8) -> [u8; 64] {
    let mut buf = [0u8; 64];
    buf[0] = 0x01;
    buf[1..10].copy_from_slice(b"6b00;3000");
    buf[10] = code_byte;
    buf[11] = b'\r';
    buf
}

#[test]
fn replays_exact_2026_11_26_captured_frames() {
    let poll_out = parse_hex_64(CAPTURED_POLL_OUT_HEX);
    let short_time_in = parse_hex_64(CAPTURED_SHORT_TIME_IN_HEX);
    let button_scan_in = parse_hex_64(CAPTURED_BUTTON_SCAN_IN_HEX);
    let cancel_out = parse_hex_64(CAPTURED_CANCEL_OUT_HEX);
    let ack_in = parse_hex_64(CAPTURED_ACK_IN_HEX);
    let zero_in = parse_hex_64(CAPTURED_ZERO_IN_HEX);

    // Outgoing poll matches captured 64-byte frame byte-for-byte.
    let poll_cmd = MPG322UR_QD_OLED_X24.reminder_poll_command().expect("the MPG 322UR QD-OLED X24 supports reminders");
    assert_eq!(poll_cmd, b"6800;30\r");
    assert_eq!(pad_short_report(poll_cmd), poll_out);

    // Captured ShortTime event decodes identically with and without leading 0x01.
    assert_eq!(
        MPG322UR_QD_OLED_X24.decode_reminder(&short_time_in),
        Some(ReminderPoll::Event(ReminderEvent::ShortTime))
    );
    assert_eq!(
        MPG322UR_QD_OLED_X24.decode_reminder(&short_time_in[1..]),
        Some(ReminderPoll::Event(ReminderEvent::ShortTime))
    );

    // Captured zero frame decodes to ReminderPoll::Zero with and without leading 0x01.
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&zero_in), Some(ReminderPoll::Zero));
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&zero_in[1..]), Some(ReminderPoll::Zero));

    // Captured Cancel reply matches encoded command byte-for-byte.
    let cancel_cmd = MPG322UR_QD_OLED_X24
        .encode_reminder_reply(ReminderEvent::ShortTime, ReminderReply::Cancel)
        .expect("Cancel is allowed for ShortTime");
    assert_eq!(cancel_cmd, b"5b00;30000\r");
    assert_eq!(pad_short_report(cancel_cmd), cancel_out);

    // Captured ACK validates with and without leading 0x01.
    assert!(MPG322UR_QD_OLED_X24.is_reminder_ack(&ack_in));
    assert!(MPG322UR_QD_OLED_X24.is_reminder_ack(&ack_in[1..]));
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&ack_in), Some(ReminderPoll::Malformed));

    // Unrelated button-scan response (`5b00110000\r`) is Malformed and not an ACK.
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&button_scan_in), Some(ReminderPoll::Malformed));
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&button_scan_in[1..]), Some(ReminderPoll::Malformed));
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(&button_scan_in));
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(&button_scan_in[1..]));
}

#[test]
fn classifies_all_event_codes_0_through_15_including_punctuation() {
    let expected: [(u8, ReminderPoll); 16] = [
        (b'0', ReminderPoll::Zero),
        (b'1', ReminderPoll::Event(ReminderEvent::ShortTime)),
        (b'2', ReminderPoll::Event(ReminderEvent::LongTime)),
        (b'3', ReminderPoll::Event(ReminderEvent::ForcedShortTime)),
        (b'4', ReminderPoll::Event(ReminderEvent::ForcedLongTime)),
        (b'5', ReminderPoll::UnknownCode { byte: b'5', code: Some(5) }),
        (b'6', ReminderPoll::UnknownCode { byte: b'6', code: Some(6) }),
        (b'7', ReminderPoll::UnknownCode { byte: b'7', code: Some(7) }),
        (b'8', ReminderPoll::UnknownCode { byte: b'8', code: Some(8) }),
        (b'9', ReminderPoll::UnknownCode { byte: b'9', code: Some(9) }),
        (b':', ReminderPoll::UnknownCode { byte: b':', code: Some(10) }),
        (b';', ReminderPoll::UnknownCode { byte: b';', code: Some(11) }),
        (b'<', ReminderPoll::UnknownCode { byte: b'<', code: Some(12) }),
        (b'=', ReminderPoll::Event(ReminderEvent::ShortTimeWithLater)),
        (b'>', ReminderPoll::UnknownCode { byte: b'>', code: Some(14) }),
        (b'?', ReminderPoll::UnknownCode { byte: b'?', code: Some(15) }),
    ];

    for (code, (byte, want)) in expected.into_iter().enumerate() {
        assert_eq!(byte, 0x30 + code as u8);
        let frame = make_poll_frame(byte);
        assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&frame), Some(want.clone()), "with 0x01 for code {code}");
        assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&frame[1..]), Some(want), "without 0x01 for code {code}");
    }
}

#[test]
fn classifies_out_of_range_code_bytes_as_unknown() {
    let cases = [
        (0x00u8, None),
        (0x2Fu8, None), // '/' = 0x30 - 1
        (b'@', Some(16)),
        (b'A', Some(17)),
        (0xFFu8, Some(0xCF)),
    ];
    for (byte, expected_code) in cases {
        let frame = make_poll_frame(byte);
        assert_eq!(
            MPG322UR_QD_OLED_X24.decode_reminder(&frame),
            Some(ReminderPoll::UnknownCode { byte, code: expected_code }),
            "byte 0x{byte:02X}"
        );
        assert_eq!(
            MPG322UR_QD_OLED_X24.decode_reminder(&frame[1..]),
            Some(ReminderPoll::UnknownCode { byte, code: expected_code }),
            "stripped byte 0x{byte:02X}"
        );
    }
}

#[test]
fn rejects_malformed_poll_frames() {
    // Empty and report-ID-only buffers.
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&[]), Some(ReminderPoll::Malformed));
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&[0x01]), Some(ReminderPoll::Malformed));

    // Exact 11-byte minimal frame succeeds, but 10-byte truncated frame fails.
    assert_eq!(
        MPG322UR_QD_OLED_X24.decode_reminder(b"6b00;30001\r"),
        Some(ReminderPoll::Event(ReminderEvent::ShortTime))
    );
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(b"6b00;30001"), Some(ReminderPoll::Malformed));
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(b"\x016b00;30001"), Some(ReminderPoll::Malformed));

    // Wrong headers (button scan, uppercase, single-bit flip, double 0x01 report ID).
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(b"5b00110000\r"), Some(ReminderPoll::Malformed));
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(b"6B00;30001\r"), Some(ReminderPoll::Malformed));
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(b"6b00;30011\r"), Some(ReminderPoll::Malformed));
    let mut double_id = [0u8; 64];
    double_id[0] = 0x01;
    double_id[1] = 0x01;
    double_id[2..13].copy_from_slice(b"6b00;30001\r");
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&double_id), Some(ReminderPoll::Malformed));

    // Missing or wrong CR terminator.
    let mut missing_cr = make_poll_frame(b'1');
    missing_cr[11] = b'\n';
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&missing_cr), Some(ReminderPoll::Malformed));
    missing_cr[11] = 0x00;
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&missing_cr), Some(ReminderPoll::Malformed));

    // Non-zero trailing padding byte right after CR and at the very end of the 64-byte report.
    let mut trailing_near = make_poll_frame(b'1');
    trailing_near[12] = 0x01;
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&trailing_near), Some(ReminderPoll::Malformed));

    let mut trailing_far = make_poll_frame(b'0');
    trailing_far[63] = 0xFF;
    assert_eq!(MPG322UR_QD_OLED_X24.decode_reminder(&trailing_far), Some(ReminderPoll::Malformed));
}

#[test]
fn validates_ack_frames_strictly() {
    // Minimal and zero-padded ACK frames, with and without report ID.
    assert!(MPG322UR_QD_OLED_X24.is_reminder_ack(b"5600+\r"));
    assert!(MPG322UR_QD_OLED_X24.is_reminder_ack(b"\x015600+\r"));
    assert!(MPG322UR_QD_OLED_X24.is_reminder_ack(&pad_short_report(b"5600+\r")));
    assert!(MPG322UR_QD_OLED_X24.is_reminder_ack(&pad_short_report(b"5600+\r")[1..]));

    // Reject empty, truncated, wrong character, missing CR, double ID, and non-zero trailing bytes.
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(&[]));
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(&[0x01]));
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(b"5600+"));
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(b"5600-\r"));
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(b"5600+\n"));
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(b"\x01\x015600+\r"));

    let mut bad_tail = pad_short_report(b"5600+\r");
    bad_tail[7] = b'!';
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(&bad_tail));
    bad_tail[7] = 0;
    bad_tail[63] = 1;
    assert!(!MPG322UR_QD_OLED_X24.is_reminder_ack(&bad_tail));
}

#[test]
fn enforces_full_event_reply_matrix() {
    let all_events = [
        ReminderEvent::ShortTime,
        ReminderEvent::LongTime,
        ReminderEvent::ForcedShortTime,
        ReminderEvent::ForcedLongTime,
        ReminderEvent::ShortTimeWithLater,
    ];
    let all_replies = [ReminderReply::Cancel, ReminderReply::Execute, ReminderReply::Later];

    for event in all_events {
        for reply in all_replies {
            let res = MPG322UR_QD_OLED_X24.encode_reminder_reply(event, reply);
            let allowed = event.allowed_replies().contains(&reply);
            match (event, reply) {
                (ReminderEvent::ShortTimeWithLater, ReminderReply::Later) => {
                    assert!(allowed);
                    assert_eq!(res, Ok(reminder::LATER_CMD));
                    assert_eq!(res.unwrap(), b"5b00;30002\r");
                }
                (_, ReminderReply::Later) => {
                    assert!(!allowed);
                    assert_eq!(res, Err(ReminderReplyError::DisallowedReply { event, reply }));
                }
                (_, ReminderReply::Cancel) => {
                    assert!(allowed);
                    assert_eq!(res, Ok(reminder::CANCEL_CMD));
                    assert_eq!(res.unwrap(), b"5b00;30000\r");
                }
                (_, ReminderReply::Execute) => {
                    assert!(allowed);
                    assert_eq!(res, Ok(reminder::EXECUTE_CMD));
                    assert_eq!(res.unwrap(), b"5b00;30001\r");
                }
            }
        }
    }
}

#[test]
fn normalize_short_report_strips_at_most_one_report_id() {
    assert_eq!(reminder::normalize_short_report(&[]), b"");
    assert_eq!(reminder::normalize_short_report(&[0x01]), b"");
    assert_eq!(reminder::normalize_short_report(&[0x01, 0x01, b'a']), &[0x01, b'a']);
    assert_eq!(reminder::normalize_short_report(b"6b00;30001\r"), b"6b00;30001\r");
    assert_eq!(reminder::normalize_short_report(b"\x016b00;30001\r"), b"6b00;30001\r");
}

#[test]
fn reminder_types_serde_and_error_display() {
    assert_eq!(serde_json::to_string(&ReminderEvent::ShortTime).unwrap(), "\"short_time\"");
    assert_eq!(serde_json::to_string(&ReminderEvent::LongTime).unwrap(), "\"long_time\"");
    assert_eq!(serde_json::to_string(&ReminderEvent::ForcedShortTime).unwrap(), "\"forced_short_time\"");
    assert_eq!(serde_json::to_string(&ReminderEvent::ForcedLongTime).unwrap(), "\"forced_long_time\"");
    assert_eq!(serde_json::to_string(&ReminderEvent::ShortTimeWithLater).unwrap(), "\"short_time_with_later\"");
    assert_eq!(
        serde_json::from_str::<ReminderEvent>("\"short_time_with_later\"").unwrap(),
        ReminderEvent::ShortTimeWithLater
    );

    assert_eq!(serde_json::to_string(&ReminderReply::Cancel).unwrap(), "\"cancel\"");
    assert_eq!(serde_json::to_string(&ReminderReply::Execute).unwrap(), "\"execute\"");
    assert_eq!(serde_json::to_string(&ReminderReply::Later).unwrap(), "\"later\"");
    assert_eq!(serde_json::from_str::<ReminderReply>("\"execute\"").unwrap(), ReminderReply::Execute);

    let unsupported = ReminderReplyError::UnsupportedModel { model: MPG322UR_QD_OLED_X24 };
    assert!(unsupported.to_string().contains("mpg322ur_qd_oled_x24"));

    let disallowed =
        ReminderReplyError::DisallowedReply { event: ReminderEvent::ShortTime, reply: ReminderReply::Later };
    let msg = disallowed.to_string();
    assert!(msg.contains("Later") && msg.contains("ShortTime"));
}
