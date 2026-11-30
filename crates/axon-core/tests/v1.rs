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
    let base = V1Settings::from_block(&b);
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

    let base = V1Settings::from_block(&before);
    let mut edits = base;
    edits.sensitivity = V1Sensitivity::High;
    edits.soft_start = true;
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

// ---- every v1 setting (decoding / encoding read from the stock v1 program's code) --------------------------------

/// The block the stock program wrote in the capture whose first chunk has `byte(at) == value` (second chunk as read).
fn captured_write_with(at: usize, value: u8) -> V1Block {
    let w = capture()
        .into_iter()
        .find(|(_, d, f)| *d == 'W' && f[1] == 0xCB && f[3] == 0 && f[5 + at] == value)
        .map(|(_, _, f)| f)
        .expect("write in capture");
    V1Block::new(&[&w[5..5 + 0x3B], &captured_block().bytes()[0x3B..]].concat()).unwrap()
}

#[test]
fn the_captured_servo_decodes_to_plausible_settings() {
    let s = V1Settings::from_block(&captured_block());
    assert_eq!(s.sensitivity, V1Sensitivity::UltraHigh);
    assert!(!s.soft_start && !s.inversion);
    assert_eq!(s.range, 250);
    assert_eq!(s.neutral, 0);
    assert_eq!(s.max_power, 255);
    assert_eq!(s.damping, 80);
    assert_eq!(s.lose_ppm, V1LosePpm::Release);
    assert_eq!(s.signal, V1Signal::Standard(V1PpmRange::Wide));
    assert!(s.overload);
    let l = s.levels;
    assert!((l[0].power_pct - 58.82).abs() < 0.01 && (l[0].time_s - 5.1).abs() < 0.001);
    assert!((l[1].power_pct - 47.06).abs() < 0.01 && (l[1].time_s - 8.16).abs() < 0.001);
    assert!((l[2].power_pct - 31.37).abs() < 0.01 && (l[2].time_s - 10.2).abs() < 0.001);
}

#[test]
fn inversion_encodes_exactly_like_the_stock_programs_captured_write() {
    let b = captured_block();
    let base = V1Settings::from_block(&b);
    let mut s = base;
    s.inversion = true;
    // the stock program sets bit 0x02 and flips bit 0x01: 0x81 -> 0x82
    assert_eq!(s.apply(&b, &base), captured_write_with(0x25, 0x82));
    assert_eq!(s.changed(&base), 1);
    // and back
    let on = s.apply(&b, &base);
    let back = { let mut x = V1Settings::from_block(&on); x.inversion = false; x };
    assert_eq!(back.apply(&on, &V1Settings::from_block(&on)), b);
}

#[test]
fn damping_encodes_exactly_like_the_stock_programs_captured_write() {
    let b = captured_block();
    let base = V1Settings::from_block(&b);
    let mut s = base;
    s.damping = 185; // 0x00B9: bytes 0x0B, 0x28, 0x2A, 0x2C went 0x50 -> 0xB9 in the capture
    assert_eq!(s.apply(&b, &base), captured_write_with(0x0B, 0xB9));
    assert_eq!(V1Settings::from_block(&s.apply(&b, &base)).damping, 185);
}

#[test]
fn range_neutral_and_max_power_use_the_stock_bytes() {
    let b = captured_block();
    let base = V1Settings::from_block(&b);
    let mut s = base;
    s.range = 120;
    s.neutral = -10;
    s.max_power = 200;
    let out = s.apply(&b, &base);
    let o = out.bytes();
    assert_eq!((o[4], o[5]), (120, 120));
    assert_eq!(o[6], 0x80 - 10);
    assert_eq!((o[0x11], o[0x12], o[0x13], o[0x0F]), (200, 200, 200, 180));
    let back = V1Settings::from_block(&out);
    assert_eq!((back.range, back.neutral, back.max_power), (120, -10, 200));
    let touched = [4, 5, 6, 0x0F, 0x11, 0x12, 0x13];
    for i in (0..BLOCK_SIZE).filter(|i| !touched.contains(i)) {
        assert_eq!(o[i], b.bytes()[i], "byte 0x{i:02X} changed");
    }
}

