// Copyright 2026 Wired Square Pty Ltd

use super::*;
use wslib_checksum::algorithms::crc16_modbus_checksum;

const TUNNEL_AND_MIRROR: &str = r#"
[meta]
name = "pack"
[meta.can]
default_interval = 100
[frame.can."0x1E0"]
length = 8
[frame.can."0x1E0".tunnel]
protocol = "modbus_rtu"
[frame.can."0x700"]
length = 8
[[frame.can."0x700".signals]]
name = "Level"
start_bit = 0
bit_length = 8
[frame.can."0x010"]
length = 8
mirror_of = "0x700"
"#;

const REGISTERS: &str = r#"
[meta]
name = "registers"
[frame.modbus.limits]
register_number = 19938
register_type = "input"
length = 2
[[frame.modbus.limits.signals]]
name = "Limit"
start_bit = 0
bit_length = 16
"#;

fn catalogue(toml: &str) -> Arc<Catalogue> {
    Arc::new(Catalogue::parse(toml).expect("catalogue parses"))
}

fn rtu(body: &[u8]) -> Vec<u8> {
    [body, &crc16_modbus_checksum(body).to_le_bytes()].concat()
}

fn request() -> Vec<u8> {
    rtu(&[0x01, 0x04, 0x4D, 0xE2, 0x00, 0x02])
}

fn reply() -> Vec<u8> {
    rtu(&[0x01, 0x04, 0x04, 0x01, 0xF4, 0x00, 0x00])
}

fn can(frame_id: u32, timestamp_us: u64, bytes: &[u8]) -> RawFrame<'_> {
    RawFrame { protocol: "can", bus: 0, frame_id, is_extended: false, is_rtr: false, timestamp_us, bytes }
}

fn serial(bytes: &[u8]) -> RawFrame<'_> {
    RawFrame { protocol: "serial", ..can(0, 0, bytes) }
}

fn names(outcome: &Outcome) -> Result<Vec<&str>, Unplaced> {
    outcome.as_ref().map(|d| d.signals.iter().map(|s| s.decoded.name.as_str()).collect()).map_err(|why| *why)
}

#[test]
fn every_frame_fed_has_its_outcome_in_order() {
    let (request, reply) = (request(), reply());
    let mut decoder = Decoder::new(catalogue(TUNNEL_AND_MIRROR));
    let outcomes = decoder.feed(&[
        can(0x1E0, 1_000, &request),
        can(0x1E0, 2_000, &reply[..8]),
        can(0x700, 2_500, &[7]),
        can(0x2A5, 2_600, &[7]),
        can(0x1E0, 4_000, &reply[8..]),
    ]);
    assert_eq!(names(&outcomes[1]), Err(Unplaced::TunnelPart));
    assert_eq!(names(&outcomes[2]), Ok(vec!["Level"]));
    assert_eq!(names(&outcomes[3]), Err(Unplaced::Unmatched));
    let messages: Vec<_> = outcomes.iter().map(|o| o.as_ref().map_or(0, |d| d.rtu.len())).collect();
    assert_eq!(messages, [1, 0, 0, 0, 1]);
    assert_eq!(outcomes[4].as_ref().unwrap().rtu[0].latency_us, Some(3_000));
}

#[test]
fn a_message_split_between_two_feeds_is_finished_by_the_second() {
    let reply = reply();
    let mut decoder = Decoder::new(catalogue(TUNNEL_AND_MIRROR));
    assert_eq!(names(&decoder.feed(&[can(0x1E0, 0, &reply[..8])])[0]), Err(Unplaced::TunnelPart));
    assert!(decoder.feed(&[can(0x1E0, 1, &reply[8..])])[0].is_ok());
}

