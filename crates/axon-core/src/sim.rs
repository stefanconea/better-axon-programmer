//! A programmer plus servo that live in memory, answering raw frames the way the real hardware does as far as we
//! have recorded it. It sits behind the same [`ProgrammerLink`] as the USB link, so the real client code (and the
//! flasher) are exercised end to end by tests and by the app's simulator mode.

use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use rand::Rng as _;

use crate::config::BLOCK_SIZE;
use crate::error::{Error, Result};
use crate::frame::{cmd, from_hex, FRAME_LEN, REPORT_ID};
use crate::link::ProgrammerLink;
use crate::pulse;
use crate::telemetry::ControlSource;
use crate::update::frames as uf;

/// Block read from a real MAX MK2 (model MAXMK2, firmware AISV112208, date 2025/08/20).
pub const REAL_MAXMK2_HEX: &str = "3e 78 19 48 f0 2f f8 78 fa fa ff dc ca 73 52 34 68 88 dc 0a 23 90 00 00 12 00 01 00 14 00 14 00 \
30 30 30 30 2a 2a 2a 2a 2a 2a 2a 2a 14 08 19 4d 41 58 4d 4b 32 2a 2a 2a 2a 2a 2a";

pub struct SimulatedDevice {
    block: [u8; BLOCK_SIZE],
    /// Set to false to simulate unplugging the servo from the programmer.
    pub servo_present: bool,
    /// Who is driving the (simulated) signal. Starts with the joystick, as the real programmer does.
    pub source: ControlSource,
    pub current_pulse: u16,
    /// Raw 12-bit current reading reported in telemetry (about 0.03 A when idle). Tests and the simulator UI can change it.
    pub load_adc: u16,
    /// Number of settings writes (each is a flash erase/program cycle on a real servo).
    pub write_count: u32,
    /// Auto Level of the (simulated) sweep, 0 = Manual.
    pub auto_level: u8,
    sweep_started: std::time::Instant,

    // ---- bootloader side ----
    pub bootloader_version: String,
    pub bootloader_id: String,
    /// True after the "pulse off" frame. Data frames are garbled without it, like the real programmer was.
    pub pulse_off: bool,
    device_stream: [u8; uf::REGION_LEN],
    key: Option<[u8; uf::REGION_LEN]>,
    erased_pages: HashSet<u16>,
    /// Virtual flash content (address to byte).
    pub flash: BTreeMap<u16, u8>,
    pub finished: bool,
    pub frames_seen: usize,
    /// Fault injection: number of data acks to corrupt (the host should retry and recover).
    pub corrupt_next_acks: u32,
}

impl Default for SimulatedDevice {
    fn default() -> Self {
        Self::new()
    }
}

impl SimulatedDevice {
    pub fn new() -> Self {
        let mut block = [0u8; BLOCK_SIZE];
        block.copy_from_slice(&from_hex(REAL_MAXMK2_HEX).expect("valid hex"));
        let mut stream = [0u8; uf::REGION_LEN];
        rand::thread_rng().fill(&mut stream[..]);
        Self {
            block,
            servo_present: true,
            source: ControlSource::Joystick,
            current_pulse: pulse::NEUTRAL_US,
            load_adc: 40,
            write_count: 0,
            auto_level: 0,
            sweep_started: std::time::Instant::now(),
            bootloader_version: "V0.3".into(),
            bootloader_id: "0822".into(),
            pulse_off: false,
            device_stream: stream,
            key: None,
            erased_pages: HashSet::new(),
            flash: BTreeMap::new(),
            finished: false,
            frames_seen: 0,
            corrupt_next_acks: 0,
        }
    }

    pub fn block(&self) -> &[u8; BLOCK_SIZE] {
        &self.block
    }

    /// Simulates pressing the joystick on the programmer. Like the real one (seen by the user on hardware), a press
    /// toggles who drives the servo: from the laptop it takes control back; from the joystick it hands control to the
    /// laptop by itself (no command from the software), output at 1500 us.
    pub fn press_joystick(&mut self) {
        self.auto_level = 0;
        if self.source == ControlSource::Laptop || self.source == ControlSource::ZeroSet {
            self.source = ControlSource::Joystick;
        } else {
            self.source = ControlSource::Laptop;
            self.current_pulse = pulse::NEUTRAL_US;
        }
    }

