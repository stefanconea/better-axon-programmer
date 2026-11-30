use axon_core::config::{ConfigBlock, LoseSignal, Sensitivity, SignalType, BLOCK_SIZE};
use axon_core::settings::EditableSettings;
use axon_core::settings_file::SettingsFile;
use axon_core::sim::REAL_MAXMK2_HEX;

/// Block read from a second real servo (L 250, R 242, Neutral -2).
const SERVO2: &str = "3e781948f02fff78f2faffdcca7352346888dc0a2290feff1200010014001400303030302a2a2a2a2a2a2a2a1408194d41584d4b322a2a2a2a2a2a";

fn real() -> ConfigBlock {
    ConfigBlock::from_hex(REAL_MAXMK2_HEX).unwrap()
}

fn changed(a: &ConfigBlock, b: &ConfigBlock) -> Vec<usize> {
    (0..BLOCK_SIZE).filter(|&i| a.raw()[i] != b.raw()[i]).map(|i| i + 1).collect()
}

// ---- Over Load ---------------------------------------------------------------------------------------

#[test]
fn over_load_values_match_what_the_stock_window_showed() {
    let s = EditableSettings::from_block(&real());
    assert_eq!(s.over_load_seconds, [4.0, 8.0, 10.5]);
    assert_eq!(s.over_load_percent, [79.0, 45.0, 32.0]);
}

#[test]
fn setting_over_load_changes_only_its_own_byte() {
    let orig = real();
    let mut b = orig.clone();
    b.set_over_load_percent(1, 50.0);
    assert_eq!(changed(&orig, &b), vec![0x0D]);
    assert_eq!(b.at(0x0D), 128); // 50 x 255 / 100 = 127.5, rounded up
    assert_eq!(b.over_load_percent(1), 50.0);

    let mut b = orig.clone();
    b.set_over_load_seconds(2, 9.5);
    assert_eq!(changed(&orig, &b), vec![0x11]);
    assert_eq!(b.at(0x11), 124); // 9.5 x 13 = 123.5, rounded up
    assert_eq!(b.over_load_seconds(2), 9.5);
}

#[test]
fn over_load_values_are_clamped() {
    let mut b = real();
    b.set_over_load_percent(3, 0.0);
    assert_eq!(b.at(0x0F), 26); // 10% -> 25.5 -> 26
    b.set_over_load_percent(3, 500.0);
    assert_eq!(b.at(0x0F), 255);
    b.set_over_load_seconds(3, 0.0);
    assert_eq!(b.at(0x12), 7); // 0.5 s -> 6.5 -> 7
    b.set_over_load_seconds(3, 99.0);
    assert_eq!(b.at(0x12), 254); // 19.5 s -> 253.5 -> 254
}

// ---- only changed fields are written ------------------------------------------------------------------

#[test]
fn applying_unchanged_settings_leaves_every_byte_alone() {
    // 0xCA is 79.2%: shown as 79%, it would be re-written as 0xC9 if unchanged fields were quantised and written back.
    for hexs in [REAL_MAXMK2_HEX, SERVO2] {
        let orig = ConfigBlock::from_hex(hexs).unwrap();
        let base = EditableSettings::from_block(&orig);
        let mut b = orig.clone();
        base.clone().apply(&mut b, &base);
        assert_eq!(b, orig);
    }
    // and the byte that would have changed really is one of the awkward ones
    let mut naive = real();
    naive.set_over_load_percent(1, 79.0);
    assert_ne!(naive.at(0x0D), real().at(0x0D));
}

#[test]
fn only_the_edited_fields_change() {
    let orig = real();
    let base = EditableSettings::from_block(&orig);
    let mut edited = base.clone();
    edited.over_load_seconds[0] = 6.0;
    edited.neutral = 3.0;
    edited.sensitivity = Some(Sensitivity::Low);
    let mut b = orig.clone();
    edited.apply(&mut b, &base);
    assert_eq!(changed(&orig, &b), vec![0x03, 0x10, 0x17]);
    assert_eq!(b.over_load_seconds(1), 6.0);
    assert_eq!(b.neutral(), 3);
    assert_eq!(b.sensitivity(), Some(Sensitivity::Low));
}

#[test]
fn unknown_sensitivity_is_never_overwritten_unless_chosen() {
    let mut orig = real();
    orig.set(0x03, 0x7F); // custom firmware value
    let base = EditableSettings::from_block(&orig);
    assert_eq!(base.sensitivity, None);
    let mut b = orig.clone();
    base.clone().apply(&mut b, &base);
    assert_eq!(b.at(0x03), 0x7F);
}

// ---- settings files ------------------------------------------------------------------------------------

#[test]
fn settings_file_round_trips() {
    let f = SettingsFile { model: "MAXMK2".into(), firmware: "AISV112208".into(), block: real() };
    let text = f.to_text();
    assert!(text.contains("format: axon-settings-1"));
    assert!(text.contains("model: MAXMK2"));
    assert_eq!(SettingsFile::parse(&text).unwrap(), f);
}

