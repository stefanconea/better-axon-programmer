//! v1 servos: the older Axon servos, programmed by the stock "AXON PROGRAMMING SOFTWARE v1" through their own USB
//! programmer (VID 0x0471, PID 0x13AA; the v2 / MK2 programmer is VID 0x0473).
//!
//! Sources, kept apart on purpose:
//! * **captured** (Frida, stock v1 program on a real v1 programmer and servo, `docs/captures/v1-read-write.txt`): the
//!   frames. Same 64-byte report-4 family as v2, but a different hello (`04 91 00 00 20`, no `0xB0` init), a
//!   different identity reply, and a 95-byte settings block read and written in two chunks (59 bytes at offset 0,
//!   36 bytes at offset 0x3B).
//! * **read from the stock v1 program's code** (disassembled; its "block -> window" routine at 0x404B28 and its
//!   "window -> block" routine at 0x405518): what the bytes mean, for every setting of the stock v1 window; see
//!   [`V1Settings`] for each field's bytes and rule. For example Sensitivity: byte 0x0C = (position + 1) << 4 (the stock
//!   window labels that slider "Deadband:", but its handler shows "Sensitivity: ..."); Soft Start: bit 0x10 of 0x25.
//!
//! Only settings that were changed are re-encoded; every other byte is sent back exactly as it was read.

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

    /// The firmware text the stock v1 program shows (`"V%.2X%.2X%.2X"` of the three bytes after the kind byte, read from its
    /// code): `V210108` for the captured Max servo. Like the v2's `AISV112208`.
    pub fn firmware(&self) -> String {
        format!("V{:02X}{:02X}{:02X}", self.raw[1], self.raw[2], self.raw[3])
    }

    /// Which servo answered. The AGF programmer software (`agfproggramer.exe`, read from its code) picks the settings
    /// layout from the first of these bytes when the third is 0x01: 0x03 = Axon v1 (95-byte block), 0x33 = AGFRC
    /// (43-byte block). Other values are servos neither program's layout here covers.
    pub fn kind(&self) -> V1Kind {
        match (self.raw[0], self.raw[2]) {
            (0x03, 0x01) => V1Kind::Axon,
            (0x04, 0x01) => V1Kind::AxonCr,
            (0x33, 0x01) => V1Kind::Agfrc,
            (k, _) => V1Kind::Other(k),
        }
    }
}

/// The servo behind a v1 programmer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V1Kind {
    /// Axon v1 servo: the 95-byte block of [`V1Block`] (identity `03 21 01 08` on the captured servo).
    Axon,
    /// An Axon v1 servo with the CR Mode (continuous rotation) firmware: identity `04 02 01 08` on a Mini after flashing
    /// `Axon_Mini_CR_Mode.sfw`. The stock v1 program reads it with the same 95-byte block, so it is handled like [`V1Kind::Axon`]
    /// (the values have other defaults; what a CR servo does with each is not known).
    AxonCr,
    /// AGFRC servo: the 43-byte block of [`AgfBlock`] (identity `33 32 01 02` on the probed servo).
    Agfrc,
    /// Anything else (first identity byte shown).
    Other(u8),
}

// ---- AGFRC servos (through the v1 programmer) ------------------------------------------------------------------

/// Size of an AGFRC servo's settings block. The AGF program reads it in one request, `04 cd 00 00 2b`; asking for
/// more (the Axon v1's 59-byte chunk) is answered with status 0x04 (seen on the real servo).
pub const AGF_BLOCK_SIZE: usize = 0x2B;

/// How much of it the AGF program writes: bytes 0x00..0x18, in one frame `04 cb 00 00 18 <24 bytes>`, echoed back with
/// status 0 (captured, `docs/captures/agfrc-read-write.txt`). A 43-byte write was refused (status 0x02) on the real
/// servo, after which the programmer lost it until it was re-plugged. Every setting the app offers lives in these bytes.
/// Byte 0x19 (outside them) counts writes: it went 03 -> 04 after one.
pub const AGF_WRITE_SIZE: usize = 0x18;

/// An AGFRC servo's settings block. Laid out like the first 43 bytes of the v2 (MK2) block (byte `i` here
/// is v2 address `i + 1`): the AGF program's own read routine for this servo (0x4084b8) reads the same bytes and bits
/// as the v2 stock program for damping, PWM power, soft start, ranges, neutral, signal type, inversion, lose signal and
/// Over Load. The one difference: Sensitivity is a plain number, 5..=100 in the AGF window, not one of v2's four presets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgfBlock {
    bytes: [u8; AGF_BLOCK_SIZE],
}

