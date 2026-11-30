//! v1 servos: the older Axon servos, programmed by the stock "AXON PROGRAMMING SOFTWARE v1" through their own USB
//! programmer (VID 0x0471, PID 0x13AA; the v2 / MK2 programmer is VID 0x0473).
//!
//! Sources, kept apart on purpose:
//! * **captured** (Frida, stock v1 program on a real v1 programmer and servo, `docs/captures/v1-read-write.txt`): the
//!   frames. Same 64-byte report-4 family as v2, but a different hello (`04 91 00 00 20`, no `0xB0` init), a
//!   different identity reply, and a 95-byte settings block read and written in two chunks (59 bytes at offset 0,
//!   36 bytes at offset 0x3B).
//! * **read from the stock v1 program's code** (disassembled; its "block -> window" routine at 0x404B28 and its
//!   "window -> block" routine at 0x405518): what the bytes mean. Only two settings are editable here:
//!   - Sensitivity: byte 0x0C = (position + 1) << 4, position 0..3 = Ultra High, High, Medium, Low. Read back as
//!     n = byte >> 4, position = n - 1 when n > 1, otherwise 0. (The stock window labels this slider "Deadband:",
//!     but its handler shows "Sensitivity: ...".)
//!   - Soft Start: bit 0x10 of byte 0x25 (set = on).
//!   Also from the code, shown read-only: Inversion = bit 0x02 of byte 0x25.
//!
//! Every other byte is sent back exactly as it was read.

use std::time::{Duration, Instant};

use crate::error::{Error, Result};
use crate::frame::{build, cmd, from_hex, Frame, FRAME_LEN, REPORT_ID};
use crate::link::{Generation, ProgrammerLink};

/// Size of the v1 settings block.
pub const BLOCK_SIZE: usize = 95;
/// The two chunks the stock v1 program reads and writes: (offset, count).
pub const CHUNKS: [(u8, u8); 2] = [(0x00, 0x3B), (0x3B, 0x24)];

pub const SENSITIVITY_ADDR: usize = 0x0C;
pub const FLAGS_ADDR: usize = 0x25;
pub const SOFT_START_BIT: u8 = 0x10;
pub const INVERSION_BIT: u8 = 0x02;

const T: Duration = Duration::from_secs(3);

/// Pause between a reply and the next request. Measured on real hardware: a read sent about 1 ms after the previous
/// reply was refused (status 0x02) and from then on every settings request failed until the servo was re-plugged;
/// with 40 ms before every request all reads worked. The stock v1 program leaves 30..80 ms. 50 ms for margin.
pub const REQUEST_GAP: Duration = Duration::from_millis(50);

// ---- frames --------------------------------------------------------------------------------------------------

/// `04 91 00 00 20`: the stock v1 program's first frame (v2 sends `04 91 00 00 00`). Captured.
pub fn hello_frame() -> Frame {
    build(cmd::HELLO, 0, 0x20, &[]).expect("fits")
}

/// Reply to the v1 hello: `04 01 00 00 20 01`.
pub fn is_hello_reply(r: &[u8]) -> bool {
    r.len() >= 6 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == 0x20
}

/// `04 8a 00 00 04`, the same request as v2.
pub fn identity_frame() -> Frame {
    build(cmd::IDENTITY, 0, 4, &[]).expect("fits")
}

/// Any v1 identity reply: `04 01 00 01 01 <4 bytes>` with a servo, `04 01 fa 00 01` without. Captured.
pub fn is_identity_response(r: &[u8]) -> bool {
    r.len() >= 9 && r[0] == REPORT_ID && r[1] == 0x01 && r[4] == 0x01 && (r[2] == 0x00 || r[2] == 0xFA)
}

pub fn read_frame(offset: u8, count: u8) -> Frame {
    build(cmd::READ_BLOCK, offset, count, &[]).expect("fits")
}

pub fn write_frame(offset: u8, data: &[u8]) -> Result<Frame> {
    build(cmd::WRITE_BLOCK, offset, data.len() as u8, data)
}

/// Reply to a read or write of one chunk: `04 01 00 <offset> <count> data...` (a write echoes the data).
pub fn is_chunk_reply(r: &[u8], offset: u8, count: u8) -> bool {
    is_chunk_response(r, offset, count) && r[1] == 0x01 && r[2] == 0
}

