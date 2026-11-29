//! The real USB link to the programmer (VID 0x0473, PID 0x13AA), via the `hidapi` crate (Windows, Linux, macOS).

use std::time::{Duration, Instant};

use axon_core::error::{Error, Result};
use axon_core::link::ProgrammerLink;
use hidapi::{HidApi, HidDevice};

pub const VID: u16 = 0x0473;
pub const PID: u16 = 0x13AA;

pub struct HidLink {
    // Keep the HID context alive for as long as the device is open.
    _api: HidApi,
    device: HidDevice,
    product: String,
}

fn io(e: impl std::fmt::Display) -> Error {
    Error::Io(e.to_string())
}

impl HidLink {
    /// True if a programmer is plugged in (and visible to this user).
    pub fn is_present() -> bool {
        HidApi::new()
            .map(|api| api.device_list().any(|d| d.vendor_id() == VID && d.product_id() == PID))
            .unwrap_or(false)
    }

    /// Opens the first programmer found.
    pub fn open() -> Result<Self> {
        let api = HidApi::new().map_err(io)?;
        let info = api
            .device_list()
            .find(|d| d.vendor_id() == VID && d.product_id() == PID)
            .ok_or_else(|| Error::Io(format!("No programmer found (VID 0x{VID:04X}, PID 0x{PID:04X}). Plug it in and try again.")))?;
        let product = info.product_string().unwrap_or("programmer").to_string();
        let device = info.open_device(&api).map_err(|e| Error::Io(format!("Could not open the programmer: {e}")))?;
        Ok(Self { _api: api, device, product })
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
        format!("USB programmer ({})", self.product)
    }
}
