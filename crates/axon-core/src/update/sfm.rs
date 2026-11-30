//! An Axon `.sfm` firmware file: 16-byte opaque header + AES-128-CBC (no padding) text. The text is
//!
//! ```text
//! @0822MAXMK2        bootloader id (4 hex digits) + model
//! $0400 ... $1C00    erase-page commands
//! :10199A00...       Intel-HEX data records, last one ":00000001FF"
//! ```

use std::collections::HashSet;
use std::path::Path;

use aes::cipher::{block_padding::NoPadding, BlockDecrypt, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};

use crate::error::{Error, Result};

pub const HEADER_LEN: usize = 16;

/// First flash address an update may touch. Everything below it is the bootloader, which lives in the chip, is not part
/// of any `.sfm`, and must never be erased: it is what lets the programmer re-flash a servo that no longer starts.
pub const APP_FLASH_START: u16 = 0x0400;
/// Last flash address an update may touch: the end of the last page (0x1C00..=0x1DFF) that any of the four vendor
/// images (MAX / MINI, Servo / CR) erases. Nothing above it is used by them, so nothing above it is touched.
pub const APP_FLASH_END: u16 = 0x1DFF;
/// Flash is erased in pages of this size (the `$XXXX` lines of a firmware file).
pub const PAGE_SIZE: u16 = 0x0200;
const KEY: [u8; 16] = [0x77, 0x0B, 0xAC, 0xD9, 0x28, 0x01, 0xCE, 0x8A, 0x30, 0x2D, 0xA2, 0x10, 0xCD, 0x24, 0x8D, 0x1F];

/// Key of the v1 `.sfw` files (found by hooking the stock v1 program): sixteen times 'T'. A `.sfw` file is a 16-byte header block
/// (AES-128-ECB of `<u32 LE text length> 'x' * 12`) followed by the text, AES-128-CBC with a zero IV and the same key, in the same
/// layout as a `.sfm` (`@0801<model>`, `$<page>` erase lines, `:<record>` lines). The bootloader id is `0801` for v1 servos.
const SFW_KEY: [u8; 16] = [b'T'; 16];

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;
type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;

/// One Intel-HEX data record, e.g. `:10199A00...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HexRecord {
    pub address: u16,
    pub data: Vec<u8>,
    /// length, address hi, address lo, type, data..., checksum
    pub raw: Vec<u8>,
}

impl HexRecord {
    /// Last byte of the record (its checksum). The device echoes it back as the ack.
    pub fn checksum(&self) -> u8 {
        *self.raw.last().expect("record is never empty")
    }
}

#[derive(Clone, Debug)]
pub struct SfmFile {
    pub header: [u8; HEADER_LEN],
    /// Four hex digits, e.g. "0822". Must equal what the bootloader reports.
    pub bootloader_id: String,
    /// e.g. "MAXMK2".
    pub model: String,
    pub erase_pages: Vec<u16>,
    pub records: Vec<HexRecord>,
}

/// `Some(text length)` when the 16-byte header is a v1 `.sfw` header, `None` for a `.sfm` file.
fn sfw_text_length(header: &[u8; HEADER_LEN]) -> Option<usize> {
    let cipher = aes::Aes128::new(&SFW_KEY.into());
    let mut block = aes::cipher::generic_array::GenericArray::clone_from_slice(header);
    cipher.decrypt_block(&mut block);
    if block[4..16].iter().all(|&b| b == b'x') {
        Some(u32::from_le_bytes([block[0], block[1], block[2], block[3]]) as usize)
    } else {
        None
    }
}

fn fw(msg: impl Into<String>) -> Error {
    Error::Firmware(msg.into())
}

