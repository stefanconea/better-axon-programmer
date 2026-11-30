//! Frames of the firmware update protocol, decoded from the stock program (docs/hid-protocol.md, section 9).
//! Data frames are `04 82 16 [22 bytes XOR key] [39 random bytes]`.

use super::sfm::HexRecord;
use crate::error::{Error, Result};
use crate::frame::{Frame, FRAME_LEN, REPORT_ID};

pub const ENTER: u8 = 0x80;

pub const CHALLENGE: u8 = 0x81;

pub const DATA: u8 = 0x82;

pub const FINISH: u8 = 0x83;

pub const REGION_LEN: usize = 22;

pub const TAIL_LEN: usize = 39;

pub const ERASE_MARKER: u8 = 0x0A;

pub const RECORD_MARKER: u8 = 0x3A;

pub const ERASE_ACK: u8 = 0x55;

pub type Rng<'a> = &'a mut dyn FnMut(usize) -> Vec<u8>;

pub fn enter_frame() -> Frame {
    let mut f = [0u8; FRAME_LEN];
    f[..7].copy_from_slice(&[0x04, ENTER, 0x04, 0x01, 0x02, 0x03, 0x04]);
    f
}

pub fn challenge_frame(challenge: &[u8]) -> Result<Frame> {
    if challenge.len() != REGION_LEN {
        return Err(Error::Protocol("challenge must be 22 bytes".into()));
    }
    let mut f = [0u8; FRAME_LEN];
    f[0] = REPORT_ID;
    f[1] = CHALLENGE;
    f[2] = 0x16;
    f[3..3 + REGION_LEN].copy_from_slice(challenge);
    Ok(f)
}

pub fn derive_key(challenge: &[u8], reply: &[u8]) -> Result<[u8; REGION_LEN]> {
    if challenge.len() < REGION_LEN || reply.len() < 5 + REGION_LEN {
        return Err(Error::Protocol("challenge reply too short".into()));
    }
    let mut key = [0u8; REGION_LEN];
    for i in 0..REGION_LEN {
        key[i] = challenge[i] ^ reply[i + 5];
    }
    Ok(key)
}

fn build(plain: &[u8; REGION_LEN], key: &[u8; REGION_LEN], rng: Rng) -> Frame {
    let mut f = [0u8; FRAME_LEN];
    f[0] = REPORT_ID;
    f[1] = DATA;
    f[2] = 0x16;
    for i in 0..REGION_LEN {
        f[3 + i] = plain[i] ^ key[i];
    }
    f[3 + REGION_LEN..].copy_from_slice(&rng(TAIL_LEN));
    f
}

pub fn erase_page_frame(page: u16, key: &[u8; REGION_LEN], rng: Rng) -> Frame {
    let mut plain = [0u8; REGION_LEN];
    plain[0] = ERASE_MARKER;
    plain[1] = (page >> 8) as u8;
    plain[2] = page as u8;
    plain[3..].copy_from_slice(&rng(REGION_LEN - 3));
    build(&plain, key, rng)
}

pub fn record_frame(rec: &HexRecord, key: &[u8; REGION_LEN], rng: Rng) -> Result<Frame> {
    if rec.raw.len() + 1 > REGION_LEN {
        return Err(Error::Protocol("record too long for one frame".into()));
    }
    let mut plain = [0u8; REGION_LEN];
    plain[0] = RECORD_MARKER;
    plain[1..1 + rec.raw.len()].copy_from_slice(&rec.raw);
    let pad = REGION_LEN - 1 - rec.raw.len();
    if pad > 0 {
        plain[1 + rec.raw.len()..].copy_from_slice(&rng(pad));
    }
    Ok(build(&plain, key, rng))
}

pub fn finish_frame() -> Frame {
    let mut f = [0u8; FRAME_LEN];
    f[..8].copy_from_slice(&[0x04, FINISH, 0x16, 0x00, 0x00, 0xFF, 0x55, 0xAA]);
    f
}

pub fn is_enter_reply(r: &[u8]) -> bool {
    r.len() >= 11 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == ENTER
}

pub fn bootloader_version(enter_reply: &[u8]) -> String {
    enter_reply[5..9].iter().map(|&b| b as char).collect()
}

pub fn bootloader_id(enter_reply: &[u8]) -> String {
    format!("{:02X}{:02X}", enter_reply[9], enter_reply[10])
}

pub fn is_challenge_reply(r: &[u8], challenge: &[u8]) -> bool {
    r.len() >= 5 + REGION_LEN && r[0] == REPORT_ID && r[1] == 0x01 && r[3] == challenge[0] && r[4] == challenge[1]
}

pub fn is_data_ack(r: &[u8], frame: &[u8]) -> bool {
    r.len() >= FRAME_LEN && r[0] == REPORT_ID && r[1] == 0x01 && r[3] == frame[3] && r[4] == frame[4]
}

pub fn echoes_frame(r: &[u8], frame: &[u8]) -> bool {
    r[6..FRAME_LEN] == frame[6..FRAME_LEN]
}

pub fn is_finish_reply(r: &[u8]) -> bool {
    r.len() >= 8 && r[0] == REPORT_ID && r[1] == 0x01 && r[5] == 0xFF && r[6] == 0x55 && r[7] == 0xAA
}

// ---- the v1 programmer (VID 0x0471): same commands, its own reply layout -----------------------------------
// Captured with the stock v1 software (docs/captures/v1-firmware-update-hid.txt). The enter reply is
// `04 01 00 01 02 56 30 2E 33 08 01` (it echoes the request's first two data bytes, then "V0.3" and the id 0x0801), the challenge
// and data replies are laid out like the v2's, and the finish frame is `04 83 16 FF 55 AA`, echoed back.

/// `04 83 16 FF 55 AA` (the stock v1 software leaves the previous frame's bytes after it; they carry no meaning).
pub fn finish_frame_v1() -> Frame {
    let mut f = [0u8; FRAME_LEN];
    f[..6].copy_from_slice(&[0x04, FINISH, 0x16, 0xFF, 0x55, 0xAA]);
    f
}

pub fn is_enter_reply_v1(r: &[u8]) -> bool {
    r.len() >= 11 && r[0] == REPORT_ID && r[1] == 0x01 && r[3] == 0x01 && r[4] == 0x02 && &r[5..6] == b"V"
}

pub fn is_finish_reply_v1(r: &[u8]) -> bool {
    r.len() >= 6 && r[0] == REPORT_ID && r[1] == 0x01 && r[3] == 0xFF && r[4] == 0x55 && r[5] == 0xAA
}