#[test]
fn lose_ppm_and_signal_mode_bits() {
    let b = captured_block();
    let base = V1Settings::from_block(&b);
    for (l, bits) in [(V1LosePpm::Release, 0x00), (V1LosePpm::KeepPosition, 0x40), (V1LosePpm::GoNeutral, 0x60)] {
        let mut s = base;
        s.lose_ppm = l;
        let out = s.apply(&b, &base);
        assert_eq!(out.bytes()[0x25] & 0x60, bits);
        assert_eq!(V1Settings::from_block(&out).lose_ppm, l);
    }
    let cases = [
        (V1Signal::NarrowBand, 0x08, [0x19, 0x1F, 0x0A, 0xC4]),
        (V1Signal::SanwaSsr, 0x04, [0x0B, 0x3E, 0x03, 0x1C]),
        (V1Signal::Standard(V1PpmRange::Medium), 0x00, [0x32, 0x3E, 0x15, 0x88]),
        (V1Signal::Standard(V1PpmRange::Narrow), 0x00, [0x2D, 0x75, 0x1A, 0x51]),
    ];
    for (sig, bits, timing) in cases {
        let mut s = base;
        s.signal = sig;
        let out = s.apply(&b, &base);
        assert_eq!(out.bytes()[0x25] & 0x0C, bits);
        assert_eq!(out.bytes()[0..4], timing);
        assert_eq!(V1Settings::from_block(&out).signal, sig);
    }
}

#[test]
fn overload_levels_round_trip_every_byte_and_only_changed_levels_are_written() {
    // decoding then re-encoding gives the same byte, for every possible byte of a level (power and time)
    for v in 0..=255u8 {
        let mut data = from_hex(CAPTURED_BLOCK_HEX).unwrap();
        data[0x35] = v;
        data[0x36] = v;
        let blk = V1Block::new(&data).unwrap();
        let read = V1Settings::from_block(&blk);
        let mut forced = read;
        forced.levels[0].power_pct += 0.0001; // differs from baseline, so it is re-encoded
        forced.levels[0].time_s += 0.0001;
        let out = forced.apply(&blk, &read);
        let p_expected = if (v as f32 * 100.0 / 255.0) < 29.0 { (29.0f64 * 255.0 / 100.0).round_ties_even() as u8 } else { v };
        let t_expected = if (v as f32 * 0.102) > 10.5 { (10.5f64 * 9.803_921_568_627_452).round_ties_even() as u8 } else { v };
        assert_eq!((out.bytes()[0x35], out.bytes()[0x36]), (p_expected, t_expected), "byte {v}");
    }
    let b = captured_block();
    let base = V1Settings::from_block(&b);
    assert_eq!(base.apply(&b, &base), b, "nothing changed: the block goes back as read");
    let mut s = base;
    s.levels[1] = V1OverloadLevel { power_pct: 50.0, time_s: 4.0 };
    let out = s.apply(&b, &base);
    assert_eq!((out.bytes()[0x37], out.bytes()[0x38]), (128, 39)); // round(127.5) = 128 (ties to even), round(39.2) = 39
    assert_eq!(out.bytes()[0x35..0x37], b.bytes()[0x35..0x37]);
    assert_eq!(out.bytes()[0x39..0x3B], b.bytes()[0x39..0x3B]);
    // turning protection off clears bit 0x80 only; the levels stay as they were
    let mut off = base;
    off.overload = false;
    let o = off.apply(&b, &base);
    assert_eq!(o.bytes()[0x25], 0x01);
    assert_eq!(o.bytes()[0x35..0x3B], b.bytes()[0x35..0x3B]);
}

// ---- AGFRC servos through the v1 programmer (layout read from the AGF program's code, data from a real servo) ------

