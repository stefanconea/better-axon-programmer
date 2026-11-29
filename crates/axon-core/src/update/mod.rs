//! Firmware update: the `.sfm` file, the update frames and the flasher.

pub mod flasher;
pub mod frames;
pub mod sfm;

pub use flasher::{flash, probe_bootloader, FlashError, FlashOptions, FlashProgress};
pub use sfm::{HexRecord, SfmFile};