    /// Simulates the programmer's hidden zero mode: the servo's neutral (bytes 0x17..0x18) is changed by the programmer
    /// itself, the output goes back to 1500 us and telemetry byte 15 becomes 0x83.
    pub fn joystick_set_zero(&mut self, neutral: i16) {
        let b = neutral.to_le_bytes();
        self.block[0x16] = b[0];
        self.block[0x17] = b[1];
        self.source = ControlSource::ZeroSet;
        self.current_pulse = pulse::NEUTRAL_US;
        self.auto_level = 0;
    }

    fn reply_header() -> [u8; FRAME_LEN] {
        let mut r = [0u8; FRAME_LEN];
        r[0] = REPORT_ID;
        r[1] = 0x01;
        r
    }

    fn handle(&mut self, f: &[u8]) -> Vec<u8> {
        let mut r = Self::reply_header();
        match f[1] {
            cmd::HELLO => {
                r[5..15].copy_from_slice(&[0x22, 0x00, 0xDE, 0x02, 0xB4, 0x07, 0xED, 0x07, 0xF5, 0x0C]);
            }
            cmd::INIT => {
                r[4] = cmd::INIT;
            }
            cmd::IDENTITY => {
                r[4] = cmd::IDENTITY;
                if self.servo_present {
                    r[2] = 0x22;
                    r[3] = 0x22;
                    r[5..9].copy_from_slice(&[0x34, 0x11, 0x22, 0x08]);
                } else {
                    r[1] = 0xFA;
                    r[3] = 0x22;
                }
            }
            cmd::READ_BLOCK => {
                if self.servo_present {
                    r[4] = f[4];
                    r[5..5 + BLOCK_SIZE].copy_from_slice(&self.block);
                } else {
                    r = [0u8; FRAME_LEN];
                    r[..5].copy_from_slice(&[REPORT_ID, 0xCD, 0x02, 0x00, 0x3B]);
                }
            }
            cmd::WRITE_BLOCK => {
                // Same limit as the firmware: only addresses 0x01..=0x2C are writable.
                let count = (f[4] as usize).min(44);
                if self.servo_present {
                    self.block[..count].copy_from_slice(&f[5..5 + count]);
                    self.write_count += 1;
                }
                r[4] = f[4];
                r[5..5 + count].copy_from_slice(&f[5..5 + count]);
            }
            cmd::TELEMETRY => {
                r[4] = cmd::TELEMETRY;
                let pulse = if self.auto_level > 0 {
                    // triangle wave between 1000 and 2000 us; higher levels run faster (the real range is unknown)
                    let period = 8.0 / self.auto_level as f32;
                    let phase = (self.sweep_started.elapsed().as_secs_f32() / period).fract();
                    let tri = if phase < 0.5 { phase * 4.0 - 1.0 } else { 3.0 - phase * 4.0 };
                    (1500.0 + tri * 500.0) as u16
                } else if self.source == ControlSource::Joystick {
                    (1515i32 + rand::thread_rng().gen_range(-3..=3)) as u16
                } else {
                    self.current_pulse
                };
                r[5..7].copy_from_slice(&pulse.to_be_bytes());
                // voltage reading 0x03E4 = 4.81 V; current grows as the output moves away from centre (visible in the app)
                let swing = (pulse as i32 - pulse::NEUTRAL_US as i32).unsigned_abs() as u16;
                let adc = self.load_adc + swing / 2;
                r[9..11].copy_from_slice(&0x03E4u16.to_be_bytes());
                r[13..15].copy_from_slice(&adc.to_be_bytes());
                r[15] = match self.source {
                    ControlSource::Laptop => 1,
                    ControlSource::Joystick => 2,
                    ControlSource::ZeroSet => 0x83,
                    ControlSource::Unknown => 0,
                };
                r[16] = 3;
            }
            cmd::AUTO_SWEEP => {
                r[4] = cmd::AUTO_SWEEP;
                let level = if f[2] == 0x81 {
                    let period = u16::from_be_bytes([f[3], f[4]]);
                    pulse::AUTO_PERIODS.iter().position(|&p| p == period).map_or(0, |i| i as u8 + 1)
                } else {
                    0
                };
                self.auto_level = level;
                self.sweep_started = std::time::Instant::now();
            }
            cmd::SET_PULSE => {
                let v = u16::from_be_bytes([f[5], f[6]]);
                if self.source == ControlSource::Laptop {
                    self.current_pulse = pulse::clamp(v as i32);
                }
                r[3] = 0xFF;
                r[5..7].copy_from_slice(&f[5..7]);
            }
            cmd::PULSE_SETUP => {
                if f[3] == 0 && f[4] == 0 && f[5] == 0 && f[6] == 0 {
                    self.pulse_off = true; // first two values zero: "pulse off", frees the signal wire
                } else {
                    self.pulse_off = false;
                    self.auto_level = 0;
                    self.source = ControlSource::Laptop;
                    self.current_pulse = pulse::NEUTRAL_US;
                }
                r[3..15].copy_from_slice(&f[3..15]);
            }
            uf::ENTER => {
                r[3] = 0x01;
                r[4] = uf::ENTER;
                r[5..9].copy_from_slice(self.bootloader_version.as_bytes());
                r[9] = u8::from_str_radix(&self.bootloader_id[..2], 16).unwrap_or(0);
                r[10] = u8::from_str_radix(&self.bootloader_id[2..], 16).unwrap_or(0);
                self.finished = false;
                self.key = None;
                self.erased_pages.clear();
            }
            uf::CHALLENGE => {
                // The real device answers with a stream of its own; the key is challenge XOR that stream.
                r[3] = f[3];
                r[4] = f[4];
                let mut key = [0u8; uf::REGION_LEN];
                for i in 0..uf::REGION_LEN {
                    r[5 + i] = self.device_stream[i];
                    key[i] = f[3 + i] ^ self.device_stream[i];
                }
                self.key = Some(key);
            }
            uf::DATA => return self.handle_data(f),
            uf::FINISH => {
                self.finished = true;
                r[3..8].copy_from_slice(&f[3..8]);
            }
            _ => {}
        }
        r.to_vec()
    }