#[test]
fn identities_pick_the_servo_kind() {
    assert_eq!(V1Identity { raw: [0x03, 0x21, 0x01, 0x08] }.kind(), V1Kind::Axon);
    assert_eq!(V1Identity { raw: [0x33, 0x32, 0x01, 0x02] }.kind(), V1Kind::Agfrc);
    assert_eq!(V1Identity { raw: [0x04, 0x02, 0x01, 0x08] }.kind(), V1Kind::AxonCr);
    assert_eq!(V1Identity { raw: [0x05, 0x00, 0x01, 0x00] }.kind(), V1Kind::Other(0x05));
}

#[test]
fn the_probed_agfrc_block_decodes_like_the_agf_program_shows_it() {
    use axon_core::{EditableSettings, LoseSignal, SignalType};
    let b = AgfBlock::new(&from_hex(PROBED_AGF_BLOCK_HEX).unwrap()).unwrap();
    assert_eq!(b.sensitivity(), 28);
    assert_eq!(b.name(), "A50BHLW");
    let s = EditableSettings::from_block(&b.as_v2());
    assert_eq!(s.soft_start, Some(8));
    assert_eq!(s.damping, 140.0);
    assert!((s.pwm_power - 94.1).abs() < 0.1, "{}", s.pwm_power);
    assert_eq!((s.left_range, s.right_range), (130.0, 130.0));
    assert_eq!(s.neutral, 0.0);
    assert_eq!(s.signal_type, Some(SignalType::Standard));
    assert!(s.inversion);
    assert_eq!(s.lose_signal, Some(LoseSignal::GoNeutral));
    assert_eq!(s.over_load_seconds, [4.0, 8.0, 12.0]);
}

#[test]
fn an_agfrc_servo_is_read_in_one_43_byte_request() {
    let mut c = V1Client::new(SimulatedV1Device::agfrc());
    c.handshake().unwrap();
    let id = c.try_read_identity().unwrap().unwrap();
    assert_eq!(id.kind(), V1Kind::Agfrc);
    let b = c.read_agf_block().unwrap();
    assert_eq!(b.bytes()[..], from_hex(PROBED_AGF_BLOCK_HEX).unwrap()[..]);
    assert_eq!(c.link.frames_seen.last().unwrap()[..5], [0x04, 0xCD, 0x00, 0x00, 0x2B]);
    // the Axon v1 read asks for 59 bytes: refused with status 0x04, as on the real servo
    let err = c.read_block().unwrap_err().to_string();
    assert!(err.contains("0x04"), "{err}");
}

#[test]
fn agfrc_edits_change_only_their_bytes() {
    use axon_core::{LoseSignal, SignalType};
    let b = AgfBlock::new(&from_hex(PROBED_AGF_BLOCK_HEX).unwrap()).unwrap();
    let base = AgfSettings::from_block(&b);
    assert_eq!(base.apply(&b, &base), b, "nothing changed: the block goes back as read");

    let mut s = base.clone();
    s.sensitivity = 50;
    s.common.soft_start = Some(3);
    let out = s.apply(&b, &base);
    assert_eq!(out.bytes()[0x02], 50);
    assert_eq!(out.bytes()[0x0A], 3);
    for i in (0..AGF_BLOCK_SIZE).filter(|&i| i != 0x02 && i != 0x0A) {
        assert_eq!(out.bytes()[i], b.bytes()[i], "byte 0x{i:02X} changed");
    }
    assert_eq!(s.changed(&base), 2);

    // the encodings the AGF program's write routine uses (0x40ad80)
    let mut s = base.clone();
    s.common.soft_start = Some(11);
    s.common.left_range = 120.0;
    s.common.right_range = 110.0;
    s.common.neutral = -5.0;
    s.common.damping = 150.0;
    s.common.signal_type = Some(SignalType::SanwaSr);
    s.common.lose_signal = Some(LoseSignal::KeepPosition);
    s.common.inversion = false;
    let o = s.apply(&b, &base);
    let o = o.bytes();
    assert_eq!(o[0x0A], 0xFF, "level 11");
    assert_eq!((o[0x09], o[0x08]), (120, 110), "left / right");
    assert_eq!((o[0x16], o[0x17]), (0xFB, 0xFF), "neutral -5, little-endian");
    assert_eq!(o[0x01], 150);
    assert_eq!(o[0x12], 0xDC, "SANWA SR");
    assert_eq!(o[0x14] & 0x91, 0x80, "SANWA SR bit 0x80, FUTABA SR bit clear, inversion off");
    assert_eq!(o[0x14] & 0x48, 0x40, "Keep Position");
    for i in [0x00, 0x18, 0x19] {
        assert_eq!(o[i], b.bytes()[i], "byte 0x{i:02X} is never touched");
    }
    let mut over = base.clone();
    over.sensitivity = 200;
    assert_eq!(over.apply(&b, &base).bytes()[0x02], 100, "clamped to the AGF window's 5..=100");
}

