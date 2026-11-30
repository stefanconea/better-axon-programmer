use axon_core::config::{ConfigBlock, Sensitivity, BLOCK_SIZE, WRITABLE_SIZE};
use axon_core::sim::REAL_MAXMK2_HEX;

/// Block read from a real servo while the stock window showed L 250, R 242, Neutral -2.
const SERVO2: &str = "3e781948f02fff78f2faffdcca7352346888dc0a2290feff1200010014001400303030302a2a2a2a2a2a2a2a1408194d41584d4b322a2a2a2a2a2a";

fn real() -> ConfigBlock {
    ConfigBlock::from_hex(REAL_MAXMK2_HEX).unwrap()
}

#[test]
fn decodes_identity_slots_from_the_real_servo() {
    let b = real();
    assert_eq!(b.model(), "MAXMK2");
    assert_eq!(b.serial(), "0000********");
    assert_eq!(b.manufacture_date(), Some((2025, 8, 20)));
}

#[test]
fn decodes_the_settings_shown_by_the_stock_program() {
    let b = real();
    assert_eq!(b.sensitivity(), Some(Sensitivity::UltraHigh));
    assert_eq!(b.damping(), 120);
    assert_eq!(b.pwm_power_percent(), 97.3); // the window showed 97.3%
    assert_eq!(b.over_load_percent(1), 79.0); // 79 / 45 / 32 %
    assert_eq!(b.over_load_percent(2), 45.0);
    assert_eq!(b.over_load_percent(3), 32.0);
    assert_eq!(b.over_load_seconds(1), 4.0); // 4.0 / 8.0 / 10.5 s
    assert_eq!(b.over_load_seconds(2), 8.0);
    assert_eq!(b.over_load_seconds(3), 10.5);
    assert!(b.inversion());
}

#[test]
fn sensitivity_encoding_matches_captured_writes() {
    for (s, byte) in [(Sensitivity::Low, 0x96), (Sensitivity::Medium, 0x64), (Sensitivity::High, 0x32), (Sensitivity::UltraHigh, 0x19)] {
        let mut b = real();
        b.set_sensitivity(s);
        assert_eq!(b.at(0x03), byte);
        let diff = (0..BLOCK_SIZE).filter(|&i| b.raw()[i] != real().raw()[i]).count();
        assert!(diff <= 1);
        assert_eq!(b.sensitivity(), Some(s));
    }
}

#[test]
fn unknown_sensitivity_byte_is_not_silently_mapped() {
    let mut b = real();
    b.set(0x03, 0x7F);
    assert_eq!(b.sensitivity(), None);
}

#[test]
fn write_data_is_the_first_44_bytes_and_matches_the_captured_frame() {
    let d = real().to_write_data();
    assert_eq!(d.len(), WRITABLE_SIZE);
    assert_eq!(&d[..6], &[0x3E, 0x78, 0x19, 0x48, 0xF0, 0x2F]);
}

#[test]
fn round_trip_preserves_unknown_bytes() {
    let mut b = real();
    b.set_damping(100);
    assert_eq!(b.damping(), 100);
    assert_eq!(b.at(0x15), real().at(0x15)); // flags untouched
}

#[test]
fn wrong_size_is_rejected() {
    assert!(ConfigBlock::new(&[0u8; 10]).is_err());
}

#[test]
fn decodes_range_and_centre_from_the_second_servo() {
    let b = ConfigBlock::from_hex(SERVO2).unwrap();
    assert_eq!(b.left_range(), 250);
    assert_eq!(b.right_range(), 242);
    assert_eq!(b.neutral(), -2);
}

#[test]
fn first_servo_had_250_250_and_neutral_0() {
    let b = real();
    assert_eq!((b.left_range(), b.right_range(), b.neutral()), (250, 250, 0));
}

#[test]
fn neutral_is_a_signed_16_bit_little_endian_value() {
    for (v, lo, hi) in [(0i16, 0x00u8, 0x00u8), (-2, 0xFE, 0xFF), (1, 0x01, 0x00), (100, 0x64, 0x00), (-100, 0x9C, 0xFF)] {
        let mut b = ConfigBlock::from_hex(SERVO2).unwrap();
        b.set_neutral(v);
        assert_eq!((b.at(0x17), b.at(0x18)), (lo, hi));
        assert_eq!(b.neutral(), v);
    }
}

#[test]
fn ranges_are_clamped_to_the_stock_limits() {
    for (input, expected) in [(0, 10), (10, 10), (123, 123), (250, 250), (255, 255), (300, 255), (-5, 10)] {
        let mut b = ConfigBlock::from_hex(SERVO2).unwrap();
        b.set_left_range(input);
        b.set_right_range(input);
        assert_eq!((b.left_range(), b.right_range()), (expected, expected));
    }
}

#[test]
fn editing_range_and_centre_touches_only_their_own_bytes() {
    let orig = ConfigBlock::from_hex(SERVO2).unwrap();
    let mut b = orig.clone();
    b.set_left_range(100);
    b.set_right_range(120);
    b.set_neutral(5);
    let diff: Vec<usize> = (0..BLOCK_SIZE).filter(|&i| b.raw()[i] != orig.raw()[i]).map(|i| i + 1).collect();
    assert_eq!(diff, vec![0x09, 0x0A, 0x17, 0x18]);
}

#[test]
fn invalid_date_is_none() {
    let mut b = real();
    b.set(0x2E, 13); // month 13
    assert_eq!(b.manufacture_date(), None);
}
