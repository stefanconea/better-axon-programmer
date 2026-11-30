//! Axon MK2 servo programmer: the protocol and everything that does not touch the USB stack.
//!
//! * [`frame`]: 64-byte HID frames and reply checks
//! * [`config`]: the servo settings block (settings, travel limits, identity slots)
//! * [`telemetry`], [`pulse`]: live output pulse, control source, servo position
//! * [`link`]: the [`link::ProgrammerLink`] trait and the [`link::Client`] that speaks the protocol over it
//! * [`update`]: `.sfm` firmware files and the flasher
//! * [`sim`]: a simulated programmer + servo behind the same link trait
//!
//! The protocol is documented in `docs/hid-protocol.md`.

pub mod config;
pub mod error;
pub mod frame;
pub mod link;
pub mod pulse;
pub mod settings;
pub mod settings_file;
pub mod settings_library;
pub mod sim;
pub mod telemetry;
pub mod update;

pub use config::{ConfigBlock, LoseSignal, Sensitivity, SignalType};
pub use settings::EditableSettings;
pub use settings_file::SettingsFile;
pub use error::{Error, Result};
pub use link::{Client, ProgrammerLink, ServoIdentity};
pub use telemetry::{ControlSource, Telemetry};
