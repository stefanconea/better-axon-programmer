//! The raw connection to the programmer, and the client that speaks the protocol over it.

use std::time::Duration;

use crate::config::{ConfigBlock, BLOCK_SIZE, WRITABLE_SIZE};
use crate::error::{Error, Result};
use crate::frame::{self, build, cmd};
use crate::pulse;
use crate::telemetry::{ControlSource, Telemetry};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    V1,

    V2,
}

pub trait ProgrammerLink {
    fn exchange(&mut self, frame: &[u8], is_reply: &dyn Fn(&[u8]) -> bool, timeout: Duration) -> Result<Vec<u8>>;

    fn description(&self) -> String {
        "programmer".to_string()
    }

    fn as_simulated(&mut self) -> Option<&mut crate::sim::SimulatedDevice> {
        None
    }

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServoIdentity {
    pub device_code: u8,

    pub v1: u8,

    pub v2: u8,

    pub v3: u8,
}

impl ServoIdentity {
    pub fn firmware(&self) -> String {
        format!("AISV{:02X}{:02X}{:02X}", self.v1, self.v2, self.v3)
    }
}

const T_NORMAL: Duration = Duration::from_secs(3);
const T_SHORT: Duration = Duration::from_millis(1500);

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

    pub fn handshake(&mut self) -> Result<()> {
        self.link.exchange(&build(cmd::HELLO, 0, 0, &[])?, &frame::is_hello_reply, T_NORMAL)?;
        self.link.exchange(&build(cmd::INIT, 1, 0, &[])?, &frame::is_init_reply, T_NORMAL)?;
        Ok(())
    }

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

    pub fn read_block(&mut self) -> Result<ConfigBlock> {
        let count = BLOCK_SIZE as u8;
        let r = self.link.exchange(&build(cmd::READ_BLOCK, 0, count, &[])?, &|r| frame::is_block_reply(r, count), T_NORMAL)?;
        if r.len() < 5 + BLOCK_SIZE {
            return Err(Error::Protocol("short settings reply".into()));
        }
        ConfigBlock::new(&r[5..5 + BLOCK_SIZE])
    }

    pub fn write_block(&mut self, block: &ConfigBlock) -> Result<()> {
        let count = WRITABLE_SIZE as u8;
        self.link.exchange(&build(cmd::WRITE_BLOCK, 0, count, &block.to_write_data())?, &|r| frame::is_block_reply(r, count), T_NORMAL)?;
        Ok(())
    }

    pub fn read_telemetry(&mut self) -> Result<Option<Telemetry>> {
        match self.link.exchange(&build(cmd::TELEMETRY, 0, 0, &[])?, &frame::is_telemetry, Duration::from_secs(1)) {
            Ok(r) => Ok(Telemetry::parse(&r)),
            Err(Error::Timeout(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn restore_defaults(&mut self) -> Result<()> {
        let r = self.link.exchange(&frame::defaults_frame(), &frame::is_defaults_response, T_NORMAL)?;
        frame::check_defaults_reply(&r)
    }

    pub fn take_control(&mut self) -> Result<()> {
        self.link.exchange(&pulse::setup_frame(), &frame::is_pulse_setup_reply, T_NORMAL)?;
        Ok(())
    }

    pub fn set_auto_mode(&mut self, level: u8) -> Result<()> {
        self.link.exchange(&pulse::auto_mode_frame(level), &frame::is_auto_mode_reply, T_SHORT)?;
        Ok(())
    }

    pub fn set_pulse(&mut self, microseconds: i32) -> Result<u16> {
        let v = pulse::clamp(microseconds);

        let t = self.read_telemetry()?;
        if t.map(|t| t.source) != Some(ControlSource::Laptop) {
            self.take_control()?;
        }
        self.link.exchange(&build(cmd::SET_PULSE, 0, 0, &pulse::to_payload(v as i32))?, &|r| frame::is_pulse_reply(r, v), T_NORMAL)?;
        Ok(v)
    }
}