impl AgfBlock {
    pub fn new(data: &[u8]) -> Result<AgfBlock> {
        let bytes: [u8; AGF_BLOCK_SIZE] = data
            .get(..AGF_BLOCK_SIZE)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| Error::Protocol(format!("AGFRC settings block needs {AGF_BLOCK_SIZE} bytes, got {}", data.len())))?;
        Ok(AgfBlock { bytes })
    }

    pub fn bytes(&self) -> &[u8; AGF_BLOCK_SIZE] {
        &self.bytes
    }

    /// The same bytes as a v2 block (zero-filled past byte 42), for the v2 accessors. Fields the AGFRC block does not
    /// have (v2 model name, serial, date) come out empty there and must not be used.
    pub fn as_v2(&self) -> crate::config::ConfigBlock {
        let mut raw = [0u8; crate::config::BLOCK_SIZE];
        raw[..AGF_BLOCK_SIZE].copy_from_slice(&self.bytes);
        crate::config::ConfigBlock::new(&raw).expect("size")
    }

    /// Sensitivity as the AGF program shows it: byte 0x02 is its slider position (5..=100).
    pub fn sensitivity(&self) -> u8 {
        self.bytes[0x02]
    }

    /// Printable text at 0x22..0x2A (`A50BHLW*` on the probed servo; probably its model), trailing `*` removed.
    pub fn name(&self) -> String {
        let t: String = self.bytes[0x22..0x2A].iter().take_while(|&&b| b != 0).filter(|b| b.is_ascii_graphic()).map(|&b| b as char).collect();
        t.trim_end_matches('*').to_string()
    }
}

/// AGF window's Sensitivity slider limits (its form: Min 5, Max 100).
pub const AGF_SENSITIVITY_LIMITS: (u8, u8) = (5, 100);

/// The editable settings of an AGFRC servo: the v2 settings (same bytes and encodings, compared field by field with the
/// AGF program's write routine at 0x40ad80) plus Sensitivity as the plain byte 0x02. Only fields that differ from what
/// was read are written; every other byte of the 43 keeps its value (bytes the AGF program also writes but this app
/// does not offer, such as 0x00, 0x18 and 0x19, are never touched).
///
/// One small difference from the AGF program: Over Load time is stored as seconds x 13 here (the v2 rule) and as
/// seconds x 12.987 by the AGF program, so a changed time can land one step (0.08 s) apart.
#[derive(Clone, Debug, PartialEq)]
pub struct AgfSettings {
    pub common: crate::settings::EditableSettings,
    pub sensitivity: u8,
}

impl AgfSettings {
    pub fn from_block(b: &AgfBlock) -> AgfSettings {
        AgfSettings { common: crate::settings::EditableSettings::from_block(&b.as_v2()), sensitivity: b.sensitivity() }
    }

    /// The block to write: `block` with only the changed fields re-encoded.
    pub fn apply(&self, block: &AgfBlock, baseline: &AgfSettings) -> AgfBlock {
        let mut v2 = block.as_v2();
        self.common.apply(&mut v2, &baseline.common);
        let mut out = AgfBlock::new(&v2.raw()[..AGF_BLOCK_SIZE]).expect("size");
        if self.sensitivity != baseline.sensitivity {
            out.bytes[0x02] = self.sensitivity.clamp(AGF_SENSITIVITY_LIMITS.0, AGF_SENSITIVITY_LIMITS.1);
        }
        out
    }