#[test]
fn settings_file_ignores_comments_blank_lines_and_unknown_keys() {
    let text = format!("# hello\n\nformat: axon-settings-1\nextra: whatever\nmodel: MAXMK2\nblock: {}\n", axon_core::frame::hex(real().raw()));
    let f = SettingsFile::parse(&text).unwrap();
    assert_eq!(f.firmware, "");
    assert_eq!(f.block, real());
}

#[test]
fn settings_file_rejects_bad_input() {
    let hexs = axon_core::frame::hex(real().raw());
    for text in [
        String::new(),
        "just some text".into(),
        format!("format: other\nmodel: MAXMK2\nblock: {hexs}"),
        format!("format: axon-settings-1\nblock: {hexs}"),                     // no model
        "format: axon-settings-1\nmodel: MAXMK2\n".into(),                    // no block
        "format: axon-settings-1\nmodel: MAXMK2\nblock: 12ab".into(),         // too short
        "format: axon-settings-1\nmodel: MAXMK2\nblock: zz".into(),           // not hex
    ] {
        assert!(SettingsFile::parse(&text).is_err(), "{text}");
    }
}

// ---- Soft Start (coding read from the stock program's own code) ----------------------------------------

#[test]
fn soft_start_matches_the_two_values_seen_on_real_servos() {
    // 0xFF was Level 11 in the stock window, and one level down wrote 0x0A
    let b = real();
    assert_eq!(b.soft_start_raw(), 0xFF);
    assert_eq!(b.soft_start_level(), Some(11));
    let mut b = real();
    b.set_soft_start_level(10);
    assert_eq!(b.soft_start_raw(), 0x0A);
    assert_eq!(b.soft_start_level(), Some(10));
}

#[test]
fn soft_start_levels_1_to_10_are_stored_as_themselves_and_11_as_0xff() {
    for level in 1..=10u8 {
        let mut b = real();
        b.set_soft_start_level(level);
        assert_eq!(b.at(0x0B), level);
        assert_eq!(b.soft_start_level(), Some(level));
    }
    let mut b = real();
    b.set_soft_start_level(11);
    assert_eq!(b.at(0x0B), 0xFF);
    assert_eq!(b.soft_start_level(), Some(11));
}

#[test]
fn soft_start_clamps_and_never_maps_unknown_bytes() {
    let mut b = real();
    b.set_soft_start_level(0);
    assert_eq!(b.at(0x0B), 1);
    b.set_soft_start_level(200);
    assert_eq!(b.at(0x0B), 0xFF);
    for raw in [0u8, 11, 12, 100, 254] {
        let mut b = real();
        b.set(0x0B, raw);
        assert_eq!(b.soft_start_level(), None, "raw {raw}");
    }
}

#[test]
fn changing_soft_start_touches_only_its_own_byte() {
    let orig = real();
    let base = EditableSettings::from_block(&orig);
    assert_eq!(base.soft_start, Some(11));
    let mut edited = base.clone();
    edited.soft_start = Some(4);
    let mut b = orig.clone();
    edited.apply(&mut b, &base);
    assert_eq!(changed(&orig, &b), vec![0x0B]);
    assert_eq!(b.soft_start_level(), Some(4));
}

#[test]
fn an_unknown_soft_start_byte_is_kept_unless_the_user_picks_a_level() {
    let mut orig = real();
    orig.set(0x0B, 0x00); // e.g. a freshly flashed servo
    let base = EditableSettings::from_block(&orig);
    assert_eq!(base.soft_start, None);
    let mut untouched = orig.clone();
    base.clone().apply(&mut untouched, &base);
    assert_eq!(untouched.at(0x0B), 0x00);
    let mut picked = base.clone();
    picked.soft_start = Some(3);
    let mut b = orig.clone();
    picked.apply(&mut b, &base);
    assert_eq!(b.at(0x0B), 3);
}

// ---- signal type, lose-signal behaviour, startup beep (decoded from the stock program's write routine) --------

#[test]
fn real_servos_read_as_standard_signal_release_beep_state() {
    let b = real();
    assert_eq!(b.signal_type(), Some(SignalType::Standard));
    assert_eq!(b.lose_signal(), Some(LoseSignal::Release));
    let b2 = ConfigBlock::from_hex(SERVO2).unwrap();
    assert_eq!(b2.signal_type(), Some(SignalType::Standard));
    assert_eq!(b2.startup_beep(), true);
}