/// (time, 'W' or 'R', frame) from the AGF program's capture.
fn agf_capture() -> Vec<(f64, char, Vec<u8>)> {
    include_str!("../../../docs/captures/agfrc-read-write.txt")
        .lines()
        .filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty())
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let t: f64 = it.next()?.parse().ok()?;
            let d = it.next()?.chars().next()?;
            Some((t, d, from_hex(it.next()?).ok()?))
        })
        .collect()
}

#[test]
fn agfrc_writes_match_the_agf_programs_captured_frames() {
    let cap = agf_capture();
    let writes: Vec<&Vec<u8>> = cap.iter().filter(|(_, d, f)| *d == 'W' && f[1] == 0xCB).map(|(_, _, f)| f).collect();
    assert_eq!(writes.len(), 2);
    let b = AgfBlock::new(&from_hex(PROBED_AGF_BLOCK_HEX).unwrap()).unwrap();
    let base = AgfSettings::from_block(&b);
    // Write without changes, then Write with Soft Start Level 1 (byte 0x0A 0x08 -> 0x01)
    let mut level1 = base.clone();
    level1.common.soft_start = Some(1);
    for (w, s) in [(writes[0], &base), (writes[1], &level1)] {
        let ours = write_frame(0x00, &s.apply(&b, &base).bytes()[..AGF_WRITE_SIZE]).unwrap();
        assert_eq!(ours[..5 + AGF_WRITE_SIZE], w[..5 + AGF_WRITE_SIZE]);
    }
    // its echo: status 0 and the same 24 bytes
    let echo = cap.iter().find(|(_, d, f)| *d == 'R' && f[1] == 0x01 && f[4] == 0x18).map(|(_, _, f)| f).unwrap();
    assert!(is_chunk_reply(echo, 0x00, 0x18));
}

#[test]
fn an_agfrc_write_is_24_bytes_echoed_and_read_back() {
    let mut c = V1Client::new(SimulatedV1Device::agfrc());
    c.handshake().unwrap();
    c.try_read_identity().unwrap().unwrap();
    let b = c.read_agf_block().unwrap();
    let base = AgfSettings::from_block(&b);
    let mut s = base.clone();
    s.sensitivity = 60;
    s.common.soft_start = Some(5);
    let new = s.apply(&b, &base);
    c.write_agf_block(&new).unwrap();
    let write = c.link.frames_seen.iter().find(|f| f[1] == 0xCB).unwrap();
    assert_eq!(write[..5], [0x04, 0xCB, 0x00, 0x00, 0x18]);
    assert_eq!(write[5..5 + AGF_WRITE_SIZE], new.bytes()[..AGF_WRITE_SIZE]);
    let now = c.link.agf_block().unwrap();
    assert_eq!(now.bytes()[..AGF_WRITE_SIZE], new.bytes()[..AGF_WRITE_SIZE]);
    assert_eq!(now.bytes()[0x19], b.bytes()[0x19] + 1, "the servo counts the write");
    assert_eq!(c.link.frames_seen.last().unwrap()[1], 0xCD, "the write is followed by a read-back");
}