    /// How many settings differ from `baseline`.
    pub fn changed(&self, baseline: &AgfSettings) -> usize {
        let (a, b) = (&self.common, &baseline.common);
        [
            self.sensitivity != baseline.sensitivity,
            a.damping != b.damping,
            a.pwm_power != b.pwm_power,
            a.inversion != b.inversion,
            a.soft_start != b.soft_start,
            a.signal_type != b.signal_type,
            a.lose_signal != b.lose_signal,
            a.startup_beep != b.startup_beep,
            a.left_range != b.left_range,
            a.right_range != b.right_range,
            a.neutral != b.neutral,
            a.over_load_seconds != b.over_load_seconds,
            a.over_load_percent != b.over_load_percent,
        ]
        .iter()
        .filter(|&&c| c)
        .count()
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

    /// The servo's model name, printable text from 0x40 with the `*` padding removed (`SA33****` on a Mini, `SA81BHMW` on a Max); the firmware files carry the same
    /// name in their first line (`@0801SA33`), which is what the stock program compares before it flashes.
    pub fn model(&self) -> String {
        self.bytes[0x40..].iter().take_while(|&&b| (0x20..0x7F).contains(&b)).map(|&b| b as char).collect::<String>().trim_end_matches(|c: char| c == '*' || c == ' ').to_string()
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

    /// Inversion bit (0x25 bit 0x02). To change it, use [`V1Settings`], which also flips bit 0x01 as the stock program does.
    pub fn inversion(&self) -> bool {
        self.bytes[FLAGS_ADDR] & INVERSION_BIT != 0
    }

    /// Printable text stored at 0x40.. (`SA81BHMW` on the captured servo; probably its model / name, unconfirmed).
    pub fn name(&self) -> String {
        self.bytes[0x40..0x50].iter().take_while(|&&b| b != 0).filter(|b| b.is_ascii_graphic()).map(|&b| b as char).collect()
    }
}

/// "Lose PPM Protection": what the servo does when the signal is lost. Bits 0x60 of byte 0x25, from the stock code:
/// none = Release, 0x40 = Keep Position, 0x40 | 0x20 = Go Neutral Position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V1LosePpm {
    Release,
    KeepPosition,
    GoNeutral,
}

impl V1LosePpm {
    pub const ALL: [V1LosePpm; 3] = [V1LosePpm::Release, V1LosePpm::KeepPosition, V1LosePpm::GoNeutral];

    pub fn label(self) -> &'static str {
        match self {
            V1LosePpm::Release => "Release",
            V1LosePpm::KeepPosition => "Keep Position",
            V1LosePpm::GoNeutral => "Go Neutral Position",
        }
    }

    fn from_flags(f: u8) -> V1LosePpm {
        match (f & 0x40 != 0, f & 0x20 != 0) {
            (false, _) => V1LosePpm::Release,
            (true, false) => V1LosePpm::KeepPosition,
            (true, true) => V1LosePpm::GoNeutral,
        }
    }

    fn apply(self, f: &mut u8) {
        match self {
            V1LosePpm::Release => *f &= 0x9F,
            V1LosePpm::KeepPosition => *f = (*f & 0xDF) | 0x40,
            V1LosePpm::GoNeutral => *f |= 0x60,
        }
    }
}

/// The input pulse range in standard mode. The stock window keeps this slider hidden, so this app shows it but does not
/// offer it for editing; bytes 0..=3 are timing values the stock code writes for each position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V1PpmRange {
    /// 500~2500 us: `3B D0 0B F6` (the captured servo)
    Wide,
    /// 900~2100 us: `32 3E 15 88`
    Medium,
    /// 1100~1900 us: `2D 75 1A 51`
    Narrow,
}

impl V1PpmRange {
    pub fn label(self) -> &'static str {
        match self {
            V1PpmRange::Wide => "500~2500 us",
            V1PpmRange::Medium => "900~2100 us",
            V1PpmRange::Narrow => "1100~1900 us",
        }
    }

    fn bytes(self) -> [u8; 4] {
        match self {
            V1PpmRange::Wide => [0x3B, 0xD0, 0x0B, 0xF6],
            V1PpmRange::Medium => [0x32, 0x3E, 0x15, 0x88],
            V1PpmRange::Narrow => [0x2D, 0x75, 0x1A, 0x51],
        }
    }

    /// The stock reading: (byte0 * 256 + byte1) * 0.16326531 is the top of the range in us; > 2450 wide, > 2005 medium.
    fn from_bytes(b0: u8, b1: u8) -> V1PpmRange {
        let top = (b0 as u32 * 256 + b1 as u32) as f64 * 0.163_265_306_122_448_97;
        if top > 2450.0 {
            V1PpmRange::Wide
        } else if top > 2005.0 {
            V1PpmRange::Medium
        } else {
            V1PpmRange::Narrow
        }
    }
}

