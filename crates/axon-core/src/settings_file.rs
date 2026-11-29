//! A small text file for saving and opening a servo's settings (our own format; the stock program's is not known).
//!
//! ```text
//! # Axon Programmer settings file.
//! format: axon-settings-1
//! model: MAXMK2
//! firmware: AISV112208
//! block: 3e781948f02f...      (the 59-byte settings block, hex)
//! ```
//!
//! Opening a file only loads the *editable* settings into the window (see [`crate::settings`]). The serial and date bytes
//! and everything else in the block are never taken from a file.

use crate::config::{ConfigBlock, BLOCK_SIZE};
use crate::error::{Error, Result};
use crate::frame::hex;

pub const FORMAT: &str = "axon-settings-1";
/// Suggested file extension.
pub const EXTENSION: &str = "axoncfg";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsFile {
    pub model: String,
    pub firmware: String,
    pub block: ConfigBlock,
}

fn bad(msg: impl Into<String>) -> Error {
    Error::Firmware(msg.into())
}

impl SettingsFile {
    pub fn to_text(&self) -> String {
        format!(
            "# Axon Programmer settings file. Opening it loads only the editable settings; serial and date are never taken from it.\n\
             format: {FORMAT}\n\
             model: {}\n\
             firmware: {}\n\
             block: {}\n",
            self.model,
            self.firmware,
            hex(self.block.raw())
        )
    }

    pub fn parse(text: &str) -> Result<Self> {
        let (mut format, mut model, mut firmware, mut block) = (None, None, None, None);
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let Some((key, value)) = line.split_once(':') else {
                return Err(bad(format!("Unrecognised line in the settings file: '{line}'.")));
            };
            let value = value.trim().to_string();
            match key.trim() {
                "format" => format = Some(value),
                "model" => model = Some(value),
                "firmware" => firmware = Some(value),
                "block" => block = Some(value),
                _ => {} // unknown keys are ignored so newer files still open
            }
        }
        if format.as_deref() != Some(FORMAT) {
            return Err(bad("Not an Axon settings file (missing or unknown 'format')."));
        }
        let model = model.filter(|m| !m.is_empty()).ok_or_else(|| bad("The settings file has no model."))?;
        let block_hex = block.ok_or_else(|| bad("The settings file has no settings block."))?;
        let raw = crate::frame::from_hex(&block_hex).map_err(|_| bad("The settings block is not valid hex."))?;
        if raw.len() != BLOCK_SIZE {
            return Err(bad(format!("The settings block must be {BLOCK_SIZE} bytes, got {}.", raw.len())));
        }
        Ok(SettingsFile { model, firmware: firmware.unwrap_or_default(), block: ConfigBlock::new(&raw)? })
    }
}
