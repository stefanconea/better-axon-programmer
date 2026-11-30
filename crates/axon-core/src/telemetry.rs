//! Decoded 0xAF status reply: output pulse, control source, supply voltage and current.

use crate::frame::is_telemetry;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlSource {
    Unknown,

    Laptop,

    Joystick,

    ZeroSet,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Telemetry {
    pub output_pulse_us: u16,

    pub source: ControlSource,

    pub voltage_v: f32,

    pub current_a: f32,

    pub power_good: bool,
}

pub const MAX_CURRENT_A: f32 = 5.0;

impl Telemetry {
    pub fn parse(r: &[u8]) -> Option<Telemetry> {
        if r.len() < 17 || !is_telemetry(r) {
            return None;
        }
        let source = match r[15] {
            1 => ControlSource::Laptop,
            2 => ControlSource::Joystick,
            0x83 => ControlSource::ZeroSet,
            _ => ControlSource::Unknown,
        };
        let adc = |hi: u8, lo: u8| (hi as f32 * 256.0 + lo as f32) / 4096.0 * 3.3;
        let voltage_v = adc(r[9], r[10]) * 5.99;
        let mut current_a = adc(r[13], r[14]) / 0.6;
        if current_a < 0.08 {
            current_a = 0.0;
        }
        if current_a > MAX_CURRENT_A {
            current_a = MAX_CURRENT_A;
        }
        Some(Telemetry { output_pulse_us: u16::from_be_bytes([r[5], r[6]]), source, voltage_v, current_a, power_good: r[16] == 3 })
    }

    pub fn power_w(&self) -> f32 {
        self.voltage_v * self.current_a
    }
}

pub fn ammeter_angle_deg(current_a: f32) -> f32 {
    -53.0 + current_a.clamp(0.0, MAX_CURRENT_A) * 21.2
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PeakTracker {
    pub peak_current_a: f32,

    pub peak_power_w: f32,
}

impl PeakTracker {
    pub fn update(&mut self, t: &Telemetry) {
        self.peak_current_a = self.peak_current_a.max(t.current_a);
        self.peak_power_w = self.peak_power_w.max(t.power_w());
    }

    pub fn reset(&mut self) {
        *self = PeakTracker::default();
    }
}
