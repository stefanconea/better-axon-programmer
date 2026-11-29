//! Servo position as a pulse width. The stock program offers 500..=2500 us; so do we.

use crate::frame::{build, cmd, Frame};

pub const MIN_US: u16 = 500;
pub const NEUTRAL_US: u16 = 1500;
pub const MAX_US: u16 = 2500;

/// Stock presets: 500, 900, 1500, 2100, 2500.
pub const PRESETS: [u16; 5] = [500, 900, 1500, 2100, 2500];

pub fn clamp(microseconds: i32) -> u16 {
    microseconds.clamp(MIN_US as i32, MAX_US as i32) as u16
}

/// Payload for SET_PULSE: two bytes, big-endian, after clamping.
pub fn to_payload(microseconds: i32) -> [u8; 2] {
    clamp(microseconds).to_be_bytes()
}

/// `04 ac 00 0b b8 05 dc 09 c4 01 f4 05 dc 0b b8`: the stock program's "take control" frame. Read as six 16-bit
/// values 3000, 1500, 2500, 500, 1500, 3000 us (the meaning of the order is a guess).
pub fn setup_frame() -> Frame {
    build(cmd::PULSE_SETUP, 0x0B, 0xB8, &[0x05, 0xDC, 0x09, 0xC4, 0x01, 0xF4, 0x05, 0xDC, 0x0B, 0xB8]).expect("fits")
}

/// `04 ac 00 00 00 00 00 09 c4 01 f4 05 dc 0b b8`: the same frame with its first two values zero. The stock program
/// sends it right before every firmware update; it appears to switch the pulse output off so the signal wire is
/// free for the update.
pub fn pulse_off_frame() -> Frame {
    build(cmd::PULSE_SETUP, 0, 0, &[0x00, 0x00, 0x09, 0xC4, 0x01, 0xF4, 0x05, 0xDC, 0x0B, 0xB8]).expect("fits")
}

/// Reply to the pulse-off frame: an echo, `04 01 00 00 00 00 00 09 c4 ...`.
pub fn is_pulse_off_reply(r: &[u8]) -> bool {
    r.len() >= 9 && r[0] == crate::frame::REPORT_ID && r[1] == 0x01 && r[3] == 0 && r[4] == 0 && r[7] == 0x09 && r[8] == 0xC4
}
