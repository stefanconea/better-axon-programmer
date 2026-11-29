use axon_core::frame::{self, build, cmd, from_hex, hex};
use axon_core::pulse;
use axon_core::sim::SimulatedDevice;
use axon_core::telemetry::{ControlSource, Telemetry};
use axon_core::{Client, Sensitivity};

fn pad(hexs: &str) -> Vec<u8> {
    let mut v = from_hex(hexs).unwrap();
    v.resize(64, 0);
    v
}

// ---- frames ------------------------------------------------------------------------------------------

#[test]
fn read_block_matches_the_captured_request() {
    let f = build(cmd::READ_BLOCK, 0, 0x3B, &[]).unwrap();
    assert_eq!(f.len(), 64);
    assert_eq!(&f[..5], &[0x04, 0xCD, 0x00, 0x00, 0x3B]);
    assert!(f[5..].iter().all(|&b| b == 0));
}

#[test]
fn identity_matches_the_captured_request() {
    assert_eq!(&build(cmd::IDENTITY, 0, 4, &[]).unwrap()[..5], &[0x04, 0x8A, 0x00, 0x00, 0x04]);
}

#[test]
fn too_much_data_is_rejected() {
    assert!(build(cmd::WRITE_BLOCK, 0, 60, &[0u8; 60]).is_err());
}

#[test]
fn telemetry_replies_are_recognised_and_skipped() {
    let t = pad("04 01 00 00 af 05 d6");
    assert!(frame::is_telemetry(&t));
    assert!(!frame::is_block_reply(&t, 0x3B));
}

#[test]
fn block_reply_header_is_matched_by_count() {
    let r = pad("04 01 00 00 3b");
    assert!(frame::is_block_reply(&r, 0x3B));
    assert!(!frame::is_block_reply(&r, 0x2C));
}

#[test]
fn identity_replies_are_classified_by_status_byte() {
    let ok = pad("04 01 22 22 8a 34 11 22 08"); // servo answered (captured)
    let none = pad("04 fa 00 22 8a 00 00 00 00"); // no servo attached (captured)
    assert!(frame::is_identity_response(&ok) && frame::is_identity_reply(&ok));
    assert!(frame::is_identity_response(&none) && !frame::is_identity_reply(&none));
}

#[test]
fn hello_and_init_frames_and_replies_match_the_stock_program() {
    assert_eq!(hex(&build(cmd::HELLO, 0, 0, &[]).unwrap()[..4]), "04910000");
    assert_eq!(hex(&build(cmd::INIT, 1, 0, &[]).unwrap()[..4]), "04b00001");
    let hello = pad("04 01 00 00 00 22 00 de 02 b4");
    let init = pad("04 01 00 00 b0");
    assert!(frame::is_hello_reply(&hello) && !frame::is_hello_reply(&init));
    assert!(frame::is_init_reply(&init) && !frame::is_init_reply(&hello));
}

// ---- pulse -------------------------------------------------------------------------------------------

#[test]
fn pulse_frames_match_the_frames_captured_from_the_stock_program() {
    for (us, head) in [
        (500, "04ab00000001f4"),
        (900, "04ab0000000384"),
        (1500, "04ab00000005dc"),
        (2100, "04ab0000000834"),
        (2500, "04ab00000009c4"),
        (2313, "04ab0000000909"), // seen while dragging the stock slider
    ] {
        let f = build(cmd::SET_PULSE, 0, 0, &pulse::to_payload(us)).unwrap();
        assert_eq!(hex(&f[..7]), head, "pulse {us}");
        assert!(f[7..].iter().all(|&b| b == 0));
    }
}

#[test]
fn pulse_is_clamped_to_the_stock_range() {
    for (input, expected) in [(0, 500), (499, 500), (1500, 1500), (2501, 2500), (65535, 2500), (-10, 500)] {
        assert_eq!(pulse::clamp(input), expected);
        assert_eq!(u16::from_be_bytes(pulse::to_payload(input)), expected);
    }
}

#[test]
fn pulse_reply_is_recognised_by_value() {
    let r = pad("04 01 00 ff 00 03 84");
    assert!(frame::is_pulse_reply(&r, 900));
    assert!(!frame::is_pulse_reply(&r, 901));
}

