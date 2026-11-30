//! v1 servos: frames checked byte for byte against the stock v1 program's traffic (docs/captures/v1-read-write.txt),
//! the Sensitivity / Soft Start encodings read from its code, and a full read-edit-write on the simulated v1 servo.

use axon_core::frame::from_hex;
use axon_core::v1::*;
use axon_core::{Generation, ProgrammerLink};

/// (time, 'W' or 'R', 64-byte frame) for every report-4 frame in the capture.
fn capture() -> Vec<(f64, char, Vec<u8>)> {
    let text = include_str!("../../../docs/captures/v1-read-write.txt");
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let t: f64 = it.next()?.parse().ok()?;
            let d = it.next()?.chars().next()?;
            let bytes = from_hex(it.next()?).ok()?;
            (bytes.first() == Some(&0x04)).then_some((t, d, bytes))
        })
        .collect()
}

fn first_write(cmd: u8, offset: u8) -> Vec<u8> {
    capture().into_iter().find(|(_, d, f)| *d == 'W' && f[1] == cmd && f[3] == offset).map(|(_, _, f)| f).expect("frame in capture")
}

fn first_reply(pred: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    capture().into_iter().find(|(_, d, f)| *d == 'R' && pred(f)).map(|(_, _, f)| f).expect("reply in capture")
}

fn captured_block() -> V1Block {
    V1Block::new(&from_hex(CAPTURED_BLOCK_HEX).unwrap()).unwrap()
}

// ---- frames against the capture -------------------------------------------------------------------------------

#[test]
fn request_frames_match_the_stock_v1_program() {
    assert_eq!(hello_frame().to_vec(), first_write(0x91, 0x00));
    assert_eq!(identity_frame().to_vec(), first_write(0x8A, 0x00));
    assert_eq!(read_frame(0x00, 0x3B).to_vec(), first_write(0xCD, 0x00));
    assert_eq!(read_frame(0x3B, 0x24).to_vec(), first_write(0xCD, 0x3B));
}

#[test]
fn write_frames_match_the_stock_v1_program() {
    let b = captured_block();
    // the first Write in the capture sends the block unchanged
    assert_eq!(write_frame(0x00, &b.bytes()[..0x3B]).unwrap().to_vec(), first_write(0xCB, 0x00));
    // the second chunk: the stock program leaves old buffer bytes after the 36 data bytes, so compare header + data
    assert_eq!(write_frame(0x3B, &b.bytes()[0x3B..]).unwrap()[..5 + 0x24], first_write(0xCB, 0x3B)[..5 + 0x24]);
}

#[test]
fn captured_replies_are_recognised_and_decoded() {
    assert!(is_hello_reply(&first_reply(|f| f[4] == 0x20)));
    let present = first_reply(|f| f[2] == 0 && f[3] == 1 && f[4] == 1);
    let absent = first_reply(|f| f[2] == 0xFA);
    assert!(is_identity_response(&present) && is_identity_response(&absent));
    assert_eq!(V1Identity { raw: [present[5], present[6], present[7], present[8]] }.version(), "03210108");

    let c1 = first_reply(|f| is_chunk_reply(f, 0x00, 0x3B));
    let c2 = first_reply(|f| is_chunk_reply(f, 0x3B, 0x24));
    let mut data = c1[5..5 + 0x3B].to_vec();
    data.extend_from_slice(&c2[5..5 + 0x24]);
    assert_eq!(V1Block::new(&data).unwrap(), captured_block());
    // a chunk reply is never taken for an identity reply, or the other way round
    assert!(!is_identity_response(&c1) && !is_chunk_reply(&present, 0x00, 0x3B));
}

#[test]
fn the_capture_shows_inversion_in_byte_0x25() {
    // Write with Inversion on: byte 0x25 0x81 -> 0x82, the byte and bit the stock program's code uses for Inversion
    let w = capture()
        .into_iter()
        .find(|(_, d, f)| *d == 'W' && f[1] == 0xCB && f[3] == 0 && f[5 + 0x25] == 0x82)
        .map(|(_, _, f)| f)
        .unwrap();
    let b = V1Block::new(&[&w[5..5 + 0x3B], &captured_block().bytes()[0x3B..]].concat()).unwrap();
    assert!(b.inversion() && !captured_block().inversion());
}

// ---- encodings read from the stock v1 program's code ------------------------------------------------------------

#[test]
fn sensitivity_is_the_high_nibble_of_byte_0x0c() {
    let expect = [(V1Sensitivity::UltraHigh, 0x10), (V1Sensitivity::High, 0x20), (V1Sensitivity::Medium, 0x30), (V1Sensitivity::Low, 0x40)];
    for (s, raw) in expect {
        assert_eq!(s.to_raw(), raw);
        assert_eq!(V1Sensitivity::from_raw(raw), s);
    }
    // the stock reading: n = byte >> 4, position = n - 1 when n > 1, else 0; the slider stops at Low
    assert_eq!(V1Sensitivity::from_raw(0x00), V1Sensitivity::UltraHigh);
    assert_eq!(V1Sensitivity::from_raw(0x2F), V1Sensitivity::High);
    assert_eq!(V1Sensitivity::from_raw(0x90), V1Sensitivity::Low);
    assert_eq!(captured_block().sensitivity(), V1Sensitivity::UltraHigh);
}

