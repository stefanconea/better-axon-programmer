use axon_core::frame::{self, build, cmd, from_hex, hex};
use axon_core::pulse;
use axon_core::sim::SimulatedDevice;
use axon_core::telemetry::{ammeter_angle_deg, ControlSource, PeakTracker, Telemetry};
use axon_core::{Client, Sensitivity};

fn pad(hexs: &str) -> Vec<u8> {
    let mut v = from_hex(hexs).unwrap();
    v.resize(64, 0);
    v
}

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
    let ok = pad("04 01 22 22 8a 34 11 22 08");
    let none = pad("04 fa 00 22 8a 00 00 00 00");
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

#[test]
fn pulse_frames_match_the_frames_captured_from_the_stock_program() {
    for (us, head) in [
        (500, "04ab00000001f4"),
        (900, "04ab0000000384"),
        (1500, "04ab00000005dc"),
        (2100, "04ab0000000834"),
        (2500, "04ab00000009c4"),
        (2313, "04ab0000000909"),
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

#[test]
fn captured_frames_decode_pulse_and_control_source() {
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
    assert_eq!(again.model(), "MAXMK2");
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
    c.link.press_joystick();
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

fn tele(h: &str) -> Telemetry {
    Telemetry::parse(&pad(h)).unwrap()
}

#[test]
fn idle_frames_decode_to_about_4_8_volts_and_no_current() {
    let t = tele("04 01 00 00 af 05 cc 04 1f 03 e4 01 e4 00 21 02 03 07 a0");
    assert!((t.voltage_v - 4.807).abs() < 0.01, "{}", t.voltage_v);
    assert_eq!(t.current_a, 0.0);
    assert!(t.power_good);
    assert_eq!(t.power_w(), 0.0);
}

#[test]
fn a_loaded_frame_decodes_current_voltage_and_power() {
    let t = tele("04 01 00 00 af 05 ff 03 ea 03 9f 01 ff 02 84 02 03 08 1a");
    assert!((t.current_a - 0.8648).abs() < 0.001, "{}", t.current_a);
    assert!((t.voltage_v - 4.4744).abs() < 0.001, "{}", t.voltage_v);
    assert!((t.power_w() - 3.869).abs() < 0.01, "{}", t.power_w());
}

#[test]
fn current_has_a_dead_zone_and_a_cap_like_the_stock_window() {
    assert!(tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 00 64 01 03").current_a > 0.13);
    assert_eq!(tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 00 28 01 03").current_a, 0.0);

    assert_eq!(tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 0f ff 01 03").current_a, 5.0);
}

#[test]
fn power_flag_is_byte_16() {
    assert!(tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 00 10 01 03").power_good);
    assert!(!tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 00 10 01 00").power_good);
}

#[test]
fn ammeter_needle_goes_from_minus_53_to_plus_53_degrees() {
    assert_eq!(ammeter_angle_deg(0.0), -53.0);
    assert!((ammeter_angle_deg(5.0) - 53.0).abs() < 0.001);
    assert!((ammeter_angle_deg(2.5) - 0.0).abs() < 0.001);
    assert_eq!(ammeter_angle_deg(9.0), ammeter_angle_deg(5.0));
}

#[test]
fn peaks_keep_the_largest_values_and_can_be_reset() {
    let mut p = PeakTracker::default();
    p.update(&tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 00 c8 01 03"));
    p.update(&tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 02 84 01 03"));
    p.update(&tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 00 64 01 03"));
    assert!((p.peak_current_a - 0.8648).abs() < 0.001);
    assert!(p.peak_power_w > 4.0 && p.peak_power_w < 4.3);
    p.reset();
    assert_eq!(p, PeakTracker::default());
}

#[test]
fn the_simulator_reports_a_realistic_voltage_and_a_load_that_grows_with_movement() {
    let mut c = client();
    let idle = c.read_telemetry().unwrap().unwrap();
    assert!((idle.voltage_v - 4.81).abs() < 0.02);
    assert!(idle.power_good);
    c.set_pulse(2400).unwrap();
    let moving = c.read_telemetry().unwrap().unwrap();
    assert!(moving.current_a > idle.current_a);
}

#[test]
fn auto_mode_frames_match_the_stock_handler() {
    use axon_core::pulse::auto_mode_frame;
    assert_eq!(&auto_mode_frame(0)[..5], &[0x04, 0xA9, 0x00, 0x00, 0x00]);
    assert_eq!(&auto_mode_frame(1)[..5], &[0x04, 0xA9, 0x81, 0x13, 0x88]);
    assert_eq!(&auto_mode_frame(6)[..5], &[0x04, 0xA9, 0x81, 0x02, 0x58]);
    assert_eq!(&auto_mode_frame(8)[..5], &[0x04, 0xA9, 0x81, 0x00, 0x64]);
    assert_eq!(auto_mode_frame(9), auto_mode_frame(8));
    assert!(auto_mode_frame(3)[5..].iter().all(|&b| b == 0));
}

#[test]
fn auto_mode_sweeps_in_the_simulator_and_manual_ends_it() {
    let mut c = Client::new(SimulatedDevice::new());
    c.take_control().unwrap();
    c.set_auto_mode(4).unwrap();
    assert_eq!(c.link.auto_level, 4);
    c.set_auto_mode(0).unwrap();
    assert_eq!(c.link.auto_level, 0);
}

#[test]
fn control_byte_0x83_is_the_programmers_zero_set_state() {
    let t = tele("04 01 00 00 af 05 dc 03 9b 03 64 01 bc 00 cd 83 03 07 78");
    assert_eq!(t.source, ControlSource::ZeroSet);
    assert_eq!(t.output_pulse_us, 1500);
    assert_eq!(tele("04 01 00 00 af 05 dc 00 00 03 e8 00 00 00 10 02 03").source, ControlSource::Joystick);
}

#[test]
fn the_simulated_zero_mode_changes_only_the_neutral() {
    let mut c = client();
    let before = c.read_block().unwrap();
    c.link.joystick_set_zero(23);
    let t = c.read_telemetry().unwrap().unwrap();
    assert_eq!((t.source, t.output_pulse_us), (ControlSource::ZeroSet, 1500));
    let after = c.read_block().unwrap();
    assert_eq!(after.neutral(), 23);
    for addr in (1..=axon_core::config::BLOCK_SIZE).filter(|&a| a != 0x17 && a != 0x18) {
        assert_eq!(after.at(addr), before.at(addr), "address 0x{addr:02X} changed");
    }
    c.link.press_joystick();
    assert_eq!(c.read_telemetry().unwrap().unwrap().source, ControlSource::Joystick);
}

#[test]
fn default_frame_and_replies_match_the_stock_program_capture() {
    // docs/captures/mk2-default-button.txt: `04 5A 00 00 01`, answered `04 01 00 00 5A AA`
    assert_eq!(frame::defaults_frame()[..5], [0x04, 0x5A, 0x00, 0x00, 0x01]);
    let ok = pad("04 01 00 00 5a aa");
    assert!(frame::is_defaults_response(&ok));
    assert!(frame::check_defaults_reply(&ok).is_ok());
    // docs/captures/v1-default-button.txt: the v1 programmer answers `04 01 00 00 01 AA`, and `04 5A 02 00 01` with no servo
    assert!(frame::check_defaults_reply(&pad("04 01 00 00 01 aa")).is_ok());
    let refused = pad("04 5a 02 00 01");
    assert!(frame::is_defaults_response(&refused));
    assert!(frame::check_defaults_reply(&refused).is_err());
}

#[test]
fn restore_defaults_puts_the_factory_values_back_and_counts_the_reset() {
    let mut c = client();
    let before = c.read_block().unwrap();
    let mut b = before.clone();
    b.set_sensitivity(Sensitivity::Low);
    c.write_block(&b).unwrap();
    assert_eq!(c.read_block().unwrap().sensitivity(), Some(Sensitivity::Low));
    c.restore_defaults().unwrap();
    let after = c.read_block().unwrap();
    assert_eq!(after.sensitivity(), Some(Sensitivity::UltraHigh));
    let changed: Vec<usize> = (0..before.raw().len()).filter(|&i| after.raw()[i] != before.raw()[i]).collect();
    assert_eq!(changed, vec![0x19], "only the reset counter differs from the factory block");
    assert_eq!(after.raw()[0x19], before.raw()[0x19] + 1);
}

#[test]
fn restore_defaults_without_a_servo_is_refused() {
    let mut c = client();
    c.link.servo_present = false;
    assert!(c.restore_defaults().is_err());
}