impl SfmFile {
    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let bytes = std::fs::read(path.as_ref()).map_err(|e| fw(format!("cannot read {}: {e}", path.as_ref().display())))?;
        Self::parse(&bytes)
    }

    pub fn parse(file: &[u8]) -> Result<Self> {
        if file.len() < HEADER_LEN + 16 || (file.len() - HEADER_LEN) % 16 != 0 || file.len() > 65536 {
            return Err(fw(format!("Not a valid .sfm file (size {}).", file.len())));
        }
        let mut header = [0u8; HEADER_LEN];
        header.copy_from_slice(&file[..HEADER_LEN]);
        if let Some(text_len) = sfw_text_length(&header) {
            let mut buf = file[HEADER_LEN..].to_vec();
            let plain = Aes128CbcDec::new(&SFW_KEY.into(), &[0u8; 16].into())
                .decrypt_padded_mut::<NoPadding>(&mut buf)
                .map_err(|_| fw("could not decrypt the firmware"))?;
            if text_len == 0 || text_len > plain.len() || plain.len() - text_len >= 16 {
                return Err(fw(format!("Bad .sfw header: text length {text_len} does not fit {} bytes of data.", plain.len())));
            }
            return Self::parse_text(header, &plain[..text_len]);
        }
        let mut buf = file[HEADER_LEN..].to_vec();
        let plain = Aes128CbcDec::new(&KEY.into(), &[0u8; 16].into())
            .decrypt_padded_mut::<NoPadding>(&mut buf)
            .map_err(|_| fw("could not decrypt the firmware"))?;
        Self::parse_text(header, plain)
    }

    /// Parses already decrypted text. Public for tests.
    pub fn parse_text(header: [u8; HEADER_LEN], plain: &[u8]) -> Result<Self> {
        let end = plain.iter().position(|&b| b == 0).unwrap_or(plain.len());
        let text = std::str::from_utf8(&plain[..end]).map_err(|_| fw("firmware text is not ASCII"))?;
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());

        let first = lines.next().unwrap_or("");
        if first.len() < 6 || !first.starts_with('@') {
            return Err(fw("Firmware header line ('@<id><model>') is missing. Wrong file?"));
        }
        let boot_id = first[1..5].to_uppercase();
        if !boot_id.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(fw(format!("Bad bootloader id '{boot_id}'.")));
        }
        let model = first[5..].to_string();

        let mut pages = Vec::new();
        let mut records: Vec<HexRecord> = Vec::new();
        let mut eof = false;
        for line in lines {
            if eof {
                return Err(fw("Data after the end-of-file record."));
            }
            if let Some(rest) = line.strip_prefix('$') {
                if !records.is_empty() {
                    return Err(fw("Erase command after data records."));
                }
                if rest.len() != 4 || !rest.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(fw(format!("Bad erase line '{line}'.")));
                }
                pages.push(u16::from_str_radix(rest, 16).expect("validated"));
            } else if let Some(hex) = line.strip_prefix(':') {
                if hex.len() % 2 != 0 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    return Err(fw(format!("Bad hex in '{line}'.")));
                }
                let raw: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("validated")).collect();
                if raw.len() < 5 {
                    return Err(fw(format!("Record too short: '{line}'.")));
                }
                let len = raw[0] as usize;
                if raw.len() != len + 5 {
                    return Err(fw(format!("Record length mismatch in '{line}'.")));
                }
                if len > 16 {
                    return Err(fw(format!("Record longer than 16 data bytes: '{line}'.")));
                }
                if raw.iter().fold(0u8, |a, &b| a.wrapping_add(b)) != 0 {
                    return Err(fw(format!("Bad checksum in '{line}'.")));
                }
                match raw[3] {
                    0x01 => {
                        eof = true;
                        continue;
                    }
                    0x00 => {}
                    t => return Err(fw(format!("Unsupported record type {t:02X} in '{line}'."))),
                }
                records.push(HexRecord { address: u16::from_be_bytes([raw[1], raw[2]]), data: raw[4..raw.len() - 1].to_vec(), raw });
            } else {
                return Err(fw(format!("Unrecognised line '{line}'.")));
            }
        }
        if !eof {
            return Err(fw("Missing end-of-file record."));
        }
        if pages.is_empty() || records.is_empty() {
            return Err(fw("Firmware has no erase pages or no data."));
        }

        // The safety rule comes first, so a file aimed at the bootloader gets the clear explanation (and never gets further).
        SfmFile { header, bootloader_id: boot_id.clone(), model: model.clone(), erase_pages: pages.clone(), records: records.clone() }.check_flash_range()?;

        // Every record must land inside a page that is erased first, never over old data.
        let erased: HashSet<u16> = pages.iter().map(|p| p >> 9).collect();
        for r in &records {
            let last = r.address as usize + r.data.len().max(1) - 1;
            if !erased.contains(&(r.address >> 9)) || !erased.contains(&((last >> 9) as u16)) {
                return Err(fw(format!("Record at 0x{:04X} is outside the erased pages.", r.address)));
            }
        }

        Ok(SfmFile { header, bootloader_id: boot_id, model, erase_pages: pages, records })
    }

    /// The plaintext of the file: the header line, the erase lines, the data records and the end-of-file record, with CRLF
    /// line ends and zero padding to a whole number of AES blocks, exactly as the vendor's files are laid out.
    pub fn to_plaintext(&self) -> Vec<u8> {
        let mut text = format!("@{}{}\r\n", self.bootloader_id, self.model);
        for page in &self.erase_pages {
            text += &format!("${page:04X}\r\n");
        }
        for r in &self.records {
            text.push(':');
            for b in &r.raw {
                text += &format!("{b:02X}");
            }
            text += "\r\n";
        }
        text += ":00000001FF\r\n";
        let mut bytes = text.into_bytes();
        while bytes.len() % 16 != 0 {
            bytes.push(0);
        }
        bytes
    }

    /// The `.sfm` file: the 16-byte header, then the plaintext encrypted. For a `.sfm` read with [`SfmFile::parse`] and not
    /// changed, this gives back the original bytes. (Not for a `.sfw`: that is read-only here, it has a different key and header.)
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut buf = self.to_plaintext();
        let len = buf.len();
        Aes128CbcEnc::new(&KEY.into(), &[0u8; 16].into()).encrypt_padded_mut::<NoPadding>(&mut buf, len).expect("the plaintext is a whole number of blocks");
        let mut out = self.header.to_vec();
        out.extend_from_slice(&buf);
        out
    }

    /// The safety rule: every erase page and every data byte must lie inside the application area
    /// ([`APP_FLASH_START`], [`APP_FLASH_END`]), and erase pages must start on a page boundary. Checked when a file is
    /// parsed and again by the flasher before it sends anything, so a hand-built image cannot get past it either.
    pub fn check_flash_range(&self) -> Result<()> {
        for &page in &self.erase_pages {
            if page < APP_FLASH_START || page as u32 + PAGE_SIZE as u32 - 1 > APP_FLASH_END as u32 {
                return Err(fw(format!(
                    "This firmware would erase flash at 0x{page:04X}..0x{:04X}, outside the application area 0x{APP_FLASH_START:04X}..0x{APP_FLASH_END:04X}. The bootloader lives below 0x{APP_FLASH_START:04X} and is never erased. Nothing was changed.",
                    page as u32 + PAGE_SIZE as u32 - 1
                )));
            }
            if page % PAGE_SIZE != 0 {
                return Err(fw(format!("Erase page 0x{page:04X} does not start on a 0x{PAGE_SIZE:04X} page boundary. Nothing was changed.")));
            }
        }
        for r in &self.records {
            let last = r.address as u32 + r.data.len().max(1) as u32 - 1;
            if r.address < APP_FLASH_START || last > APP_FLASH_END as u32 {
                return Err(fw(format!(
                    "This firmware would write flash at 0x{:04X}..0x{last:04X}, outside the application area 0x{APP_FLASH_START:04X}..0x{APP_FLASH_END:04X}. Nothing was changed.",
                    r.address
                )));
            }
        }
        Ok(())
    }

    /// Lowest and highest flash address written by the image.
    pub fn address_range(&self) -> (u16, u16) {
        let lo = self.records.iter().map(|r| r.address).min().unwrap_or(0);
        let hi = self.records.iter().map(|r| r.address + r.data.len() as u16 - 1).max().unwrap_or(0);
        (lo, hi)
    }
}

