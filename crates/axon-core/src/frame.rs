//! 64-byte HID frames (report ID 0x04). See docs/hid-protocol.md.

use crate::error::Error;

pub const FRAME_LEN: usize = 64;
pub const REPORT_ID: u8 = 0x04;

/// One 64-byte frame, report ID first.
pub type Frame = [u8; FRAME_LEN];

/// Command bytes seen on the USB link.
pub mod cmd {
    /// First frame the stock program sends. Reply: `04 01 00 00 00 22 ...`.
    pub const HELLO: u8 = 0x91;
    /// Sent as `04 B0 00 01` right after HELLO. Meaning unknown; the stock program always sends it.
    pub const INIT: u8 = 0xB0;
    pub const IDENTITY: u8 = 0x8A;
    pub const READ_BLOCK: u8 = 0xCD;
    pub const WRITE_BLOCK: u8 = 0xCB;
    /// Set servo position: pulse width in microseconds, big-endian (adapter command).
    pub const SET_PULSE: u8 = 0xAB;
    /// Pulse setup / "take control". With its first two values zero it is the "pulse off" step before an update.
    pub const PULSE_SETUP: u8 = 0xAC;
    /// Automatic sweep: the stock window's Mode dropdown (Manual / Auto Level 1..8). Read from the stock program's
    /// code, confirmed by the user watching the stock window (Auto Level = sweep speed, Manual ends it) and captured
    /// from the stock program on real hardware. Not yet sent by this app.
    pub const AUTO_SWEEP: u8 = 0xA9;
    /// The stock window's "Test" toggle: sends the signal type's upper / centre / lower pulses and then watches status
    /// byte 24. Its purpose is NOT the sweep (that is `AUTO_SWEEP`); not implemented, see docs/hid-protocol.md.
    pub const SWEEP_TEST: u8 = 0xAD;
    pub const TELEMETRY: u8 = 0xAF;
    /// Hidden firmware instruction, never sent by the stock program. NOT implemented on purpose: it loads 44 bytes
    /// from flash 0x1F90 over the settings and saves, which may wipe them.
    pub const RESTORE_DEFAULTS_UNKNOWN: u8 = 0x5A;
}

/// `[04][cmd][00][P1][P2][data...]`, zero padded to 64 bytes.
pub fn build(cmd: u8, p1: u8, p2: u8, data: &[u8]) -> Result<Frame, Error> {
    if data.len() > FRAME_LEN - 5 {
        return Err(Error::Protocol(format!("data too long ({} > {})", data.len(), FRAME_LEN - 5)));
    }
    let mut f = [0u8; FRAME_LEN];
    f[0] = REPORT_ID;
    f[1] = cmd;
    f[3] = p1;
    f[4] = p2;
    f[5..5 + data.len()].copy_from_slice(data);
    Ok(f)
}

/// True for the continuous 0xAF telemetry replies, which clients must skip when waiting for another reply.
pub fn is_telemetry(r: &[u8]) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == cmd::TELEMETRY
}

/// Reply to READ_BLOCK / WRITE_BLOCK: `04 01 00 00 <count> data...`.
pub fn is_block_reply(r: &[u8], count: u8) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[1] == 0x01 && r[2] == 0 && r[3] == 0 && r[4] == count
}

/// Any reply to the identity command, whether or not a servo answered.
pub fn is_identity_response(r: &[u8]) -> bool {
    r.len() >= 9 && r[0] == REPORT_ID && r[4] == cmd::IDENTITY
}

/// Identity reply from a servo that answered: `04 01 .. .. 8A dev v1 v2 v3`.
/// With no servo attached the programmer answers `04 FA 00 22 8A 00 00 ...` (status 0xFA).
pub fn is_identity_reply(r: &[u8]) -> bool {
    is_identity_response(r) && r[1] == 0x01
}

/// Reply to SET_PULSE: `04 01 00 ff 00 <hi> <lo>` (echo of the value).
pub fn is_pulse_reply(r: &[u8], microseconds: u16) -> bool {
    r.len() >= 7
        && r[0] == REPORT_ID
        && r[1] == 0x01
        && r[3] == 0xFF
        && r[5] == (microseconds >> 8) as u8
        && r[6] == (microseconds & 0xFF) as u8
}

/// Reply to the "take control" setup frame: echo `04 01 00 0B B8 05 DC ...`.
pub fn is_pulse_setup_reply(r: &[u8]) -> bool {
    r.len() >= 7
        && r[0] == REPORT_ID
        && r[1] == 0x01
        && r[3] == 0x0B
        && r[4] == 0xB8
        && r[5] == 0x05
        && r[6] == 0xDC
}

/// Reply to the Mode frame (`AUTO_SWEEP`): `04 01 00 00 a9 ...`, captured from the stock program on real hardware.
pub fn is_auto_mode_reply(r: &[u8]) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == cmd::AUTO_SWEEP
}

/// Reply to HELLO: `04 01 00 00 00 22 ...`.
pub fn is_hello_reply(r: &[u8]) -> bool {
    r.len() >= 6 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == 0x00 && r[5] == 0x22
}

/// Reply to INIT: `04 01 00 00 B0 ...`.
pub fn is_init_reply(r: &[u8]) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == cmd::INIT
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(s: &str) -> Result<Vec<u8>, Error> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.len() % 2 != 0 {
        return Err(Error::Protocol("odd number of hex digits".into()));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| Error::Protocol(format!("bad hex '{}'", &s[i..i + 2]))))
        .collect()
}
