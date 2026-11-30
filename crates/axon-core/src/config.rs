//! The servo settings block: addresses 0x01..=0x3B (59 bytes). Address = frame byte index - 4, so `raw[0]` is
//! address 0x01. Only fields verified in docs/hid-protocol.md are decoded; every other byte is preserved
//! byte for byte so a read-modify-write never loses data.

use crate::error::{Error, Result};
use crate::frame::from_hex;

/// Bytes a read returns (cmd 0xCD).
pub const BLOCK_SIZE: usize = 59;
/// Bytes the firmware accepts in a write (cmd 0xCB): addresses 0x01..=0x2C.
pub const WRITABLE_SIZE: usize = 44;
/// The stock window clamps both ranges to this span (a zeroed block shows as the minimum).
pub const RANGE_MIN: u8 = 10;
pub const RANGE_MAX: u8 = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sensitivity {
    Low,
    Medium,
    High,
    UltraHigh,
}

impl Sensitivity {
    pub const ALL: [Sensitivity; 4] = [Sensitivity::Low, Sensitivity::Medium, Sensitivity::High, Sensitivity::UltraHigh];

    /// Byte stored at address 0x03.
    pub fn raw(self) -> u8 {
        match self {
            Sensitivity::Low => 0x96,
            Sensitivity::Medium => 0x64,
            Sensitivity::High => 0x32,
            Sensitivity::UltraHigh => 0x19,
        }
    }

    pub fn from_raw(b: u8) -> Option<Sensitivity> {
        Self::ALL.into_iter().find(|s| s.raw() == b)
    }

    pub fn label(self) -> &'static str {
        match self {
            Sensitivity::Low => "Low",
            Sensitivity::Medium => "Medium",
            Sensitivity::High => "High",
            Sensitivity::UltraHigh => "Ultra High",
        }
    }
}

/// Radio system the input is set for. `Standard` = neither fast mode selected (both flag bits clear).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalType {
    Standard,
    FutabaSr,
    SanwaSr,
    FutabaUr,
}

impl SignalType {
    pub const ALL: [SignalType; 4] = [SignalType::Standard, SignalType::FutabaSr, SignalType::SanwaSr, SignalType::FutabaUr];
    pub fn label(self) -> &'static str {
        match self {
            SignalType::Standard => "Standard",
            SignalType::FutabaSr => "FUTABA SR",
            SignalType::SanwaSr => "SANWA SR",
            SignalType::FutabaUr => "FUTABA UR",
        }
    }
}

/// Behaviour when the input signal is lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoseSignal {
    Release,
    KeepPosition,
    GoNeutral,
}