#[cfg(test)]
mod sfw_tests {
    use super::*;

    fn firmware(name: &str) -> Vec<u8> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../firmware/original").join(name)).expect("vendor firmware file")
    }

    #[test]
    fn every_v1_sfw_file_opens_with_the_v1_bootloader_id() {
        for (name, model, erases) in [
            ("Axon_Mini_Servo_Mode (1).sfw", "SA33", 13),
            ("Axon_Mini_CR_Mode.sfw", "SA33", 13),
            ("Axon_Max_Servo_Mode (1).sfw", "SA81BHMW", 13),
            ("Axon_Max_CR_Mode (2).sfw", "SA81BHMW", 13),
        ] {
            let f = SfmFile::parse(&firmware(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(f.bootloader_id, "0801", "{name}");
            assert_eq!(f.model, model, "{name}");
            assert_eq!(f.erase_pages.len(), erases, "{name}");
            assert!(f.records.len() > 300, "{name}: {} records", f.records.len());
            f.check_flash_range().unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }

    #[test]
    fn a_sfm_is_still_read_as_a_sfm() {
        let f = SfmFile::parse(&firmware("Axon_MINI_MK2_Servo_Mode.sfm")).unwrap();
        assert_eq!(f.bootloader_id, "0822");
    }

    #[test]
    fn the_flashed_mini_image_matches_the_records_sent_to_the_servo() {
        // First record the stock v1 software sent while flashing this file (docs/captures/v1-firmware-update-hid.txt, decoded
        // with the session key), and the last data record before the end-of-file record.
        let f = SfmFile::parse(&firmware("Axon_Mini_Servo_Mode (1).sfw")).unwrap();
        let first = &f.records[0];
        assert_eq!((first.address, first.data.len()), (0x1A96, 16));
        assert_eq!(first.data[..8], [0xF7, 0xFD, 0xFB, 0xFB, 0xFE, 0xFE, 0xFD, 0x00]);
        assert_eq!(first.checksum(), 0x88);
    }
}
