//! Firmware update: the `.sfm` file, the update frames and the flasher.

pub mod flasher;
pub mod frames;
pub mod jingle;
pub mod sfm;
pub mod stock;

pub use flasher::{flash, probe_bootloader, FlashError, FlashOptions, FlashProgress};
pub use sfm::{HexRecord, SfmFile};
pub use stock::{build_tag, stock_for_model, StockFirmware, STOCK_FIRMWARE};
