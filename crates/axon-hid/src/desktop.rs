//! The real USB link to the programmer, via the `hidapi` crate (Windows, Linux, macOS). Two programmers exist: the v2
//! (MK2) one, VID 0x0473, and the v1 one, VID 0x0471; both PID 0x13AA. The link reports which one it opened.

use std::time::{Duration, Instant};

use axon_core::error::{Error, Result};
use axon_core::link::{Generation, ProgrammerLink};
use hidapi::{HidApi, HidDevice};

pub const VID: u16 = 0x0473;
pub const PID: u16 = 0x13AA;
/// The v1 programmer (captured on real hardware: `HID\VID_0471&PID_13AA`).
pub const V1_VID: u16 = 0x0471;

fn generation_of(vid: u16, pid: u16) -> Option<Generation> {
    match (vid, pid) {
        (VID, PID) => Some(Generation::V2),
        (V1_VID, PID) => Some(Generation::V1),
        _ => None,
    }
}

pub struct HidLink {
    // Keep the HID context alive for as long as the device is open.
    _api: HidApi,
    device: HidDevice,
    product: String,
    generation: Generation,
}

fn io(e: impl std::fmt::Display) -> Error {
    Error::Io(e.to_string())
}

impl HidLink {
    /// True if a programmer is plugged in (and visible to this user).
    pub fn is_present() -> bool {
        HidApi::new()
            .map(|api| api.device_list().any(|d| generation_of(d.vendor_id(), d.product_id()).is_some()))
            .unwrap_or(false)
    }

    /// Opens the first programmer found, the v2 one if both are plugged in.
    pub fn open() -> Result<Self> {
        let api = HidApi::new().map_err(io)?;
        let mut found: Vec<_> = api.device_list().filter_map(|d| generation_of(d.vendor_id(), d.product_id()).map(|g| (g, d))).collect();
        found.sort_by_key(|(g, _)| if *g == Generation::V2 { 0 } else { 1 });
        let (generation, info) = found.into_iter().next().ok_or_else(|| {
            Error::Io(format!(
                "No programmer found (VID 0x{VID:04X} for v2 servos or 0x{V1_VID:04X} for v1, PID 0x{PID:04X}). Plug it in and try again."
            ))
        })?;
        let product = info.product_string().unwrap_or("programmer").to_string();
        let device = info.open_device(&api).map_err(|e| Error::Io(format!("Could not open the programmer: {e}")))?;
        Ok(Self { _api: api, device, product, generation })
    }
}

impl ProgrammerLink for HidLink {
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, timeout: Duration) -> Result<Vec<u8>> {
        // Frames start with the report ID (0x04) and are 64 bytes long, as in the stock program's traffic.
        self.device.write(frame).map_err(io)?;

        let deadline = Instant::now() + timeout;
        let mut buf = [0u8; 65];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(Error::Timeout("The programmer did not answer. Is the servo plugged into it?".into()));
            }
            let wait_ms = remaining.min(Duration::from_millis(100)).as_millis() as i32;
            let n = self.device.read_timeout(&mut buf, wait_ms).map_err(io)?;
            if n < 5 {
                continue;
            }
            let reply = buf[..n].to_vec();
            if is_reply(&reply) {
                return Ok(reply);
            }
            // anything else (for example a telemetry reply) belongs to someone else: keep waiting
        }
    }

    fn description(&self) -> String {
        match self.generation {
            Generation::V2 => format!("USB programmer ({})", self.product),
            Generation::V1 => format!("USB v1 programmer ({})", self.product),
        }
    }

    fn generation(&self) -> Generation {
        self.generation
    }
}