#[test]
fn setup_and_pulse_off_frames_match_the_stock_frames() {
    assert_eq!(hex(&pulse::setup_frame()[..15]), "04ac000bb805dc09c401f405dc0bb8");
    assert_eq!(hex(&pulse::pulse_off_frame()[..15]), "04ac000000000009c401f405dc0bb8");
    assert!(frame::is_pulse_setup_reply(&pad("04 01 00 0b b8 05 dc 09 c4")));
    assert!(!frame::is_pulse_setup_reply(&[0u8; 64]));
    assert!(pulse::is_pulse_off_reply(&pad("04 01 00 00 00 00 00 09 c4 01 f4")));
}

// ---- telemetry ---------------------------------------------------------------------------------------

#[test]
fn captured_frames_decode_pulse_and_control_source() {
    // idle joystick, laptop after the setup frame, laptop after a 2464 us position frame
    for (h, pulse, source) in [
        ("04 01 00 00 af 05 cc 04 1f 03 e4 01 e4 00 21 02 03 07 a0", 1484, ControlSource::Joystick),
        ("04 01 00 00 af 05 dc 04 1f 03 e8 01 ba 00 0f 01 03 07 a0", 1500, ControlSource::Laptop),
        ("04 01 00 00 af 09 a0 04 1f 03 e8 01 be 00 1e 01 03 07 a1", 2464, ControlSource::Laptop),
    ] {
        let t = Telemetry::parse(&pad(h)).unwrap();
        assert_eq!((t.output_pulse_us, t.source), (pulse, source));
    }
}

#[test]
fn non_telemetry_frames_are_rejected() {
    assert!(Telemetry::parse(&pad("04 01 22 22 8a 34 11 22 08")).is_none());
}

// ---- client against the simulated device -------------------------------------------------------------

fn client() -> Client<SimulatedDevice> {
    Client::new(SimulatedDevice::new())
}

#[test]
fn handshake_then_identity_and_settings() {
    let mut c = client();
    c.handshake().unwrap();
    let id = c.read_identity().unwrap();
    assert_eq!(id.firmware(), "AISV112208");
    let b = c.read_block().unwrap();
    assert_eq!(b.model(), "MAXMK2");
    assert_eq!(b.sensitivity(), Some(Sensitivity::UltraHigh));
}

#[test]
fn read_modify_write_read_round_trips_and_counts_flash_writes() {
    let mut c = client();
    let mut b = c.read_block().unwrap();
    b.set_sensitivity(Sensitivity::Low);
    c.write_block(&b).unwrap();
    let again = c.read_block().unwrap();
    assert_eq!(again.sensitivity(), Some(Sensitivity::Low));
    assert_eq!(c.link.write_count, 1);
    assert_eq!(again.model(), "MAXMK2"); // read-only area untouched
}

#[test]
fn hot_plug_no_servo_then_servo() {
    let mut c = client();
    c.link.servo_present = false;
    assert_eq!(c.try_read_identity().unwrap(), None);
    assert!(c.read_identity().is_err());
    assert!(c.read_block().is_err());
    c.link.servo_present = true;
    assert_eq!(c.try_read_identity().unwrap().unwrap().firmware(), "AISV112208");
}

#[test]
fn joystick_takeover_flow() {
    let mut c = client();
    assert_eq!(c.read_telemetry().unwrap().unwrap().source, ControlSource::Joystick);
    c.take_control().unwrap();
    let t = c.read_telemetry().unwrap().unwrap();
    assert_eq!((t.source, t.output_pulse_us), (ControlSource::Laptop, 1500));
    assert_eq!(c.set_pulse(2000).unwrap(), 2000);
    assert_eq!(c.read_telemetry().unwrap().unwrap().output_pulse_us, 2000);
    c.link.press_joystick(); // the user presses the programmer's joystick
    assert_eq!(c.read_telemetry().unwrap().unwrap().source, ControlSource::Joystick);
}

#[test]
fn set_pulse_retakes_control_and_clamps() {
    let mut c = client();
    assert_eq!(c.set_pulse(9999).unwrap(), 2500);
    assert_eq!(c.read_telemetry().unwrap().unwrap().source, ControlSource::Laptop);
    c.link.press_joystick();
    assert_eq!(c.set_pulse(1200).unwrap(), 1200);
    assert_eq!(c.read_telemetry().unwrap().unwrap().source, ControlSource::Laptop);
    assert_eq!(c.link.current_pulse, 1200);
}