#[test]
fn every_agfrc_setting_lives_in_the_24_written_bytes() {
    use axon_core::{LoseSignal, SignalType};
    let b = AgfBlock::new(&from_hex(PROBED_AGF_BLOCK_HEX).unwrap()).unwrap();
    let base = AgfSettings::from_block(&b);
    let mut s = base.clone();
    s.sensitivity = 45;
    s.common.damping = 90.0;
    s.common.pwm_power = 50.0;
    s.common.inversion = false;
    s.common.soft_start = Some(11);
    s.common.signal_type = Some(SignalType::FutabaUr);
    s.common.lose_signal = Some(LoseSignal::Release);
    s.common.left_range = 100.0;
    s.common.right_range = 90.0;
    s.common.neutral = 7.0;
    s.common.over_load_percent = [50.0, 40.0, 30.0];
    s.common.over_load_seconds = [2.0, 3.0, 4.0];
    let out = s.apply(&b, &base);
    assert_eq!(out.bytes()[AGF_WRITE_SIZE..], b.bytes()[AGF_WRITE_SIZE..], "nothing past byte 0x17 changes");
}

// ---- the v1 servo wire (docs/captures/servo-wire-v1.txt: edges decoded at 9600 baud) -----------------------------

fn wire_frames() -> Vec<Vec<u8>> {
    include_str!("../../../docs/captures/servo-wire-v1.txt")
        .lines()
        .filter(|l| !l.trim_start().starts_with('#') && !l.trim().is_empty())
        .map(|l| from_hex(l.split_whitespace().nth(2).unwrap()).unwrap())
        .collect()
}

fn checksum_ok(f: &[u8]) -> bool {
    // FF FF <id> <len> <body...> <chk>: chk = NOT(id + len + body), len counts the body and the checksum
    let (id, len) = (f[2], f[3] as usize);
    f.len() == 4 + len && !(id.wrapping_add(f[3]).wrapping_add(f[4..f.len() - 1].iter().fold(0u8, |a, &b| a.wrapping_add(b)))) == f[f.len() - 1]
}

#[test]
fn the_v1_wire_capture_is_well_formed_and_the_write_changes_only_sensitivity() {
    let frames = wire_frames();
    assert!(frames.iter().all(|f| f[..2] == [0xFF, 0xFF] && f[2] == 0x01 && checksum_ok(f)), "every frame has a valid checksum");

    // a read: chunk 1 (len 0x3D, 59 bytes after the status) + chunk 2 (len 0x26, 36 bytes)
    let r1 = frames.iter().find(|f| f[3] == 0x3D && f[4] == 0x00).unwrap();
    let r2 = frames.iter().find(|f| f[3] == 0x26 && f[4] == 0x00).unwrap();
    let read = V1Block::new(&[&r1[5..5 + 0x3B], &r2[5..5 + 0x24]].concat()).unwrap();
    assert_eq!(read.sensitivity(), V1Sensitivity::Low, "the servo read Low (0x40) before the write");

    // the write: chunk 1 (cmd CB, offset 00, 59 bytes) + chunk 2 (cmd CB, offset 3B, 36 bytes), no reply frame
    let w1 = frames.iter().find(|f| f[4] == 0xCB && f[5] == 0x00).unwrap();
    let w2 = frames.iter().find(|f| f[4] == 0xCB && f[5] == 0x3B).unwrap();
    assert_eq!((w1[3], w2[3]), (0x3E, 0x27), "length = cmd + offset + data + checksum");
    let written = V1Block::new(&[&w1[6..6 + 0x3B], &w2[6..6 + 0x24]].concat()).unwrap();
    assert_eq!(written.sensitivity(), V1Sensitivity::UltraHigh);
    let changed: Vec<usize> = (0..BLOCK_SIZE).filter(|&i| written.bytes()[i] != read.bytes()[i]).collect();
    assert_eq!(changed, vec![SENSITIVITY_ADDR], "only the Sensitivity byte differs from what was read");

    // and our own write frames carry the same data and the same layout, apart from the HID header
    let ours = write_frame(0x00, &written.bytes()[..0x3B]).unwrap();
    assert_eq!(ours[5..5 + 0x3B], w1[6..6 + 0x3B]);
}