/// Input signal: standard PPM (with its range), Narrow Band or SANWA SSR (the stock window's two check boxes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum V1Signal {
    Standard(V1PpmRange),
    /// Byte 0x25 bit 0x08, bytes 0..=3 = `19 1F 0A C4`; the stock window shows "PPM Range: 450~1050 us".
    NarrowBand,
    /// Byte 0x25 bit 0x04, bytes 0..=3 = `0B 3E 03 1C`; the stock window shows "PPM Range: 130~470 us".
    SanwaSsr,
}

impl V1Signal {
    pub fn label(self) -> String {
        match self {
            V1Signal::Standard(r) => format!("Standard ({})", r.label()),
            V1Signal::NarrowBand => "Narrow Band (450~1050 us)".into(),
            V1Signal::SanwaSsr => "SANWA SSR (130~470 us)".into(),
        }
    }

    fn from_block(b: &[u8; BLOCK_SIZE]) -> V1Signal {
        let f = b[FLAGS_ADDR];
        if f & 0x08 != 0 {
            V1Signal::NarrowBand
        } else if f & 0x04 != 0 {
            V1Signal::SanwaSsr
        } else {
            V1Signal::Standard(V1PpmRange::from_bytes(b[0], b[1]))
        }
    }

    /// As the stock code, except that choosing one of Narrow Band / SANWA SSR also clears the other's bit (the stock
    /// code only sets its own; its window never has both ticked).
    fn apply(self, b: &mut [u8; BLOCK_SIZE]) {
        let (bits, timing) = match self {
            V1Signal::NarrowBand => (0x08, [0x19, 0x1F, 0x0A, 0xC4]),
            V1Signal::SanwaSsr => (0x04, [0x0B, 0x3E, 0x03, 0x1C]),
            V1Signal::Standard(r) => (0x00, r.bytes()),
        };
        b[FLAGS_ADDR] = (b[FLAGS_ADDR] & 0xF3) | bits;
        b[0..4].copy_from_slice(&timing);
    }
}

/// One Over Load protection level: the power it limits to and after how long.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct V1OverloadLevel {
    /// 29..=100 % in the stock window; stored as round(percent * 255 / 100).
    pub power_pct: f32,
    /// 0..=10.5 s in the stock window; stored as round(seconds * 9.8039216), read back as byte * 0.102 s.
    pub time_s: f32,
}

impl V1OverloadLevel {
    fn from_bytes(power: u8, time: u8) -> V1OverloadLevel {
        V1OverloadLevel { power_pct: power as f32 * 100.0 / 255.0, time_s: time as f32 * 0.102 }
    }

    fn to_bytes(self) -> (u8, u8) {
        let p = (self.power_pct as f64 * 255.0 / 100.0).round_ties_even().clamp(0.0, 255.0) as u8;
        let t = (self.time_s as f64 * 9.803_921_568_627_452).round_ties_even().clamp(0.0, 255.0) as u8;
        (p, t)
    }
}

/// Every setting the stock v1 window edits, decoded as its code does. Only fields that differ from what was read are
/// written back, each with the stock code's own rule; bytes nobody touched keep their exact original values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct V1Settings {
    pub sensitivity: V1Sensitivity,
    pub soft_start: bool,
    /// Byte 0x25 bit 0x02. When it changes the stock code also flips bit 0x01 (seen in the capture: 0x81 -> 0x82).
    pub inversion: bool,
    /// "Range" / "Servo Angle", 1..=255: bytes 4 and 5 (both written, read from 4).
    pub range: u8,
    /// "Middle Position" / "Servo Neutral", -127..=127: byte 6 = value + 0x80.
    pub neutral: i8,
    /// "Max Power", 100..=255 (shown as value * 100 / 255 %): bytes 0x11, 0x12, 0x13, and 0x0F = value - 20.
    pub max_power: u8,
    /// "Damping Factor", 50..=600: big-endian at 0x0A, 0x27, 0x29 and 0x2B.
    pub damping: u16,
    pub lose_ppm: V1LosePpm,
    pub signal: V1Signal,
    /// "Over Load Protection": byte 0x25 bit 0x80.
    pub overload: bool,
    /// Levels 1..=3: power at 0x35 / 0x37 / 0x39, time at 0x36 / 0x38 / 0x3A.
    pub levels: [V1OverloadLevel; 3],
}