impl LoseSignal {
    pub const ALL: [LoseSignal; 3] = [LoseSignal::Release, LoseSignal::KeepPosition, LoseSignal::GoNeutral];
    pub fn label(self) -> &'static str {
        match self {
            LoseSignal::Release => "Release",
            LoseSignal::KeepPosition => "Keep Position",
            LoseSignal::GoNeutral => "Go Neutral Position",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigBlock {
    raw: [u8; BLOCK_SIZE],
}

impl ConfigBlock {
    pub fn new(raw: &[u8]) -> Result<Self> {
        let raw: [u8; BLOCK_SIZE] = raw
            .try_into()
            .map_err(|_| Error::Protocol(format!("settings block must be {BLOCK_SIZE} bytes, got {}", raw.len())))?;
        Ok(Self { raw })
    }

    pub fn from_hex(s: &str) -> Result<Self> {
        Self::new(&from_hex(s)?)
    }

    pub fn raw(&self) -> &[u8; BLOCK_SIZE] {
        &self.raw
    }

    /// Byte at a settings address (1-based, as in the spec).
    pub fn at(&self, address: usize) -> u8 {
        self.raw[address - 1]
    }

    pub fn set(&mut self, address: usize, value: u8) {
        self.raw[address - 1] = value;
    }

    /// The 44 bytes the firmware accepts for a write.
    pub fn to_write_data(&self) -> [u8; WRITABLE_SIZE] {
        let mut d = [0u8; WRITABLE_SIZE];
        d.copy_from_slice(&self.raw[..WRITABLE_SIZE]);
        d
    }

    // ---- verified fields ---------------------------------------------------------------------

    pub fn damping(&self) -> u8 {
        self.at(0x02)
    }
    pub fn set_damping(&mut self, v: u8) {
        self.set(0x02, v)
    }

    /// `None` when the byte is not one of the four known values (custom firmware).
    pub fn sensitivity(&self) -> Option<Sensitivity> {
        Sensitivity::from_raw(self.at(0x03))
    }
    pub fn set_sensitivity(&mut self, s: Sensitivity) {
        self.set(0x03, s.raw())
    }

    pub fn pwm_power_raw(&self) -> u8 {
        self.at(0x07)
    }
    /// Percent with one decimal, e.g. 97.3 for 0xF8.
    pub fn pwm_power_percent(&self) -> f64 {
        round_to(self.pwm_power_raw() as f64 * 100.0 / 255.0, 1)
    }
    pub fn set_pwm_power_percent(&mut self, percent: f64) {
        let raw = (percent * 255.0 / 100.0).round().clamp(0.0, 255.0) as u8;
        self.set(0x07, raw)
    }

    /// The raw Soft Start byte at address 0x0B.
    pub fn soft_start_raw(&self) -> u8 {
        self.at(0x0B)
    }

    /// Soft Start level 1..=11, as the stock program codes it (read from its own code): levels 1..=10 are stored as
    /// the level itself, **Level 11 is stored as 0xFF**. Anything else (0, or 11..=254) is not a value the stock window
    /// can produce, so it is reported as `None` and never silently mapped.
    pub fn soft_start_level(&self) -> Option<u8> {
        match self.soft_start_raw() {
            n @ 1..=10 => Some(n),
            0xFF => Some(11),
            _ => None,
        }
    }

    /// Sets Soft Start to level 1..=11 (clamped).
    pub fn set_soft_start_level(&mut self, level: u8) {
        let level = level.clamp(1, 11);
        self.set(0x0B, if level == 11 { 0xFF } else { level });
    }

    /// Over Load protection, level 1..=3. Percent = byte/255, time = byte/13 seconds.
    pub fn over_load_percent(&self, level: usize) -> f64 {
        assert!((1..=3).contains(&level));
        round_to(self.at(0x0C + level) as f64 * 100.0 / 255.0, 0)
    }
    pub fn over_load_seconds(&self, level: usize) -> f64 {
        assert!((1..=3).contains(&level));
        round_to(self.at(0x0F + level) as f64 / 13.0, 1)
    }

    /// Smallest Over Load percent we will write. The stock window shows 10% for a zeroed block.
    pub const OVER_LOAD_PERCENT_MIN: f64 = 10.0;
    pub const OVER_LOAD_PERCENT_MAX: f64 = 100.0;
    /// Over Load time limits we will write, in seconds. The byte holds seconds x 13, so 255 is about 19.6 s. The stock
    /// window's own limits are not known; values seen are 4.0, 5.0, 8.0 and 10.5 s.
    pub const OVER_LOAD_SECONDS_MIN: f64 = 0.5;
    pub const OVER_LOAD_SECONDS_MAX: f64 = 19.5;

    /// Sets Over Load percent of level 1..=3 (stored as percent x 255 / 100), clamped to 10..=100.
    pub fn set_over_load_percent(&mut self, level: usize, percent: f64) {
        assert!((1..=3).contains(&level));
        let p = percent.clamp(Self::OVER_LOAD_PERCENT_MIN, Self::OVER_LOAD_PERCENT_MAX);
        self.set(0x0C + level, (p * 255.0 / 100.0).round() as u8);
    }

    /// Sets Over Load time of level 1..=3 (stored as seconds x 13), clamped to 0.5..=19.5 s.
    pub fn set_over_load_seconds(&mut self, level: usize, seconds: f64) {
        assert!((1..=3).contains(&level));
        let s = seconds.clamp(Self::OVER_LOAD_SECONDS_MIN, Self::OVER_LOAD_SECONDS_MAX);
        self.set(0x0F + level, (s * 13.0).round() as u8);
    }

    /// Right range, address 0x09 (the stock window's "R").
    pub fn right_range(&self) -> u8 {
        self.at(0x09)
    }
    pub fn set_right_range(&mut self, v: i32) {
        self.set(0x09, clamp_range(v))
    }
    /// Left range, address 0x0A (the stock window's "L").
    pub fn left_range(&self) -> u8 {
        self.at(0x0A)
    }
    pub fn set_left_range(&mut self, v: i32) {
        self.set(0x0A, clamp_range(v))
    }

    /// Centre ("Neutral") offset: signed 16-bit little-endian at 0x17..=0x18 (`fe ff` = -2).
    pub fn neutral(&self) -> i16 {
        i16::from_le_bytes([self.at(0x17), self.at(0x18)])
    }
    pub fn set_neutral(&mut self, v: i16) {
        let b = v.to_le_bytes();
        self.set(0x17, b[0]);
        self.set(0x18, b[1]);
    }

    /// Flags byte at 0x15. Bit 0 is inversion; the other bits are only partly understood.
    pub fn flags(&self) -> u8 {
        self.at(0x15)
    }
    pub fn inversion(&self) -> bool {
        self.flags() & 0x01 != 0
    }
    pub fn set_inversion(&mut self, on: bool) {
        let f = self.flags();
        self.set(0x15, if on { f | 0x01 } else { f & !0x01 });
    }

    /// Radio system the servo input is set for (stock window's FUTABA SR / SANWA SR / FUTABA UR buttons).
    /// Decoded from bytes 0x15 (bits 4 and 7) and 0x13, as the stock program writes them. `None` when the bits are a
    /// combination the stock window cannot produce (both set, or bit 7 set with a 0x13 that is neither `0xDC` nor `0x8F`).
    pub fn signal_type(&self) -> Option<SignalType> {
        let f = self.flags();
        match (f & 0x10 != 0, f & 0x80 != 0) {
            (false, false) => Some(SignalType::Standard),
            (true, false) => Some(SignalType::FutabaSr),
            (false, true) => match self.at(0x13) {
                0xDC => Some(SignalType::SanwaSr),
                0x8F => Some(SignalType::FutabaUr),
                _ => None,
            },
            (true, true) => None,
        }
    }
    /// Same bits the stock program sets. SANWA SR writes 0x13 = 0xDC, FUTABA UR writes 0x13 = 0x8F; the others leave 0x13.
    pub fn set_signal_type(&mut self, t: SignalType) {
        let f = self.flags() & !(0x10 | 0x80);
        match t {
            SignalType::Standard => self.set(0x15, f),
            SignalType::FutabaSr => self.set(0x15, f | 0x10),
            SignalType::SanwaSr => {
                self.set(0x15, f | 0x80);
                self.set(0x13, 0xDC);
            }
            SignalType::FutabaUr => {
                self.set(0x15, f | 0x80);
                self.set(0x13, 0x8F);
            }
        }
    }

    /// What the servo does when the input signal is lost (stock "Lose PPM" dropdown): bits 6 and 3 of 0x15.
    /// `None` for bit 6 clear with bit 3 set, which the stock window never writes.
    pub fn lose_signal(&self) -> Option<LoseSignal> {
        match (self.flags() & 0x40 != 0, self.flags() & 0x08 != 0) {
            (false, false) => Some(LoseSignal::Release),
            (true, false) => Some(LoseSignal::KeepPosition),
            (true, true) => Some(LoseSignal::GoNeutral),
            (false, true) => None,
        }
    }
    pub fn set_lose_signal(&mut self, m: LoseSignal) {
        let f = self.flags() & !(0x40 | 0x08);
        self.set(0x15, match m {
            LoseSignal::Release => f,
            LoseSignal::KeepPosition => f | 0x40,
            LoseSignal::GoNeutral => f | 0x48,
        });
    }

    /// Startup beep: bit 0 of byte 0x1B (stock speaker icon).
    pub fn startup_beep(&self) -> bool {
        self.at(0x1B) & 0x01 != 0
    }
    pub fn set_startup_beep(&mut self, on: bool) {
        let b = self.at(0x1B);
        self.set(0x1B, if on { b | 0x01 } else { b & !0x01 });
    }

    // ---- manufacturer-restricted settings ------------------------------------------------------

    /// MinPower, address 0x08: a raw byte 0..=255 with no known scaling or meaning. Restricted by the manufacturer (the
    /// stock program hides it behind a licence). Nothing but the GUI's Manufacturer section may call
    /// [`ConfigBlock::set_min_power`], and only after the user has gone through its warnings.
    pub fn min_power(&self) -> u8 {
        self.at(0x08)
    }
    pub fn set_min_power(&mut self, value: u8) {
        self.set(0x08, value);
    }

    /// SysAmp, address 0x01: a raw byte 0..=255 with no known scaling or meaning. Restricted like MinPower.
    pub fn sys_amp(&self) -> u8 {
        self.at(0x01)
    }
    pub fn set_sys_amp(&mut self, value: u8) {
        self.set(0x01, value);
    }

    // ---- identity slots ----------------------------------------------------------------------

    /// Serial slot 0x21..=0x2C. Unprogrammed bytes are `*`. Writable by the firmware.
    pub fn serial(&self) -> String {
        self.ascii(0x21, 12)
    }

    /// Model slot at 0x30 (read only on the device), with the `*` / `#` filler removed.
    pub fn model(&self) -> String {
        self.ascii(0x30, 12).trim_end_matches(['*', '#']).to_string()
    }

    /// Manufacture date at 0x2D..=0x2F: day, month, 2-digit year (read only). `(year, month, day)`.
    pub fn manufacture_date(&self) -> Option<(i32, u32, u32)> {
        let (d, m, y) = (self.at(0x2D) as u32, self.at(0x2E) as u32, 2000 + self.at(0x2F) as i32);
        if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
            return None;
        }
        Some((y, m, d))
    }

    fn ascii(&self, address: usize, count: usize) -> String {
        self.raw[address - 1..address - 1 + count].iter().map(|&b| b as char).collect()
    }
}

fn clamp_range(v: i32) -> u8 {
    v.clamp(RANGE_MIN as i32, RANGE_MAX as i32) as u8
}

fn round_to(v: f64, decimals: i32) -> f64 {
    let p = 10f64.powi(decimals);
    (v * p).round() / p
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}
