//! Decoded 0xAF status reply: output pulse, control source, supply voltage and current.
//!
//! The voltage and current formulas are taken from the stock program's own code (its poll handler), not guessed:
//! * voltage = (byte9 x 256 + byte10) / 4096 x 3.3 x 5.99   (a 12-bit reading, 3.3 V reference, 5.99 divider)
//! * current = (byte13 x 256 + byte14) / 4096 x 3.3 / 0.6 amps; below 0.08 A it shows 0 and it is capped at 5 A
//! * the green "power" dot beside the voltage is lit when byte 16 equals 3
//! * the ammeter needle sits at -53 + current x 21.2 degrees
//!
//! Checked against 44,551 recorded frames: the voltage is 4.83 V typical (3.5 to 4.9 V), as the stock window shows.

use crate::frame::is_telemetry;

/// Who is driving the servo signal. Byte 15 of the telemetry reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlSource {
    Unknown,
    /// Software / USB position control.
    Laptop,
    /// The joystick on the programmer.
    Joystick,
    /// Byte 15 = 0x83: the programmer's hidden "set the servo's zero" joystick mode (hold the joystick down). Seen on
    /// the real programmer: during the mode the byte stays 0x02 while the servo is steered; when the new zero is stored
    /// (the servo's neutral, bytes 0x17..0x18, changes and the output goes back to 1500 us) it becomes 0x83 and stays so.
    ZeroSet,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Telemetry {
    /// The pulse the programmer is driving right now: the joystick value, or the last SET_PULSE value once the
    /// laptop has control. Bytes 5..=6, big-endian.
    pub output_pulse_us: u16,
    pub source: ControlSource,
    /// Output (supply) voltage in volts, from bytes 9..=10.
    pub voltage_v: f32,
    /// Current in amps, from bytes 13..=14, after the stock program's 0.08 A dead zone and 5 A cap.
    pub current_a: f32,
    /// The stock window's green dot beside the voltage: byte 16 equals 3.
    pub power_good: bool,
}

/// Ammeter range: 0 A at -53 degrees, 5 A at +53 degrees.
pub const MAX_CURRENT_A: f32 = 5.0;

impl Telemetry {
    /// Layout: `04 01 00 00 AF [5..6]=pulse [9..10]=voltage [13..14]=current [15]=source [16]=power flag`.
    /// Bytes 7..8, 11..12 and 17..18 vary too but are not decoded.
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

    /// Instantaneous power in watts (voltage x current), as the stock window computes it.
    pub fn power_w(&self) -> f32 {
        self.voltage_v * self.current_a
    }
}

/// Where the ammeter needle points, in degrees from straight up (-53 at 0 A, +53 at 5 A).
pub fn ammeter_angle_deg(current_a: f32) -> f32 {
    -53.0 + current_a.clamp(0.0, MAX_CURRENT_A) * 21.2
}

/// The stock window's "Peak Current" and "Peak Power": the largest values seen so far.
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