pub const RANGE_LIMITS: (u8, u8) = (1, 255);
pub const NEUTRAL_LIMITS: (i8, i8) = (-127, 127);
pub const MAX_POWER_LIMITS: (u8, u8) = (100, 255);
pub const DAMPING_LIMITS: (u16, u16) = (50, 600);
pub const LEVEL_POWER_LIMITS: (f32, f32) = (29.0, 100.0);
pub const LEVEL_TIME_LIMITS: (f32, f32) = (0.0, 10.5);

impl V1Settings {
    pub fn from_block(block: &V1Block) -> V1Settings {
        let b = &block.bytes;
        let f = b[FLAGS_ADDR];
        // the stock reading takes power / damping from the second copy when byte 0x26 bit 0x40 is set
        let second = b[0x26] & 0x40 != 0;
        let (pwr, damp) = if second { (b[0x13], (b[0x27], b[0x28])) } else { (b[0x12], (b[0x0A], b[0x0B])) };
        V1Settings {
            sensitivity: V1Sensitivity::from_raw(b[SENSITIVITY_ADDR]),
            soft_start: f & SOFT_START_BIT != 0,
            inversion: f & INVERSION_BIT != 0,
            range: b[4],
            neutral: (b[6] as i16 - 0x80).clamp(-127, 127) as i8,
            max_power: pwr,
            damping: u16::from_be_bytes([damp.0, damp.1]),
            lose_ppm: V1LosePpm::from_flags(f),
            signal: V1Signal::from_block(b),
            overload: f & 0x80 != 0,
            levels: [0, 1, 2].map(|i| V1OverloadLevel::from_bytes(b[0x35 + 2 * i], b[0x36 + 2 * i])),
        }
    }

    /// The block to write: `block` with only the fields that differ from `baseline` changed.
    pub fn apply(&self, block: &V1Block, baseline: &V1Settings) -> V1Block {
        let mut out = block.clone();
        let b = &mut out.bytes;
        if self.sensitivity != baseline.sensitivity {
            b[SENSITIVITY_ADDR] = self.sensitivity.to_raw();
        }
        if self.soft_start != baseline.soft_start {
            set_bit(&mut b[FLAGS_ADDR], SOFT_START_BIT, self.soft_start);
        }
        if self.inversion != baseline.inversion {
            set_bit(&mut b[FLAGS_ADDR], INVERSION_BIT, self.inversion);
            b[FLAGS_ADDR] ^= 0x01;
        }
        if self.range != baseline.range {
            let r = self.range.max(RANGE_LIMITS.0);
            b[4] = r;
            b[5] = r;
        }
        if self.neutral != baseline.neutral {
            b[6] = (self.neutral.clamp(NEUTRAL_LIMITS.0, NEUTRAL_LIMITS.1) as i16 + 0x80) as u8;
        }
        if self.max_power != baseline.max_power {
            let p = self.max_power.max(MAX_POWER_LIMITS.0);
            b[0x11] = p;
            b[0x12] = p;
            b[0x13] = p;
            b[0x0F] = p.wrapping_sub(20);
        }
        if self.damping != baseline.damping {
            let [hi, lo] = self.damping.clamp(DAMPING_LIMITS.0, DAMPING_LIMITS.1).to_be_bytes();
            for at in [0x0A, 0x27, 0x29, 0x2B] {
                b[at] = hi;
                b[at + 1] = lo;
            }
        }
        if self.lose_ppm != baseline.lose_ppm {
            self.lose_ppm.apply(&mut b[FLAGS_ADDR]);
        }
        if self.signal != baseline.signal {
            self.signal.apply(b);
        }
        if self.overload != baseline.overload {
            set_bit(&mut b[FLAGS_ADDR], 0x80, self.overload);
        }
        for i in 0..3 {
            if self.levels[i] != baseline.levels[i] {
                let mut l = self.levels[i];
                l.power_pct = l.power_pct.clamp(LEVEL_POWER_LIMITS.0, LEVEL_POWER_LIMITS.1);
                l.time_s = l.time_s.clamp(LEVEL_TIME_LIMITS.0, LEVEL_TIME_LIMITS.1);
                let (p, t) = l.to_bytes();
                b[0x35 + 2 * i] = p;
                b[0x36 + 2 * i] = t;
            }
        }
        out
    }

