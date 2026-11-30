//! The raw connection to the programmer, and the client that speaks the protocol over it.

use std::time::Duration;

use crate::config::{ConfigBlock, BLOCK_SIZE, WRITABLE_SIZE};
use crate::error::{Error, Result};
use crate::frame::{self, build, cmd};
use crate::pulse;
use crate::telemetry::{ControlSource, Telemetry};

/// Which servo generation a programmer belongs to: v2 (MK2, VID 0x0473) or the older v1 (VID 0x0471). They share
/// the frame format but not the handshake, the identity reply or the settings block; see [`crate::v1`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    V1,
    V2,
}

/// Raw frame exchange with the programmer: send one 64-byte frame, wait for its reply.
/// Implemented by the USB link (`axon-hid`) and by the simulated device.
pub trait ProgrammerLink {
    /// Sends `frame` and returns the first reply for which `is_reply` is true. `Error::Timeout` if none arrives
    /// within `timeout`. Replies that do not match (for example the continuous telemetry stream) are skipped.
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, timeout: Duration) -> Result<Vec<u8>>;

    /// Human readable name, e.g. "USB programmer (USBBootloaderV1.4)".
    fn description(&self) -> String {
        "programmer".to_string()
    }

    /// For the simulator controls in the app (unplug the servo, press the joystick). `None` for real hardware.
    fn as_simulated(&mut self) -> Option<&mut crate::sim::SimulatedDevice> {
        None
    }

    /// The servo generation this programmer serves. v2 unless the link says otherwise.
    fn generation(&self) -> Generation {
        Generation::V2
    }
}

impl<T: ProgrammerLink + ?Sized> ProgrammerLink for Box<T> {
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, timeout: Duration) -> Result<Vec<u8>> {
        (**self).exchange(frame, is_reply, timeout)
    }
    fn description(&self) -> String {
        (**self).description()
    }
    fn as_simulated(&mut self) -> Option<&mut crate::sim::SimulatedDevice> {
        (**self).as_simulated()
    }
    fn generation(&self) -> Generation {
        (**self).generation()
    }
}

/// Identity reply (cmd 0x8A): device byte plus the three firmware version bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServoIdentity {
    pub device_code: u8,
    pub v1: u8,
    pub v2: u8,
    pub v3: u8,
}

impl ServoIdentity {
    /// `"AISV"` + the three version bytes in hex, e.g. `AISV112208`. The prefix is assumed from the stock window.
    pub fn firmware(&self) -> String {
        format!("AISV{:02X}{:02X}{:02X}", self.v1, self.v2, self.v3)
    }
}

const T_NORMAL: Duration = Duration::from_secs(3);
const T_SHORT: Duration = Duration::from_millis(1500);

/// The protocol, over any link.
pub struct Client<L: ProgrammerLink> {
    pub link: L,
}

impl<L: ProgrammerLink> Client<L> {
    pub fn new(link: L) -> Self {
        Self { link }
    }

    pub fn description(&self) -> String {
        self.link.description()
    }

    /// The start-up handshake the stock program performs (HELLO, then INIT). Call once after opening, before polling
    /// for a servo. Without it the programmer may keep waiting for a button hold, as if no software were present.
    pub fn handshake(&mut self) -> Result<()> {
        self.link.exchange(&build(cmd::HELLO, 0, 0, &[])?, &frame::is_hello_reply, T_NORMAL)?;
        self.link.exchange(&build(cmd::INIT, 1, 0, &[])?, &frame::is_init_reply, T_NORMAL)?;
        Ok(())
    }

    /// Presence check used for hot-plug detection: the identity, or `None` when the programmer reports that no servo is
    /// attached. An error only means the programmer itself is not answering.
    pub fn try_read_identity(&mut self) -> Result<Option<ServoIdentity>> {
        let r = self.link.exchange(&build(cmd::IDENTITY, 0, 4, &[])?, &frame::is_identity_response, T_SHORT)?;
        if r[1] != 0x01 {
            return Ok(None);
        }
        Ok(Some(ServoIdentity { device_code: r[5], v1: r[6], v2: r[7], v3: r[8] }))
    }

    pub fn read_identity(&mut self) -> Result<ServoIdentity> {
        self.try_read_identity()?
            .ok_or_else(|| Error::Protocol("No servo is attached to the programmer.".into()))
    }

    /// Reads the 59-byte settings block (cmd 0xCD).
    pub fn read_block(&mut self) -> Result<ConfigBlock> {
        let count = BLOCK_SIZE as u8;
        let r = self.link.exchange(&build(cmd::READ_BLOCK, 0, count, &[])?, &|r| frame::is_block_reply(r, count), T_NORMAL)?;
        if r.len() < 5 + BLOCK_SIZE {
            return Err(Error::Protocol("short settings reply".into()));
        }
        ConfigBlock::new(&r[5..5 + BLOCK_SIZE])
    }

    /// Writes the first 44 bytes of `block` (cmd 0xCB). Every write erases and reprograms a flash page on the servo, so
    /// callers must write on explicit user action only.
    pub fn write_block(&mut self, block: &ConfigBlock) -> Result<()> {
        let count = WRITABLE_SIZE as u8;
        self.link.exchange(&build(cmd::WRITE_BLOCK, 0, count, &block.to_write_data())?, &|r| frame::is_block_reply(r, count), T_NORMAL)?;
        Ok(())
    }

    /// One telemetry sample (0xAF): output pulse and who is in control. `None` if no sample arrived in time.
    pub fn read_telemetry(&mut self) -> Result<Option<Telemetry>> {
        match self.link.exchange(&build(cmd::TELEMETRY, 0, 0, &[])?, &frame::is_telemetry, Duration::from_secs(1)) {
            Ok(r) => Ok(Telemetry::parse(&r)),
            Err(Error::Timeout(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Takes control of the servo signal from the joystick (the stock "take control" frame). Output starts at 1500 us.
    pub fn take_control(&mut self) -> Result<()> {
        self.link.exchange(&pulse::setup_frame(), &frame::is_pulse_setup_reply, T_NORMAL)?;
        Ok(())
    }

    /// Mode dropdown of the stock window: 0 = Manual (ends the sweep), 1..=8 = Auto Level, the programmer sweeps the
    /// servo by itself, faster at higher levels. The servo physically moves. The stock program sends this after taking
    /// control (`take_control`), and the programmer answers `04 01 00 00 a9`. Frames captured from the stock program;
    /// not yet sent to real hardware by this app.
    pub fn set_auto_mode(&mut self, level: u8) -> Result<()> {
        self.link.exchange(&pulse::auto_mode_frame(level), &frame::is_auto_mode_reply, T_SHORT)?;
        Ok(())
    }

    /// Moves the servo: sends a pulse width, clamped to 500..=2500 us. Takes control first when the joystick has it.
    /// Returns the value actually sent. The servo physically moves.
    pub fn set_pulse(&mut self, microseconds: i32) -> Result<u16> {
        let v = pulse::clamp(microseconds);
        // The programmer only follows SET_PULSE once the laptop has control (telemetry source flag = 1). This also
        // covers the user pressing the joystick on the programmer to take control back mid-session.
        let t = self.read_telemetry()?;
        if t.map(|t| t.source) != Some(ControlSource::Laptop) {
            self.take_control()?;
        }
        self.link.exchange(&build(cmd::SET_PULSE, 0, 0, &pulse::to_payload(v as i32))?, &|r| frame::is_pulse_reply(r, v), T_NORMAL)?;
        Ok(v)
    }
}
