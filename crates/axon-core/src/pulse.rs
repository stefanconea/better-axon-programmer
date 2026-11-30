//! Servo position as a pulse width. The stock program offers 500..=2500 us; so do we.

use crate::frame::{build, cmd, Frame};

pub const MIN_US: u16 = 500;

pub const NEUTRAL_US: u16 = 1500;

pub const MAX_US: u16 = 2500;

pub const PRESETS: [u16; 5] = [500, 900, 1500, 2100, 2500];

pub fn clamp(microseconds: i32) -> u16 {
    microseconds.clamp(MIN_US as i32, MAX_US as i32) as u16
}

pub fn to_payload(microseconds: i32) -> [u8; 2] {
    clamp(microseconds).to_be_bytes()
}

pub fn setup_frame() -> Frame {
    build(cmd::PULSE_SETUP, 0x0B, 0xB8, &[0x05, 0xDC, 0x09, 0xC4, 0x01, 0xF4, 0x05, 0xDC, 0x0B, 0xB8]).expect("fits")
}

pub fn pulse_off_frame() -> Frame {
    build(cmd::PULSE_SETUP, 0, 0, &[0x00, 0x00, 0x09, 0xC4, 0x01, 0xF4, 0x05, 0xDC, 0x0B, 0xB8]).expect("fits")
}

pub const AUTO_PERIODS: [u16; 8] = [5000, 4000, 3000, 2000, 1000, 600, 300, 100];

pub fn auto_mode_frame(level: u8) -> Frame {
    let mut f = [0u8; crate::frame::FRAME_LEN];
    f[0] = crate::frame::REPORT_ID;
    f[1] = cmd::AUTO_SWEEP;
    if level > 0 {
        f[2] = 0x81;
        f[3..5].copy_from_slice(&AUTO_PERIODS[level.min(8) as usize - 1].to_be_bytes());
    }
    f
}

pub fn is_pulse_off_reply(r: &[u8]) -> bool {
    r.len() >= 9 && r[0] == crate::frame::REPORT_ID && r[1] == 0x01 && r[3] == 0 && r[4] == 0 && r[7] == 0x09 && r[8] == 0xC4
}