    /// How many settings differ from `baseline` (each Over Load level counts as one).
    pub fn changed(&self, baseline: &V1Settings) -> usize {
        let s = self;
        let b = baseline;
        [
            s.sensitivity != b.sensitivity,
            s.soft_start != b.soft_start,
            s.inversion != b.inversion,
            s.range != b.range,
            s.neutral != b.neutral,
            s.max_power != b.max_power,
            s.damping != b.damping,
            s.lose_ppm != b.lose_ppm,
            s.signal != b.signal,
            s.overload != b.overload,
            s.levels[0] != b.levels[0],
            s.levels[1] != b.levels[1],
            s.levels[2] != b.levels[2],
        ]
        .iter()
        .filter(|&&c| c)
        .count()
    }
}

/// The settings the stock v1 program offers for a servo with the CR Mode firmware (identity type `04`): its second tab shows only
/// **PWM Power**, **ProPTL** and **Inversion** (read from its code: `0x4054A0` fills the tab from the block, `0x406248` writes it back).
/// PWM Power is byte 0x12 (`n / 255` as a percentage), ProPTL is byte 0x36 shown in tenths of a second (slider 0..=255, so 0.0..25.5 s),
/// Inversion is bit 0x02 of byte 0x25 (written together with the opposite value of bit 0x01, as in Servo Mode). Nothing else is
/// written for a CR servo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct V1CrSettings {
    pub max_power: u8,
    /// Raw byte 0x36, in tenths of a second.
    pub ptl: u8,
    pub inversion: bool,
}

impl V1CrSettings {
    pub fn from_block(block: &V1Block) -> V1CrSettings {
        let b = &block.bytes;
        V1CrSettings { max_power: b[0x12], ptl: b[0x36], inversion: b[FLAGS_ADDR] & INVERSION_BIT != 0 }
    }

    /// The block to write: `block` with only the fields that differ from `baseline` changed, exactly the bytes the stock program
    /// writes for a CR servo.
    pub fn apply(&self, block: &V1Block, baseline: &V1CrSettings) -> V1Block {
        let mut out = block.clone();
        let b = &mut out.bytes;
        if self.max_power != baseline.max_power {
            b[0x12] = self.max_power.max(MAX_POWER_LIMITS.0);
        }
        if self.ptl != baseline.ptl {
            b[0x36] = self.ptl;
        }
        if self.inversion != baseline.inversion {
            set_bit(&mut b[FLAGS_ADDR], INVERSION_BIT, self.inversion);
            b[FLAGS_ADDR] ^= 0x01;
        }
        out
    }

    pub fn changed(&self, baseline: &V1CrSettings) -> usize {
        [self.max_power != baseline.max_power, self.ptl != baseline.ptl, self.inversion != baseline.inversion].iter().filter(|&&c| c).count()
    }

    pub fn ptl_seconds(&self) -> f32 {
        self.ptl as f32 / 10.0
    }
}

