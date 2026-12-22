//! GI's short read commands, against the MPG 322UR QD-OLED X24's replies to all of them
//! (`research/data/read-probes-all.csv`, 2026-11-02; report ID and padding removed).

use moncontrol_protocol::short::{by_id, decode_uart_version, is_refusal, ShortValue, READS};

const REPLIES: &[(u16, &[u8])] = &[
    (1, b"5b00200000\r"),
    (2, b"6b00;30000\r"),
    (3, b"6b00;30000\r"),
    (5, b"6b00;30000\r"),
    (6, b"6b00;30000\r"),
    (7, b"5b00250000\r"),
    (8, b"5b00260000\r"),
    (9, b"5b00270000\r"),
    (10, b"5b00280001\r"),
    (11, b"5b002:0000\r"),
    (12, b"5b00300000\r"),
    (13, b"5b00310000\r"),
    (14, b"6b00;30000\r"),
    (15, b"5b00340000\r"),
    (16, b"5b00400100\r"),
    (17, b"5b00410070\r"),
    (18, b"5b00420000\r"),
    (19, b"5b00430001\r"),
    (20, b"5b00500002\r"),
    (24, b"5b00810000\r"),
    (25, b"5b00820020\r"),
    (27, b"5b00251000\r"),
    (30, b"5b00263000\r"),
    (34, b"5b00600000\r"),
    (35, b"6b00;30000\r"),
    (36, b"5b00620000\r"),
    (37, b"5b00630000\r"),
    (38, b"5b00640000\r"),
    (39, b"5b00830000\r"),
    (40, b"5b00434\x90\x91\x94\r"),
    (44, b"5b00900002\r"),
    (45, b"5b00910004\r"),
    (46, b"5b00920006\r"),
    (47, b"5b00930003\r"),
    (49, b"6b00;30000\r"),
    (50, b"5b00120000\r"),
    (61, b"6b00;30000\r"),
    (64, b"5b00160001\r"),
    (65, b"5b00170240\r"),
    (77, b"5b002;0000\r"),
    (79, b"6b00;30000\r"),
    (80, b"6b00;30000\r"),
    (81, b"6b00;30000\r"),
    (82, b"6b00;30000\r"),
    (83, b"5b00190001\r"),
    (88, b"5b00880001\r"),
    (89, b"6b00;30000\r"),
    (92, b"5b00510001\r"),
    (93, b"5b008:0000\r"),
    (94, b"5b002A0000\r"),
    (95, b"5b002A1000\r"),
    (96, b"5b002A2000\r"),
    (98, b"5b006=0001\r"),
    (99, b"6b00;30000\r"),
    (102, b"6b00;30000\r"),
    (103, b"6b00;30000\r"),
    (104, b"6b00;30000\r"),
    (105, b"5b008>0000\r"),
    (106, b"5b00271002\r"),
    (107, b"6b00;30000\r"),
    (108, b"6b00;30000\r"),
    (110, b"5b00611002\r"),
    (111, b"5b00612000\r"),
    (113, b"6b00;30000\r"),
    (114, b"6b00;30000\r"),
    (115, b"5b00;00002\r"),
    (118, b"5b00;20001\r"),
    (119, b"5b00860001\r"),
    (120, b"5b00740080\r"),
    (121, b"5b004:0000\r"),
    (122, b"5b008A0001\r"),
    (123, b"5b00;21000\r"),
    (124, b"5b00;22000\r"),
    (125, b"5b00;23006\r"),
    (136, b"5b00;50001\r"),
    (137, b"5b00;51000\r"),
    (138, b"5b00;60001\r"),
    (139, b"5b00;61003\r"),
    (140, b"5b00;70001\r"),
    (141, b"5b00;71000\r"),
    (143, b"5b002B0000\r"),
    (144, b"5b00;90000\r"),
    (148, b"5b002D0000\r"),
    (149, b"5b008B0001\r"),
    (150, b"5b001;000<\r"),
    (151, b"5b00;80001\r"),
    (152, b"5b00;81002\r"),
    (153, b"6b00;30000\r"),
    (155, b"6b00;30000\r"),
    (156, b"6b00;30000\r"),
    (157, b"6b00;30000\r"),
    (158, b"6b00;30000\r"),
    (159, b"6b00;30000\r"),
    (160, b"6b00;30000\r"),
    (161, b"6b00;30000\r"),
    (162, b"6b00;30000\r"),
    (163, b"6b00;30000\r"),
    (201, b"6b00;30000\r"),
];

fn padded(reply: &[u8]) -> Vec<u8> {
    let mut raw = vec![0x01];
    raw.extend(reply);
    raw.resize(64, 0);
    raw
}

fn reply(id: u16) -> Vec<u8> {
    padded(REPLIES.iter().find(|(i, _)| *i == id).unwrap().1)
}

#[test]
fn the_list_holds_only_distinct_reads_and_no_identifiers() {
    assert_eq!(READS.len(), 98);
    for (i, r) in READS.iter().enumerate() {
        assert!(r.query.starts_with(b"5800") && r.query.ends_with(b"\r"), "{r:?}");
        assert!(READS[..i].iter().all(|p| p.id < r.id && p.query != r.query), "{r:?}");
    }
    for (id, what) in [(28, "written by GI while loading"), (51, "EDID"), (238, "factory serial")] {
        assert!(by_id(id).is_none(), "{what}");
    }
}

#[test]
fn every_captured_reply_decodes() {
    assert_eq!(REPLIES.iter().map(|r| r.0).collect::<Vec<_>>(), READS.iter().map(|r| r.id).collect::<Vec<_>>());
    for r in READS {
        let raw = reply(r.id);
        let value = r.decode(&raw).unwrap_or_else(|| panic!("{} doesn't decode", r.name));
        assert_eq!(value == ShortValue::Refused, is_refusal(&raw), "{}", r.name);
        assert_eq!(r.decode(&raw[1..]), Some(value), "{} without the report ID", r.name);
    }
    let value = |id| by_id(id).unwrap().decode(&reply(id)).unwrap();
    assert_eq!(value(16), ShortValue::Number(100), "brightness");
    assert_eq!(value(65), ShortValue::Number(240), "refresh rate");
    assert_eq!(value(150), ShortValue::Number(12), "a digit above 9");
    assert_eq!(value(40), ShortValue::Bytes([96, 97, 100]), "RGB");
    assert_eq!(value(50), ShortValue::Mode(*b"00"), "picture mode");
    assert_eq!(value(3), ShortValue::Refused, "response time");
}

#[test]
fn a_malformed_or_foreign_reply_is_not_a_value() {
    let brightness = by_id(16).unwrap();
    for raw in [
        &b""[..],
        b"5b00410070\r",
        b"5b00400070",
        b"5b0040007\r",
        b"5b00400070\rx",
        b"5b004000 0\r",
        b"\x01\x015b00400070\r",
        b"5600+\r",
    ] {
        assert_eq!(brightness.decode(raw), None, "{}", raw.escape_ascii());
    }
}

#[test]
fn uart_version_needs_the_v_and_two_digits() {
    assert_eq!(decode_uart_version(&padded(b"5b00150V20\r")), Some(20));
    for raw in [&b"5b00150020\r"[..], b"5b00150V2x\r", b"5b00140V20\r", b"6b00;30000\r"] {
        assert_eq!(decode_uart_version(raw), None, "{}", raw.escape_ascii());
    }
}
