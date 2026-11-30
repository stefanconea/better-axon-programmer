//! The stock (vendor) firmware images for the MAX MK2 and MINI MK2 servos, built into the program so a servo can be
//! flashed or recovered without hunting for a file. They are the four `.sfm` files in `firmware/original/`, byte for
//! byte as the vendor ships them (a test pins their SHA-256).

use super::sfm::SfmFile;
use crate::error::Result;

/// One built-in vendor firmware image.
#[derive(Clone, Copy, Debug)]
pub struct StockFirmware {
    /// Servo model it is for, as in the image header and the servo's settings block: `MAXMK2` or `MINIMK2`.
    pub model: &'static str,
    /// What the firmware does: `Servo Mode` or `CR Mode` (continuous rotation).
    pub mode: &'static str,
    /// The vendor's file name.
    pub file_name: &'static str,
    bytes: &'static [u8],
}

impl StockFirmware {
    /// A readable name: "MAX MK2, Servo Mode".
    pub fn title(&self) -> String {
        let model = match self.model {
            "MAXMK2" => "MAX MK2",
            "MINIMK2" => "MINI MK2",
            "SA33" => "Axon Mini (v1)",
            "SA81BHMW" => "Axon Max (v1)",
            other => other,
        };
        format!("{model}, {}", self.mode)
    }

    /// True for the firmware of an older v1 servo (a `.sfw` file, bootloader 0801), false for a v2 (MK2) one (`.sfm`, 0822).
    pub fn is_v1(&self) -> bool {
        self.file_name.ends_with(".sfw")
    }

    /// The image, parsed and checked exactly like a file the user picked.
    pub fn load(&self) -> Result<SfmFile> {
        SfmFile::parse(self.bytes)
    }

    /// The vendor file's bytes, unchanged.
    pub fn bytes(&self) -> &'static [u8] {
        self.bytes
    }
}

/// All built-in images, in the order they are listed.
pub const STOCK_FIRMWARE: [StockFirmware; 8] = [
    StockFirmware {
        model: "MAXMK2",
        mode: "Servo Mode",
        file_name: "Axon_MAX_MK2_Servo_Mode.sfm",
        bytes: include_bytes!("../../../../firmware/original/Axon_MAX_MK2_Servo_Mode.sfm"),
    },
    StockFirmware {
        model: "MAXMK2",
        mode: "CR Mode",
        file_name: "Axon_MAX_MK2_CR_Mode.sfm",
        bytes: include_bytes!("../../../../firmware/original/Axon_MAX_MK2_CR_Mode.sfm"),
    },
    StockFirmware {
        model: "MINIMK2",
        mode: "Servo Mode",
        file_name: "Axon_MINI_MK2_Servo_Mode.sfm",
        bytes: include_bytes!("../../../../firmware/original/Axon_MINI_MK2_Servo_Mode.sfm"),
    },
    StockFirmware {
        model: "MINIMK2",
        mode: "CR Mode",
        file_name: "Axon_MINI_MK2_CR_Mode.sfm",
        bytes: include_bytes!("../../../../firmware/original/Axon_MINI_MK2_CR_Mode.sfm"),
    },
    // the older v1 servos (v1 programmer, `.sfw` files); the model is the name the servo reports, without its `*` padding
    StockFirmware {
        model: "SA81BHMW",
        mode: "Servo Mode",
        file_name: "Axon_Max_Servo_Mode.sfw",
        bytes: include_bytes!("../../../../firmware/original/Axon_Max_Servo_Mode.sfw"),
    },
    StockFirmware {
        model: "SA81BHMW",
        mode: "CR Mode",
        file_name: "Axon_Max_CR_Mode.sfw",
        bytes: include_bytes!("../../../../firmware/original/Axon_Max_CR_Mode.sfw"),
    },
    StockFirmware {
        model: "SA33",
        mode: "Servo Mode",
        file_name: "Axon_Mini_Servo_Mode.sfw",
        bytes: include_bytes!("../../../../firmware/original/Axon_Mini_Servo_Mode.sfw"),
    },
    StockFirmware {
        model: "SA33",
        mode: "CR Mode",
        file_name: "Axon_Mini_CR_Mode.sfw",
        bytes: include_bytes!("../../../../firmware/original/Axon_Mini_CR_Mode.sfw"),
    },
];

/// The built-in images for one servo model (case-insensitive).
pub fn stock_for_model(model: &str) -> Vec<&'static StockFirmware> {
    STOCK_FIRMWARE.iter().filter(|f| f.model.eq_ignore_ascii_case(model)).collect()
}

