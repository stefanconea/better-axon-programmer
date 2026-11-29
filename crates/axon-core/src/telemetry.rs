//! Decoded 0xAF status reply. Observed with the stock program: the output pulse and the control source.

use crate::frame::is_telemetry;

/// Who is driving the servo signal. Byte 15 of the telemetry reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlSource {
    Unknown,
    /// Software / USB position control.
    Laptop,
    /// The joystick on the programmer.
    Joystick,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Telemetry {
    /// The pulse the programmer is driving right now: the joystick value, or the last SET_PULSE value once the
    /// laptop has control. Bytes 5..=6, big-endian.
    pub output_pulse_us: u16,
    pub source: ControlSource,
}

impl Telemetry {
    /// Layout: `04 01 00 00 AF [5..6]=pulse (BE) ... [15]=source flag`. Other bytes vary with servo load; not decoded.
    pub fn parse(r: &[u8]) -> Option<Telemetry> {
        if r.len() < 17 || !is_telemetry(r) {
            return None;
        }
        let source = match r[15] {
            1 => ControlSource::Laptop,
            2 => ControlSource::Joystick,
            _ => ControlSource::Unknown,
        };
        Some(Telemetry { output_pulse_us: u16::from_be_bytes([r[5], r[6]]), source })
    }
}