/// Any answer to a chunk request, including a refusal (status byte 2 not zero). Seen on real hardware:
/// `04 01 02 3b 24 ...` after a request came too soon, `04 cd 02 00 3b ...` with no servo.
pub fn is_chunk_response(r: &[u8], offset: u8, count: u8) -> bool {
    r.len() >= 5 + count as usize
        && r[0] == REPORT_ID
        && (r[1] == 0x01 || r[1] == cmd::READ_BLOCK || r[1] == cmd::WRITE_BLOCK)
        && r[3] == offset
        && r[4] == count
}

// ---- identity ------------------------------------------------------------------------------------------------

/// What a v1 servo answers to the identity request. The four bytes after `04 01 00 01 01` (`03 21 01 08` on the
/// captured servo) are shown as they are; their meaning is not decoded yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct V1Identity {
    pub raw: [u8; 4],
}

impl V1Identity {
    pub fn version(&self) -> String {
        self.raw.iter().map(|b| format!("{b:02X}")).collect()
    }
}

// ---- settings block ------------------------------------------------------------------------------------------

/// Sensitivity of a v1 servo, in the order of the stock slider (position 0..3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V1Sensitivity {
    UltraHigh,
    High,
    Medium,
    Low,
}

impl V1Sensitivity {
    pub const ALL: [V1Sensitivity; 4] = [V1Sensitivity::UltraHigh, V1Sensitivity::High, V1Sensitivity::Medium, V1Sensitivity::Low];

    pub fn position(self) -> u8 {
        match self {
            V1Sensitivity::UltraHigh => 0,
            V1Sensitivity::High => 1,
            V1Sensitivity::Medium => 2,
            V1Sensitivity::Low => 3,
        }
    }

    /// The byte the stock program writes: `(position + 1) << 4`.
    pub fn to_raw(self) -> u8 {
        (self.position() + 1) << 4
    }

    /// The stock program's reading: n = byte >> 4; position = n - 1 when n > 1, else 0. Positions past the slider's
    /// end (byte 0x50 and up) are shown at its end, Low, as a slider would.
    pub fn from_raw(b: u8) -> V1Sensitivity {
        let n = b >> 4;
        let pos = if n > 1 { n - 1 } else { 0 };
        V1Sensitivity::ALL[pos.min(3) as usize]
    }

    pub fn label(self) -> &'static str {
        match self {
            V1Sensitivity::UltraHigh => "Ultra High",
            V1Sensitivity::High => "High",
            V1Sensitivity::Medium => "Medium",
            V1Sensitivity::Low => "Low",
        }
    }
}

/// The 95-byte v1 settings block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct V1Block {
    bytes: [u8; BLOCK_SIZE],
}

impl V1Block {
    pub fn new(data: &[u8]) -> Result<V1Block> {
        let bytes: [u8; BLOCK_SIZE] = data
            .get(..BLOCK_SIZE)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| Error::Protocol(format!("v1 settings block needs {BLOCK_SIZE} bytes, got {}", data.len())))?;
        Ok(V1Block { bytes })
    }

    pub fn bytes(&self) -> &[u8; BLOCK_SIZE] {
        &self.bytes
    }

    pub fn sensitivity(&self) -> V1Sensitivity {
        V1Sensitivity::from_raw(self.bytes[SENSITIVITY_ADDR])
    }

    /// Replaces the whole byte, exactly as the stock program does.
    pub fn set_sensitivity(&mut self, s: V1Sensitivity) {
        self.bytes[SENSITIVITY_ADDR] = s.to_raw();
    }

    pub fn soft_start(&self) -> bool {
        self.bytes[FLAGS_ADDR] & SOFT_START_BIT != 0
    }

    /// Changes only bit 0x10 of byte 0x25.
    pub fn set_soft_start(&mut self, on: bool) {
        if on {
            self.bytes[FLAGS_ADDR] |= SOFT_START_BIT;
        } else {
            self.bytes[FLAGS_ADDR] &= !SOFT_START_BIT;
        }
    }

    /// Read-only here.
    pub fn inversion(&self) -> bool {
        self.bytes[FLAGS_ADDR] & INVERSION_BIT != 0
    }

    /// Printable text stored at 0x40.. (`SA81BHMW` on the captured servo; probably its model / name, unconfirmed).
    pub fn name(&self) -> String {
        self.bytes[0x40..0x50].iter().take_while(|&&b| b != 0).filter(|b| b.is_ascii_graphic()).map(|&b| b as char).collect()
    }
}