#[test]
fn signal_types_write_the_exact_bits_the_stock_program_writes() {
    let mut b = real();
    let f0 = b.flags();
    b.set_signal_type(SignalType::FutabaSr);
    assert_eq!(b.flags(), (f0 & !0x80) | 0x10);
    assert_eq!(b.at(0x13), 0xDC, "FUTABA SR leaves 0x13 alone");
    b.set_signal_type(SignalType::FutabaUr);
    assert_eq!(b.flags(), (f0 & !0x10) | 0x80);
    assert_eq!(b.at(0x13), 0x8F);
    assert_eq!(b.signal_type(), Some(SignalType::FutabaUr));
    b.set_signal_type(SignalType::SanwaSr);
    assert_eq!(b.flags(), (f0 & !0x10) | 0x80);
    assert_eq!(b.at(0x13), 0xDC);
    assert_eq!(b.signal_type(), Some(SignalType::SanwaSr));
    b.set_signal_type(SignalType::Standard);
    assert_eq!(b.flags(), f0 & !0x90);
    assert_eq!(b.signal_type(), Some(SignalType::Standard));
}

#[test]
fn lose_signal_bits_6_and_3() {
    let mut b = real();
    let f0 = b.flags() & !0x48;
    b.set_lose_signal(LoseSignal::KeepPosition);
    assert_eq!(b.flags(), f0 | 0x40);
    b.set_lose_signal(LoseSignal::GoNeutral);
    assert_eq!(b.flags(), f0 | 0x48);
    assert_eq!(b.lose_signal(), Some(LoseSignal::GoNeutral));
    b.set_lose_signal(LoseSignal::Release);
    assert_eq!(b.flags(), f0);
    b.set(0x15, f0 | 0x08);
    assert_eq!(b.lose_signal(), None, "bit 3 alone is not something the stock window writes");
}

#[test]
fn startup_beep_is_bit_0_of_0x1b_only() {
    let orig = real();
    let base = EditableSettings::from_block(&orig);
    let mut edited = base.clone();
    edited.startup_beep = !base.startup_beep;
    let mut b = orig.clone();
    edited.apply(&mut b, &base);
    assert_eq!(changed(&orig, &b), vec![0x1B]);
    assert_eq!(b.startup_beep(), edited.startup_beep);
}

#[test]
fn changing_signal_type_touches_only_0x15_and_0x13() {
    let orig = real();
    let base = EditableSettings::from_block(&orig);
    let mut edited = base.clone();
    edited.signal_type = Some(SignalType::FutabaUr);
    let mut b = orig.clone();
    edited.apply(&mut b, &base);
    let ch = changed(&orig, &b);
    assert!(ch.iter().all(|a| *a == 0x13 || *a == 0x15), "{ch:?}");
    assert_eq!(b.signal_type(), Some(SignalType::FutabaUr));
}

#[test]
fn untouched_flag_fields_are_never_rewritten() {
    let orig = ConfigBlock::from_hex(SERVO2).unwrap();
    let base = EditableSettings::from_block(&orig);
    let mut b = orig.clone();
    base.clone().apply(&mut b, &base);
    assert_eq!(b, orig);
}

// ---- manufacturer-restricted bytes (MinPower 0x08, SysAmp 0x01) ------------------------------------------

#[test]
fn the_manufacturer_bytes_are_read_from_their_addresses() {
    let b = real();
    assert_eq!((b.min_power(), b.sys_amp()), (b.at(0x08), b.at(0x01)));
}

#[test]
fn setting_a_manufacturer_byte_changes_only_that_byte() {
    for (set, address) in [(ConfigBlock::set_min_power as fn(&mut ConfigBlock, u8), 0x08usize), (ConfigBlock::set_sys_amp, 0x01)] {
        let orig = real();
        let mut b = orig.clone();
        set(&mut b, orig.at(address).wrapping_add(1));
        assert_eq!(changed(&orig, &b), vec![address]);
    }
}

/// The rule that matters most: an ordinary Write never changes the two manufacturer bytes, however many other fields
/// the user edited. Only the GUI's Manufacturer section may change them.
#[test]
fn normal_settings_never_touch_the_manufacturer_bytes() {
    let orig = real();
    let base = EditableSettings::from_block(&orig);
    let mut edited = base.clone();
    edited.sensitivity = Some(Sensitivity::UltraHigh);
    edited.damping = 7.0;
    edited.pwm_power = 50.0;
    edited.inversion = !edited.inversion;
    edited.soft_start = Some(3);
    edited.signal_type = Some(SignalType::FutabaUr);
    edited.lose_signal = Some(LoseSignal::KeepPosition);
    edited.startup_beep = !edited.startup_beep;
    edited.left_range = 100.0;
    edited.right_range = 120.0;
    edited.neutral = 5.0;
    edited.over_load_seconds = [1.0, 2.0, 3.0];
    edited.over_load_percent = [20.0, 30.0, 40.0];
    let mut b = orig.clone();
    edited.apply(&mut b, &base);
    assert_ne!(b, orig, "the test must really have edited something");
    assert_eq!((b.min_power(), b.sys_amp()), (orig.min_power(), orig.sys_amp()));
}