    fn handle_data(&mut self, f: &[u8]) -> Vec<u8> {
        let mut ack = f.to_vec();
        ack[1] = 0x01;
        ack[2] = 0x00;
        let key = match (self.key, self.pulse_off) {
            (Some(k), true) => k,
            _ => {
                ack[5] = 0x9C; // signal wire busy: garbage ack, like the real programmer without the pulse-off step
                return ack;
            }
        };

        let mut plain = [0u8; uf::REGION_LEN];
        for i in 0..uf::REGION_LEN {
            plain[i] = f[3 + i] ^ key[i];
        }

        let mut answer = 0xEEu8;
        if plain[0] == uf::ERASE_MARKER {
            let page = u16::from_be_bytes([plain[1], plain[2]]);
            self.erased_pages.insert(page >> 9);
            for a in page..page.saturating_add(0x200) {
                self.flash.remove(&a);
            }
            answer = uf::ERASE_ACK;
        } else if plain[0] == uf::RECORD_MARKER {
            let len = plain[1] as usize;
            if len <= 16 {
                let raw = &plain[1..1 + len + 5];
                let sum = raw.iter().fold(0u8, |a, &b| a.wrapping_add(b));
                let addr = u16::from_be_bytes([raw[1], raw[2]]);
                let last = addr as usize + len.max(1) - 1;
                if sum == 0 && self.erased_pages.contains(&(addr >> 9)) && self.erased_pages.contains(&((last >> 9) as u16)) {
                    for i in 0..len {
                        self.flash.insert(addr + i as u16, raw[4 + i]);
                    }
                    answer = raw[len + 4];
                }
            }
        }
        if self.corrupt_next_acks > 0 {
            self.corrupt_next_acks -= 1;
            answer ^= 0xFF;
        }
        ack[5] = answer;
        ack
    }
}

impl ProgrammerLink for SimulatedDevice {
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, _timeout: Duration) -> Result<Vec<u8>> {
        self.frames_seen += 1;
        let reply = self.handle(frame);
        if is_reply(&reply) {
            Ok(reply)
        } else {
            Err(Error::Timeout("simulated device sent an unexpected reply".into()))
        }
    }

    fn description(&self) -> String {
        "Simulated MAX MK2".to_string()
    }

    fn as_simulated(&mut self) -> Option<&mut SimulatedDevice> {
        Some(self)
    }
}