/// The two settings this app edits on a v1 servo. Like the v2 settings, only fields that differ from what was read
/// are written, so a byte nobody touched keeps its exact original value (byte 0x0C would otherwise be normalised).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct V1Edits {
    pub sensitivity: V1Sensitivity,
    pub soft_start: bool,
}

impl V1Edits {
    pub fn from_block(b: &V1Block) -> V1Edits {
        V1Edits { sensitivity: b.sensitivity(), soft_start: b.soft_start() }
    }

    /// The block to write: `block` with only the fields that differ from `baseline` changed.
    pub fn apply(&self, block: &V1Block, baseline: &V1Edits) -> V1Block {
        let mut out = block.clone();
        if self.sensitivity != baseline.sensitivity {
            out.set_sensitivity(self.sensitivity);
        }
        if self.soft_start != baseline.soft_start {
            out.set_soft_start(self.soft_start);
        }
        out
    }

    /// How many fields differ from `baseline`.
    pub fn changed(&self, baseline: &V1Edits) -> usize {
        (self.sensitivity != baseline.sensitivity) as usize + (self.soft_start != baseline.soft_start) as usize
    }
}

// ---- client --------------------------------------------------------------------------------------------------

/// The v1 protocol over any link.
pub struct V1Client<L: ProgrammerLink> {
    pub link: L,
    last_reply: Option<Instant>,
}

impl<L: ProgrammerLink> V1Client<L> {
    pub fn new(link: L) -> Self {
        Self { link, last_reply: None }
    }

    /// Every request goes through here: it keeps [`REQUEST_GAP`] after the previous reply.
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, timeout: Duration) -> Result<Vec<u8>> {
        if let Some(t) = self.last_reply {
            let wait = REQUEST_GAP.saturating_sub(t.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
        }
        let r = self.link.exchange(frame, is_reply, timeout);
        self.last_reply = Some(Instant::now());
        r
    }

    /// One chunk request; a refusal (status not zero) is an error with a message for the user.
    fn chunk(&mut self, frame: &[u8], offset: u8, count: u8) -> Result<Vec<u8>> {
        let r = self.exchange(frame, &|r| is_chunk_response(r, offset, count), T)?;
        if r[1] != 0x01 || r[2] != 0 {
            return Err(Error::Protocol(format!(
                "The v1 programmer refused the request (status 0x{:02X}). Unplug the servo and plug it back in, then read again.",
                r[2]
            )));
        }
        Ok(r)
    }

    pub fn description(&self) -> String {
        self.link.description()
    }

    /// The v1 start-up: only the hello (the stock v1 program sends no `0xB0` init).
    pub fn handshake(&mut self) -> Result<()> {
        self.exchange(&hello_frame(), &is_hello_reply, T)?;
        Ok(())
    }

    /// `None` when the programmer reports no servo (status 0xFA). An error means the programmer itself did not answer.
    pub fn try_read_identity(&mut self) -> Result<Option<V1Identity>> {
        let r = self.exchange(&identity_frame(), &is_identity_response, Duration::from_millis(1500))?;
        if r[2] == 0xFA {
            return Ok(None);
        }
        Ok(Some(V1Identity { raw: [r[5], r[6], r[7], r[8]] }))
    }

    /// Reads the 95-byte block in the stock program's two chunks.
    pub fn read_block(&mut self) -> Result<V1Block> {
        let mut data = Vec::with_capacity(BLOCK_SIZE);
        for (offset, count) in CHUNKS {
            let r = self.chunk(&read_frame(offset, count), offset, count)?;
            data.extend_from_slice(&r[5..5 + count as usize]);
        }
        V1Block::new(&data)
    }

    /// Writes the whole block in two chunks, as the stock program does, and requires each echo to match what was sent.
    /// Every write reprograms the servo's settings: call it on explicit user action only.
    pub fn write_block(&mut self, block: &V1Block) -> Result<()> {
        for (offset, count) in CHUNKS {
            let data = &block.bytes()[offset as usize..offset as usize + count as usize];
            let r = self.chunk(&write_frame(offset, data)?, offset, count)?;
            if &r[5..5 + count as usize] != data {
                return Err(Error::Protocol(format!("The servo did not confirm the settings at offset 0x{offset:02X}.")));
            }
        }
        Ok(())
    }
}

// ---- simulated v1 programmer + servo -------------------------------------------------------------------------