#[test]
fn the_model_name_of_the_captured_servo_is_read_from_the_block() {
    // docs: "SA81BHMW" at 0x40 on the captured servo; the firmware files for it start with `@0801SA81BHMW`
    let dev = SimulatedV1Device::new();
    assert_eq!(dev.block().model(), "SA81BHMW");
}

#[test]
fn the_model_name_drops_the_star_padding_of_a_mini() {
    // reported by the app on a real Mini: the block holds `SA33****`, the firmware files say `SA33`
    let mut raw = *SimulatedV1Device::new().block().bytes();
    raw[0x40..].fill(0);
    raw[0x40..0x48].copy_from_slice(b"SA33****");
    assert_eq!(V1Block::new(&raw).unwrap().model(), "SA33");
}

#[test]
fn the_v1_firmware_text_is_v_and_three_identity_bytes() {
    // identity 03 21 01 08 (the captured Max servo) and 03 02 01 08 (a Mini after the update capture): the stock v1 program prints
    // "V%.2X%.2X%.2X" of the bytes after the kind byte
    assert_eq!(V1Identity { raw: [0x03, 0x21, 0x01, 0x08] }.firmware(), "V210108");
    assert_eq!(V1Identity { raw: [0x03, 0x02, 0x01, 0x08] }.firmware(), "V020108");
    assert_eq!(V1Identity { raw: [0x33, 0x32, 0x01, 0x02] }.firmware(), "V320102");
}

#[test]
fn a_cr_mode_mini_block_is_read_like_any_other_axon_block() {
    // read by the app from a real Mini after flashing Axon_Mini_CR_Mode.sfw (identity 04 02 01 08)
    let hex = "3bd00bf624210003000a00bafa0000dc0cdcdcdc050505050a002d002d002d000000000001a30001c201c201c20000001e08160000a01e805040782420000000534133332a2a2a2a0000000000000000000000000000000000000000000000";
    let raw = from_hex(hex).unwrap();
    let block = V1Block::new(&raw).unwrap();
    assert_eq!(block.model(), "SA33");
    let id = V1Identity { raw: [0x04, 0x02, 0x01, 0x08] };
    assert_eq!(id.kind(), V1Kind::AxonCr);
    assert_eq!(id.firmware(), "V020108");
    let s = V1Settings::from_block(&block);
    // writing back an unchanged window changes nothing in the block
    let again = s.apply(&block, &s);
    assert_eq!(again.bytes(), block.bytes());
}

#[test]
fn a_cr_servo_writes_only_the_bytes_the_stock_cr_tab_writes() {
    use axon_core::v1::V1CrSettings;
    let hex = "3bd00bf624210003000a00bafa0000dc0cdcdcdc050505050a002d002d002d000000000001a30001c201c201c20000001e08160000a01e805040782420000000534133332a2a2a2a0000000000000000000000000000000000000000000000";
    let raw = from_hex(hex).unwrap();
    let block = V1Block::new(&raw).unwrap();
    let base = V1CrSettings::from_block(&block);
    assert_eq!((base.max_power, base.ptl, base.inversion), (220, 30, true)); // what the stock window showed: 86.3 %, 3.0 s, on
    assert_eq!(base.ptl_seconds(), 3.0);
    let mut s = base;
    s.max_power = 200;
    s.ptl = 45;
    s.inversion = false;
    let out = s.apply(&block, &base);
    let diff: Vec<usize> = (0..raw.len()).filter(|&i| out.bytes()[i] != raw[i]).collect();
    assert_eq!(diff, vec![0x12, 0x25, 0x36], "power, the flags byte (inversion) and ProPTL only");
    assert_eq!((out.bytes()[0x12], out.bytes()[0x36]), (200, 45));
    assert_eq!(V1CrSettings::from_block(&out), s);
    assert_eq!(s.changed(&base), 3);
    assert_eq!(base.apply(&block, &base).bytes(), block.bytes(), "nothing changed, nothing written");
}
