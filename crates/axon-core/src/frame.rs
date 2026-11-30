//! 64-byte HID frames (report ID 0x04). See docs/hid-protocol.md.

use crate::error::Error;

pub const FRAME_LEN: usize = 64;

pub const REPORT_ID: u8 = 0x04;

pub type Frame = [u8; FRAME_LEN];

pub mod cmd {
    pub const HELLO: u8 = 0x91;

    pub const INIT: u8 = 0xB0;

    pub const IDENTITY: u8 = 0x8A;

    pub const READ_BLOCK: u8 = 0xCD;

    pub const WRITE_BLOCK: u8 = 0xCB;

    pub const SET_PULSE: u8 = 0xAB;

    pub const PULSE_SETUP: u8 = 0xAC;

    pub const AUTO_SWEEP: u8 = 0xA9;

    pub const SWEEP_TEST: u8 = 0xAD;

    pub const TELEMETRY: u8 = 0xAF;

    pub const RESTORE_DEFAULTS: u8 = 0x5A;
}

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

pub fn defaults_frame() -> Frame {
    build(cmd::RESTORE_DEFAULTS, 0, 1, &[]).expect("no data")
}

pub fn is_defaults_response(r: &[u8]) -> bool {
    r.len() >= 6 && r[0] == REPORT_ID && (r[1] == 0x01 || r[1] == cmd::RESTORE_DEFAULTS)
}

pub fn check_defaults_reply(r: &[u8]) -> Result<(), Error> {
    if r.len() >= 6 && r[1] == 0x01 && r[2] == 0 && r[5] == 0xAA {
        Ok(())
    } else {
        Err(Error::Protocol(format!("The servo did not accept the reset to factory settings (status 0x{:02X}).", r.get(2).copied().unwrap_or(0xFF))))
    }
}

pub fn is_telemetry(r: &[u8]) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == cmd::TELEMETRY
}

pub fn is_block_reply(r: &[u8], count: u8) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[1] == 0x01 && r[2] == 0 && r[3] == 0 && r[4] == count
}

pub fn is_identity_response(r: &[u8]) -> bool {
    r.len() >= 9 && r[0] == REPORT_ID && r[4] == cmd::IDENTITY
}

pub fn is_identity_reply(r: &[u8]) -> bool {
    is_identity_response(r) && r[1] == 0x01
}

pub fn is_pulse_reply(r: &[u8], microseconds: u16) -> bool {
    r.len() >= 7
        && r[0] == REPORT_ID
        && r[1] == 0x01
        && r[3] == 0xFF
        && r[5] == (microseconds >> 8) as u8
        && r[6] == (microseconds & 0xFF) as u8
}

pub fn is_pulse_setup_reply(r: &[u8]) -> bool {
    r.len() >= 7
        && r[0] == REPORT_ID
        && r[1] == 0x01
        && r[3] == 0x0B
        && r[4] == 0xB8
        && r[5] == 0x05
        && r[6] == 0xDC
}

pub fn is_auto_mode_reply(r: &[u8]) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == cmd::AUTO_SWEEP
}

pub fn is_hello_reply(r: &[u8]) -> bool {
    r.len() >= 6 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == 0x00 && r[5] == 0x22
}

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