/// Block read from a real v1 servo in the capture (`SA81BHMW`; Sensitivity Ultra High, Soft Start off).
pub const CAPTURED_BLOCK_HEX: &str = "3b d0 0b f6 fa fa 80 ff 00 3c 00 50 10 00 00 eb 0a ff ff ff 24 1c 18 14 19 00 3c 00 3c 00 3c 00 00 00 00 00 \
01 81 c0 00 50 00 50 00 50 00 00 00 0f 0a 16 00 00 96 32 78 50 50 64 23 e3 00 00 00 53 41 38 31 42 48 4d 57 00 00 00 00 00 00 00 00 \
00 00 00 00 00 00 00 00 00 00 00 00 00 00 01";

/// Answers like the v1 programmer did in the capture. Unknown commands get no matching reply (a timeout).
pub struct SimulatedV1Device {
    block: [u8; BLOCK_SIZE],
    pub servo_present: bool,
    pub write_count: u32,
    pub frames_seen: Vec<Vec<u8>>,
    last_reply: Option<Instant>,
    /// Set when a request comes within 20 ms of the previous reply: like the real programmer, every settings request is
    /// then refused (status 0x02) until the servo is re-plugged (`replug`).
    pub link_broken: bool,
}

impl Default for SimulatedV1Device {
    fn default() -> Self {
        Self::new()
    }
}

impl SimulatedV1Device {
    pub fn new() -> Self {
        let mut block = [0u8; BLOCK_SIZE];
        block.copy_from_slice(&from_hex(CAPTURED_BLOCK_HEX).expect("valid hex"));
        Self { block, servo_present: true, write_count: 0, frames_seen: Vec::new(), last_reply: None, link_broken: false }
    }

    pub fn block(&self) -> V1Block {
        V1Block::new(&self.block).expect("size")
    }

    /// Unplug the servo and plug it back in: clears a broken link.
    pub fn replug(&mut self) {
        self.link_broken = false;
    }

    fn handle(&mut self, f: &[u8]) -> Vec<u8> {
        let mut r = [0u8; FRAME_LEN];
        r[0] = REPORT_ID;
        r[1] = 0x01;
        match f[1] {
            cmd::HELLO => {
                r[4] = f[4];
                r[5] = 0x01;
            }
            cmd::IDENTITY => {
                if self.servo_present {
                    r[3] = 0x01;
                    r[4] = 0x01;
                    r[5..9].copy_from_slice(&[0x03, 0x21, 0x01, 0x08]);
                } else {
                    r[2] = 0xFA;
                    r[4] = 0x01;
                }
            }
            cmd::READ_BLOCK | cmd::WRITE_BLOCK if self.link_broken && self.servo_present => {
                // seen on real hardware after a request that came too soon
                r[2] = 0x02;
                r[3] = f[3];
                r[4] = f[4];
            }
            cmd::READ_BLOCK | cmd::WRITE_BLOCK => {
                let (off, count) = (f[3] as usize, f[4] as usize);
                if !self.servo_present || off + count > BLOCK_SIZE {
                    // captured without a servo: the request comes back with status 0x02
                    r[..5].copy_from_slice(&[REPORT_ID, f[1], 0x02, f[3], f[4]]);
                } else {
                    if f[1] == cmd::WRITE_BLOCK {
                        self.block[off..off + count].copy_from_slice(&f[5..5 + count]);
                        if off == 0 {
                            self.write_count += 1;
                        }
                    }
                    r[3] = f[3];
                    r[4] = f[4];
                    r[5..5 + count].copy_from_slice(&self.block[off..off + count]);
                }
            }
            _ => r[1] = 0xFF,
        }
        r.to_vec()
    }
}

impl ProgrammerLink for SimulatedV1Device {
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, _timeout: Duration) -> Result<Vec<u8>> {
        self.frames_seen.push(frame.to_vec());
        if self.last_reply.is_some_and(|t| t.elapsed() < Duration::from_millis(20)) {
            self.link_broken = true;
        }
        let reply = self.handle(frame);
        self.last_reply = Some(Instant::now());
        if is_reply(&reply) {
            Ok(reply)
        } else {
            Err(Error::Timeout("simulated v1 programmer sent an unexpected reply".into()))
        }
    }

    fn description(&self) -> String {
        "simulated v1 programmer".into()
    }

    fn generation(&self) -> Generation {
        Generation::V1
    }
}
