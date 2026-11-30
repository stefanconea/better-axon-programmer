//! The servo settings block: addresses 0x01..=0x3B (59 bytes). Address = frame byte index - 4, so `raw[0]` is
//! address 0x01. Only fields verified in docs/hid-protocol.md are decoded; every other byte is preserved
//! byte for byte so a read-modify-write never loses data.

use crate::error::{Error, Result};
use crate::frame::from_hex;

pub const BLOCK_SIZE: usize = 59;

pub const WRITABLE_SIZE: usize = 44;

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

    pub fn at(&self, address: usize) -> u8 {
        self.raw[address - 1]
    }

    pub fn set(&mut self, address: usize, value: u8) {
        self.raw[address - 1] = value;
    }

    pub fn to_write_data(&self) -> [u8; WRITABLE_SIZE] {
        let mut d = [0u8; WRITABLE_SIZE];
        d.copy_from_slice(&self.raw[..WRITABLE_SIZE]);
        d
    }

    pub fn damping(&self) -> u8 {
        self.at(0x02)
    }

    pub fn set_damping(&mut self, v: u8) {
        self.set(0x02, v)
    }

    pub fn sensitivity(&self) -> Option<Sensitivity> {
        Sensitivity::from_raw(self.at(0x03))
    }

    pub fn set_sensitivity(&mut self, s: Sensitivity) {
        self.set(0x03, s.raw())
    }

    pub fn pwm_power_raw(&self) -> u8 {
        self.at(0x07)
    }

    pub fn pwm_power_percent(&self) -> f64 {
        round_to(self.pwm_power_raw() as f64 * 100.0 / 255.0, 1)
    }

    pub fn set_pwm_power_percent(&mut self, percent: f64) {
        let raw = (percent * 255.0 / 100.0).round().clamp(0.0, 255.0) as u8;
        self.set(0x07, raw)
    }

    pub fn soft_start_raw(&self) -> u8 {
        self.at(0x0B)
    }

    pub fn soft_start_level(&self) -> Option<u8> {
        match self.soft_start_raw() {
            n @ 1..=10 => Some(n),
            0xFF => Some(11),
            _ => None,
        }
    }

    pub fn set_soft_start_level(&mut self, level: u8) {
        let level = level.clamp(1, 11);
        self.set(0x0B, if level == 11 { 0xFF } else { level });
    }

    pub fn over_load_percent(&self, level: usize) -> f64 {
        assert!((1..=3).contains(&level));
        round_to(self.at(0x0C + level) as f64 * 100.0 / 255.0, 0)
    }

    pub fn over_load_seconds(&self, level: usize) -> f64 {
        assert!((1..=3).contains(&level));
        round_to(self.at(0x0F + level) as f64 / 13.0, 1)
    }

    pub const OVER_LOAD_PERCENT_MIN: f64 = 10.0;

    pub const OVER_LOAD_PERCENT_MAX: f64 = 100.0;

    pub const OVER_LOAD_SECONDS_MIN: f64 = 0.5;

    pub const OVER_LOAD_SECONDS_MAX: f64 = 19.5;

    pub fn set_over_load_percent(&mut self, level: usize, percent: f64) {
        assert!((1..=3).contains(&level));
        let p = percent.clamp(Self::OVER_LOAD_PERCENT_MIN, Self::OVER_LOAD_PERCENT_MAX);
        self.set(0x0C + level, (p * 255.0 / 100.0).round() as u8);
    }

    pub fn set_over_load_seconds(&mut self, level: usize, seconds: f64) {
        assert!((1..=3).contains(&level));
        let s = seconds.clamp(Self::OVER_LOAD_SECONDS_MIN, Self::OVER_LOAD_SECONDS_MAX);
        self.set(0x0F + level, (s * 13.0).round() as u8);
    }

    pub fn right_range(&self) -> u8 {
        self.at(0x09)
    }

    pub fn set_right_range(&mut self, v: i32) {
        self.set(0x09, clamp_range(v))
    }

    pub fn left_range(&self) -> u8 {
        self.at(0x0A)
    }

    pub fn set_left_range(&mut self, v: i32) {
        self.set(0x0A, clamp_range(v))
    }

    pub fn neutral(&self) -> i16 {
        i16::from_le_bytes([self.at(0x17), self.at(0x18)])
    }

    pub fn set_neutral(&mut self, v: i16) {
        let b = v.to_le_bytes();
        self.set(0x17, b[0]);
        self.set(0x18, b[1]);
    }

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

    pub fn startup_beep(&self) -> bool {
        self.at(0x1B) & 0x01 != 0
    }

    pub fn set_startup_beep(&mut self, on: bool) {
        let b = self.at(0x1B);
        self.set(0x1B, if on { b | 0x01 } else { b & !0x01 });
    }

    pub fn min_power(&self) -> u8 {
        self.at(0x08)
    }

    pub fn set_min_power(&mut self, value: u8) {
        self.set(0x08, value);
    }

    pub fn sys_amp(&self) -> u8 {
        self.at(0x01)
    }

    pub fn set_sys_amp(&mut self, value: u8) {
        self.set(0x01, value);
    }

    pub fn serial(&self) -> String {
        self.ascii(0x21, 12)
    }

    pub fn model(&self) -> String {
        self.ascii(0x30, 12).trim_end_matches(['*', '#']).to_string()
    }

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