/// The version tag the vendor builds into an image, e.g. `ASSV32 07/07/25`: printable text at flash `0x1AF0`. `None`
/// when that spot holds no such text (a custom firmware).
pub fn build_tag(image: &SfmFile) -> Option<String> {
    const TAG_ADDRESS: u16 = 0x1AF0;
    let byte_at = |address: u16| {
        image.records.iter().find(|r| address >= r.address && ((address - r.address) as usize) < r.data.len()).map(|r| r.data[(address - r.address) as usize])
    };
    let text: String = (TAG_ADDRESS..TAG_ADDRESS + 16).map_while(byte_at).take_while(|b| (0x20..0x7F).contains(b)).map(|b| b as char).collect();
    (text.len() >= 6).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn sha256(bytes: &[u8]) -> String {
        Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
    }

    /// The built-in files are the vendor's files, unchanged. If one is replaced on purpose, update the hash here too.
    #[test]
    fn the_built_in_files_are_the_vendor_files() {
        let expected = [
            ("Axon_MAX_MK2_Servo_Mode.sfm", "2ac8e4541a90ff28e447f65cd6b39f6fe7e4d27a01f542c3944d496d3b5b1d77"),
            ("Axon_MAX_MK2_CR_Mode.sfm", "eb6874e2769f8475ca5ab3bc42c6e3de2078171587809bd73246b5a626241587"),
            ("Axon_MINI_MK2_Servo_Mode.sfm", "07f0976f7cf6cd2404f3efcaf8d109f191d73a5958474065bd0d863e1abde418"),
            ("Axon_MINI_MK2_CR_Mode.sfm", "a00f203ca736220d583dd4043c2b638347adb4ae02542df8b17677816157d6d0"),
            ("Axon_Max_Servo_Mode.sfw", "6573946de5eeeb3dbf739ea79cfc71c649ba7cbd29bb3e781227a32cdca7db2e"),
            ("Axon_Max_CR_Mode.sfw", "1e7428593cac311dea15f470f6ae194ff128bef9de134d6679b4fefbd1985631"),
            ("Axon_Mini_Servo_Mode.sfw", "c9f038a854629c1f237e5008c9444a829d2fe5744203bcc959c8fd0c2e95c2c3"),
            ("Axon_Mini_CR_Mode.sfw", "684ba8d5f904b183e635469b6f55341b0bf7cb49546a6f069d59504cf9ae6380"),
        ];
        for (file, hash) in expected {
            let f = STOCK_FIRMWARE.iter().find(|f| f.file_name == file).unwrap_or_else(|| panic!("{file} is not built in"));
            assert_eq!(sha256(f.bytes()), hash, "{file} differs from the vendor file");
        }
        assert_eq!(STOCK_FIRMWARE.len(), expected.len());
    }

    /// Every built-in image parses, is for the model it claims, stays inside the application flash and is unique.
    #[test]
    fn every_built_in_image_is_valid_and_matches_its_label() {
        let mut seen = std::collections::HashSet::new();
        for f in &STOCK_FIRMWARE {
            let image = f.load().unwrap_or_else(|e| panic!("{}: {e}", f.file_name));
            assert_eq!(image.model, f.model, "{}: header model differs from the label", f.file_name);
            image.check_flash_range().unwrap_or_else(|e| panic!("{}: {e}", f.file_name));
            assert!(seen.insert((f.model, f.mode)), "{} is listed twice", f.title());
        }
    }

    #[test]
    fn each_model_has_its_servo_and_cr_images() {
        for model in ["MAXMK2", "MINIMK2"] {
            let modes: Vec<_> = stock_for_model(model).iter().map(|f| f.mode).collect();
            assert_eq!(modes, ["Servo Mode", "CR Mode"], "{model}");
        }
        assert!(stock_for_model("maxmk2").len() == 2, "model lookup ignores case");
        assert!(stock_for_model("NOPE").is_empty());
    }

    /// The tag the vendor builds into each image: Servo Mode and CR Mode builds differ (see firmware/disasm/README.md).
    #[test]
    fn the_build_tag_is_read_from_the_image() {
        let tag = |model: &str, mode: &str| build_tag(&STOCK_FIRMWARE.iter().find(|f| f.model == model && f.mode == mode).unwrap().load().unwrap());
        assert_eq!(tag("MAXMK2", "Servo Mode").as_deref(), Some("ASSV32 07/07/25"));
        assert_eq!(tag("MINIMK2", "Servo Mode").as_deref(), Some("ASSV32 07/07/25"));
        assert_eq!(tag("MAXMK2", "CR Mode").as_deref(), Some("ASSV34 08/06/25"));
        assert_eq!(tag("MINIMK2", "CR Mode").as_deref(), Some("ASSV34 08/06/25"));
    }

    #[test]
    fn titles_are_readable() {
        assert_eq!(STOCK_FIRMWARE[0].title(), "MAX MK2, Servo Mode");
        assert_eq!(STOCK_FIRMWARE[3].title(), "MINI MK2, CR Mode");
    }
}