#[test]
fn a_gap_drops_a_half_built_message_and_an_unanswered_request_but_no_mirror_verdict() {
    let (request, reply) = (request(), reply());
    let mut decoder = Decoder::new(catalogue(TUNNEL_AND_MIRROR));
    decoder.feed(&[
        can(0x1E0, 0, &request),
        can(0x700, 0, &[7]),
        can(0x010, 0, &[7]),
        can(0x1E0, 1, &reply[..8]),
    ]);
    decoder.gap();
    let outcomes = decoder.feed(&[can(0x1E0, 2, &reply[8..]), can(0x010, 3, &[7]), can(0x1E0, 4, &reply[..8]), can(0x1E0, 5, &reply[8..])]);
    assert_eq!(names(&outcomes[0]), Err(Unplaced::TunnelPart));
    assert_eq!(outcomes[1].as_ref().unwrap().mirror.as_ref().unwrap().is_valid, Some(true));
    assert_eq!(outcomes[3].as_ref().unwrap().rtu[0].latency_us, None);
}

#[test]
fn a_reset_forgets_the_mirror_verdicts_too() {
    let mut decoder = Decoder::new(catalogue(TUNNEL_AND_MIRROR));
    let verdict = |outcomes: &[Outcome]| outcomes.last().unwrap().as_ref().unwrap().mirror.as_ref().unwrap().is_valid;
    assert_eq!(verdict(&decoder.feed(&[can(0x700, 0, &[7]), can(0x010, 0, &[7])])), Some(true));
    decoder.reset();
    assert_eq!(verdict(&decoder.feed(&[can(0x010, 1, &[7])])), None);
}

#[test]
fn replacing_the_catalogue_drops_every_state_it_left() {
    let reply = reply();
    let mut decoder = Decoder::new(catalogue(TUNNEL_AND_MIRROR));
    decoder.feed(&[can(0x700, 0, &[7]), can(0x010, 0, &[7]), can(0x1E0, 0, &reply[..8])]);

    decoder.replace(catalogue(&TUNNEL_AND_MIRROR.replace("Level", "Renamed")));
    let outcomes = decoder.feed(&[can(0x1E0, 1, &reply[8..]), can(0x010, 1, &[7])]);
    assert_eq!(names(&outcomes[0]), Err(Unplaced::TunnelPart));
    assert_eq!(names(&outcomes[1]), Ok(vec!["Renamed"]));
    assert_eq!(outcomes[1].as_ref().unwrap().mirror.as_ref().unwrap().is_valid, None);
}

#[test]
fn a_lines_framing_outlives_its_catalogue_and_is_read_by_a_bus_first_message() {
    let vendor = rtu(&[0x01, 0x65, 0x03, 0x00]);
    let declared = || Some(RtuSettings { vendor_functions: vec![0x65], ..Default::default() });
    let mut decoder = Decoder::new(catalogue(REGISTERS));
    assert!(decoder.feed(&[serial(&vendor)])[0].is_err());
    decoder.set_serial_framing(declared());
    assert!(decoder.feed(&[serial(&vendor)])[0].is_err(), "the bus is read as it began");
    decoder.gap();
    assert!(decoder.feed(&[serial(&vendor)])[0].is_ok());

    decoder.replace(catalogue(REGISTERS));
    assert!(decoder.feed(&[serial(&vendor)])[0].is_ok());
}

#[test]
fn a_limit_skips_over_feeds_and_keeps_each_ones_newest() {
    let request = request();
    let frames: Vec<_> = (0..4).map(|t| can(0x1E0, t, &request)).collect();
    let mut decoder = Decoder::new(catalogue(TUNNEL_AND_MIRROR));
    assert_eq!(decoder.count_messages(&frames), 4);
    let mut limit = MessageLimit { skip: 5, keep: 2 };
    let mut decoded = || decoder.feed_limited(&frames, &mut limit).iter().map(Result::is_ok).collect::<Vec<_>>();
    assert_eq!(decoded(), [false; 4]);
    assert_eq!(decoded(), [false, false, true, true]);
    assert_eq!(decoded(), [false, false, true, true]);
    limit.keep = 0;
    assert!(decoder.feed_limited(&frames, &mut limit).iter().all(Result::is_err));
}