#[test]
fn soft_start_is_bit_0x10_of_byte_0x25_and_nothing_else_changes() {
    let b = captured_block();
    assert!(!b.soft_start());
    let mut on = b.clone();
    on.set_soft_start(true);
    assert!(on.soft_start());
    assert_eq!(on.bytes()[0x25], 0x91);
    for i in (0..BLOCK_SIZE).filter(|&i| i != 0x25) {
        assert_eq!(on.bytes()[i], b.bytes()[i], "byte 0x{i:02X} changed");
    }
    on.set_soft_start(false);
    assert_eq!(on, b);
}

#[test]
fn untouched_fields_keep_their_exact_bytes() {
    // a sensitivity byte the stock program would normalise (0x15 -> 0x10) must survive a Soft Start-only change
    let mut data = from_hex(CAPTURED_BLOCK_HEX).unwrap();
    data[0x0C] = 0x15;
    let b = V1Block::new(&data).unwrap();
    let base = V1Edits::from_block(&b);
    let mut e = base;
    e.soft_start = true;
    assert_eq!(e.changed(&base), 1);
    let out = e.apply(&b, &base);
    assert_eq!(out.bytes()[0x0C], 0x15);
    assert!(out.soft_start());
    assert_eq!(base.apply(&b, &base), b, "nothing changed: the block goes back as read");
}

// ---- client on the simulated v1 servo -----------------------------------------------------------------------------

#[test]
fn read_edit_write_on_the_simulated_v1_servo() {
    let mut c = V1Client::new(SimulatedV1Device::new());
    assert_eq!(c.link.generation(), Generation::V1);
    c.handshake().unwrap();
    assert_eq!(c.try_read_identity().unwrap().unwrap().version(), "03210108");
    let before = c.read_block().unwrap();
    assert_eq!(before, captured_block());

    let base = V1Edits::from_block(&before);
    let edits = V1Edits { sensitivity: V1Sensitivity::High, soft_start: true };
    c.write_block(&edits.apply(&before, &base)).unwrap();

    let after = c.read_block().unwrap();
    assert_eq!(after.sensitivity(), V1Sensitivity::High);
    assert!(after.soft_start());
    for i in (0..BLOCK_SIZE).filter(|&i| i != 0x0C && i != 0x25) {
        assert_eq!(after.bytes()[i], before.bytes()[i], "byte 0x{i:02X} changed");
    }
    assert_eq!(after.bytes()[0x0C], 0x20);
    assert_eq!(after.bytes()[0x25], 0x91);
    assert_eq!(c.link.write_count, 1);
}

#[test]
fn without_a_servo_identity_is_none_and_read_fails() {
    let mut dev = SimulatedV1Device::new();
    dev.servo_present = false;
    let mut c = V1Client::new(dev);
    assert_eq!(c.try_read_identity().unwrap(), None);
    assert!(c.read_block().is_err());
}

#[test]
fn requests_keep_a_gap_and_a_too_fast_request_breaks_the_link_like_on_real_hardware() {
    use std::time::Duration;
    // our client waits REQUEST_GAP before every request, so reads keep working round after round
    let mut c = V1Client::new(SimulatedV1Device::new());
    for _ in 0..3 {
        c.try_read_identity().unwrap().unwrap();
        c.read_block().unwrap();
    }
    assert!(!c.link.link_broken);
    assert!(REQUEST_GAP >= Duration::from_millis(40), "40 ms worked on real hardware; keep at least that");

    // a request straight after a reply (as the first app version did) breaks it until the servo is re-plugged
    let mut dev = SimulatedV1Device::new();
    let t = Duration::from_secs(1);
    dev.exchange(&read_frame(0x00, 0x3B), &|r| is_chunk_response(r, 0x00, 0x3B), t).unwrap();
    let refused = dev.exchange(&read_frame(0x3B, 0x24), &|r| is_chunk_response(r, 0x3B, 0x24), t).unwrap();
    assert_eq!((refused[1], refused[2]), (0x01, 0x02), "status 0x02, as seen on hardware");
    let mut c = V1Client::new(dev);
    let err = c.read_block().unwrap_err().to_string();
    assert!(err.contains("Unplug the servo and plug it back in"), "{err}");
    c.link.replug();
    c.read_block().unwrap();
}

#[test]
fn the_refusal_seen_on_hardware_is_recognised() {
    // probe on the real v1 programmer: the second read sent about 1 ms after the first reply
    let mut f = from_hex("0401023b2400000000000080ff003c00b9100000eb0affffff241c181419003c003c003c000000000000000000000000").unwrap();
    f.resize(64, 0);
    assert!(is_chunk_response(&f, 0x3B, 0x24) && !is_chunk_reply(&f, 0x3B, 0x24));
}