fn set_bit(byte: &mut u8, bit: u8, on: bool) {
    if on {
        *byte |= bit;
    } else {
        *byte &= !bit;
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

    /// Reads an AGFRC servo's 43-byte block in one request, as the AGF program does.
    pub fn read_agf_block(&mut self) -> Result<AgfBlock> {
        let count = AGF_BLOCK_SIZE as u8;
        let r = self.chunk(&read_frame(0x00, count), 0x00, count)?;
        AgfBlock::new(&r[5..5 + AGF_BLOCK_SIZE])
    }

    /// Writes an AGFRC servo exactly as the AGF program does (captured): bytes 0x00..0x18 in one frame
    /// `04 cb 00 00 18 <24 bytes>`, whose echo must match; then reads the block back and requires those 24 bytes to
    /// match (the rest is not written; byte 0x19, a write counter, changes on every write).
    pub fn write_agf_block(&mut self, block: &AgfBlock) -> Result<()> {
        let n = AGF_WRITE_SIZE;
        let data = &block.bytes()[..n];
        let r = self.chunk(&write_frame(0x00, data)?, 0x00, n as u8)?;
        if &r[5..5 + n] != data {
            return Err(Error::Protocol("The servo did not confirm the new settings (its echo differs).".into()));
        }
        let back = self.read_agf_block()?;
        let diff: Vec<String> = (0..n)
            .filter(|&i| back.bytes[i] != block.bytes[i])
            .map(|i| format!("0x{i:02X}: wrote {:02X}, reads {:02X}", block.bytes[i], back.bytes[i]))
            .collect();
        if !diff.is_empty() {
            return Err(Error::Protocol(format!("The servo did not keep the new settings ({}).", diff.join("; "))));
        }
        Ok(())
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
    /// `Some` = an AGFRC servo with this 43-byte block instead of the Axon v1 servo.
    agf: Option<[u8; AGF_BLOCK_SIZE]>,
    /// The bootloader side, for testing the firmware update (docs/captures/v1-firmware-update-hid.txt).
    pub boot: V1Bootloader,
}

/// A simulated v1 bootloader: enter, challenge, erase, records, finish, with the reply layouts seen on the real programmer.
pub struct V1Bootloader {
    pub id: String,
    /// True after the enter frame, until the finish frame.
    pub active: bool,
    pub finished: bool,
    /// Pages (address >> 9) erased in this session.
    pub erased_pages: std::collections::BTreeSet<u16>,
    /// Flash bytes written in this session, by address.
    pub flash: std::collections::BTreeMap<u16, u8>,
    key: Option<[u8; 22]>,
    /// The 22 bytes the device answers a challenge with (the real one differs per session; this one is the captured stream).
    pub device_stream: [u8; 22],
    /// Every data frame's tail (bytes 25..) must be zero, as the stock software sends it. Counts frames that were not.
    pub nonzero_tails: usize,
}

impl Default for V1Bootloader {
    fn default() -> Self {
        let stream = from_hex("a5b4c3d2e1f0ffa4b3c2d1e0effea3b2c1d0dfeefda2").expect("valid hex");
        let mut device_stream = [0u8; 22];
        device_stream.copy_from_slice(&stream);
        Self {
            id: "0801".into(),
            active: false,
            finished: false,
            erased_pages: Default::default(),
            flash: Default::default(),
            key: None,
            device_stream,
            nonzero_tails: 0,
        }
    }
}

/// Block read from a real AGFRC servo through the v1 programmer (probe, `04 cd 00 00 2b`).
pub const PROBED_AGF_BLOCK_HEX: &str = "3e8c1c48f02ff064828208dcca735234689cdc0a69900000000301010101011c031841353042484c572aff";

impl Default for SimulatedV1Device {
    fn default() -> Self {
        Self::new()
    }
}

impl SimulatedV1Device {
    pub fn new() -> Self {
        let mut block = [0u8; BLOCK_SIZE];
        block.copy_from_slice(&from_hex(CAPTURED_BLOCK_HEX).expect("valid hex"));
        Self { block, servo_present: true, write_count: 0, frames_seen: Vec::new(), last_reply: None, link_broken: false, agf: None, boot: V1Bootloader::default() }
    }

    pub fn block(&self) -> V1Block {
        V1Block::new(&self.block).expect("size")
    }

    /// The simulated AGFRC servo's block (`None` for the Axon v1 servo).
    pub fn agf_block(&self) -> Option<AgfBlock> {
        self.agf.map(|a| AgfBlock::new(&a).expect("size"))
    }

    /// The same programmer with the probed AGFRC servo plugged in.
    pub fn agfrc() -> Self {
        let mut d = Self::new();
        let mut a = [0u8; AGF_BLOCK_SIZE];
        a.copy_from_slice(&from_hex(PROBED_AGF_BLOCK_HEX).expect("valid hex"));
        d.agf = Some(a);
        d
    }

    /// Unplug the servo and plug it back in: clears a broken link.
    pub fn replug(&mut self) {
        self.link_broken = false;
    }

    /// An erase or record frame in the bootloader: decrypt with the session key, apply, answer with the echo and the ack byte.
    fn boot_data(&mut self, f: &[u8]) -> Vec<u8> {
        use crate::update::frames as uf;
        let key = self.boot.key.expect("key");
        if f[3 + uf::REGION_LEN..].iter().any(|&b| b != 0) {
            self.boot.nonzero_tails += 1;
        }
        let mut ack = f.to_vec();
        ack[1] = 0x01;
        ack[2] = 0x00;
        let mut plain = [0u8; uf::REGION_LEN];
        for i in 0..uf::REGION_LEN {
            plain[i] = f[3 + i] ^ key[i];
        }
        let mut answer = 0xEEu8;
        if plain[0] == uf::ERASE_MARKER {
            let page = u16::from_be_bytes([plain[1], plain[2]]);
            self.boot.erased_pages.insert(page >> 9);
            for a in page..page.saturating_add(0x200) {
                self.boot.flash.remove(&a);
            }
            answer = uf::ERASE_ACK;
        } else if plain[0] == uf::RECORD_MARKER && (plain[1] as usize) <= 16 {
            let len = plain[1] as usize;
            let raw = &plain[1..1 + len + 5];
            let addr = u16::from_be_bytes([raw[1], raw[2]]);
            let last = addr as usize + len.max(1) - 1;
            let sum = raw.iter().fold(0u8, |a, &b| a.wrapping_add(b));
            if sum == 0 && self.boot.erased_pages.contains(&(addr >> 9)) && self.boot.erased_pages.contains(&((last >> 9) as u16)) {
                for i in 0..len {
                    self.boot.flash.insert(addr + i as u16, raw[4 + i]);
                }
                answer = raw[len + 4];
            }
        }
        ack[5] = answer;
        ack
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
                    let id = if self.agf.is_some() { [0x33, 0x32, 0x01, 0x02] } else { [0x03, 0x21, 0x01, 0x08] };
                    r[5..9].copy_from_slice(&id);
                } else {
                    r[2] = 0xFA;
                    r[4] = 0x01;
                }
            }
            crate::update::frames::ENTER => {
                let id = &self.boot.id;
                r[3] = 0x01;
                r[4] = 0x02;
                r[5..9].copy_from_slice(b"V0.3");
                r[9] = u8::from_str_radix(&id[..2], 16).unwrap_or(0);
                r[10] = u8::from_str_radix(&id[2..], 16).unwrap_or(0);
                self.boot.active = true;
                self.boot.finished = false;
                self.boot.key = None;
                self.boot.erased_pages.clear();
                self.boot.flash.clear();
            }
            crate::update::frames::CHALLENGE if self.boot.active => {
                r[3] = f[3];
                r[4] = f[4];
                let mut key = [0u8; 22];
                for i in 0..22 {
                    r[5 + i] = self.boot.device_stream[i];
                    key[i] = f[3 + i] ^ self.boot.device_stream[i];
                }
                self.boot.key = Some(key);
            }
            crate::update::frames::DATA if self.boot.active && self.boot.key.is_some() => return self.boot_data(f),
            crate::update::frames::FINISH if self.boot.active => {
                self.boot.active = false;
                self.boot.finished = true;
                r[3..6].copy_from_slice(&f[3..6]);
            }
            cmd::READ_BLOCK | cmd::WRITE_BLOCK if self.link_broken && self.servo_present => {
                // seen on real hardware after a request that came too soon
                r[2] = 0x02;
                r[3] = f[3];
                r[4] = f[4];
            }
            cmd::READ_BLOCK if self.servo_present && self.agf.is_some() && !self.link_broken => {
                // as probed: a read that fits the 43 bytes is answered normally; a larger one with status 0x04 and the
                // block from its start (whatever the offset)
                let a = self.agf.expect("agf");
                let count = (f[4] as usize).min(FRAME_LEN - 5);
                r[3] = f[3];
                r[4] = f[4];
                if f[3] != 0 || count > AGF_BLOCK_SIZE {
                    r[2] = 0x04;
                }
                let n = count.min(AGF_BLOCK_SIZE);
                r[5..5 + n].copy_from_slice(&a[..n]);
            }
            cmd::WRITE_BLOCK if self.servo_present && self.agf.is_some() => {
                // as on the real servo: the AGF program's 24-byte write is stored, echoed, and counted in byte 0x19;
                // a longer one (the app's first try, 43 bytes) is refused with status 0x02 and the link breaks
                let count = f[4] as usize;
                r[3] = f[3];
                r[4] = f[4];
                if f[3] == 0 && count <= AGF_WRITE_SIZE {
                    let a = self.agf.as_mut().expect("agf");
                    a[..count].copy_from_slice(&f[5..5 + count]);
                    a[0x19] = a[0x19].wrapping_add(1);
                    r[5..5 + count].copy_from_slice(&f[5..5 + count]);
                    self.write_count += 1;
                } else {
                    r[2] = 0x02;
                    self.link_broken = true;
                }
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
        let update = (crate::update::frames::ENTER..=crate::update::frames::FINISH).contains(&frame[1]);
        if !update && self.last_reply.is_some_and(|t| t.elapsed() < Duration::from_millis(20)) {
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
