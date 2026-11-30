mod common;

use std::collections::{BTreeMap, VecDeque};

use aes::cipher::{block_padding::NoPadding, BlockEncryptMut, KeyIvInit};
use axon_core::sim::SimulatedDevice;
use axon_core::update::frames::{self, derive_key, REGION_LEN};
use axon_core::update::{check_bootloader, flash, probe_bootloader, FlashOptions, FlashProgress, HexRecord, SfmFile};
use common::{decrypt, image_from_capture, load_capture, random_bytes};

// ---- frames ------------------------------------------------------------------------------------------

#[test]
fn key_derivation_matches_the_captured_session() {
    let s = load_capture();
    let key = derive_key(&s.challenge, &s.challenge_reply).unwrap();
    assert_eq!(axon_core::frame::hex(&key), "3a38f5f4924ad7f43132b69299ae6e031669035b3b52");
}

#[test]
fn fixed_frames_match_the_capture() {
    let s = load_capture();
    assert_eq!(s.enter, frames::enter_frame().to_vec());
    assert_eq!(s.finish, frames::finish_frame().to_vec());
    assert_eq!(frames::bootloader_version(&s.enter_reply), "V0.3");
    assert_eq!(frames::bootloader_id(&s.enter_reply), "0822");
    assert!(frames::is_challenge_reply(&s.challenge_reply, &s.challenge));
    assert_eq!(frames::challenge_frame(&s.challenge).unwrap()[..3], [0x04, 0x81, 0x16]);
}

#[test]
fn every_captured_data_frame_is_reproduced_byte_for_byte() {
    let s = load_capture();
    let key = derive_key(&s.challenge, &s.challenge_reply).unwrap();
    assert_eq!(s.data.len(), 411);
    let (mut erase, mut rec) = (0, 0);

    for (f, ack) in &s.data {
        let plain = decrypt(f, &key);
        // the filler is random in the real program: feed the captured filler back in
        let mut queue: VecDeque<Vec<u8>> = VecDeque::new();
        let rebuilt;
        if plain[0] == frames::ERASE_MARKER {
            queue.push_back(plain[3..22].to_vec());
            queue.push_back(f[25..64].to_vec());
            let mut rng = |n: usize| {
                let b = queue.pop_front().unwrap();
                assert_eq!(b.len(), n);
                b
            };
            rebuilt = frames::erase_page_frame(u16::from_be_bytes([plain[1], plain[2]]), &key, &mut rng);
            assert_eq!(ack[5], frames::ERASE_ACK);
            erase += 1;
        } else {
            assert_eq!(plain[0], frames::RECORD_MARKER);
            let len = plain[1] as usize;
            let raw = plain[1..len + 6].to_vec();
            let r = HexRecord { address: u16::from_be_bytes([raw[1], raw[2]]), data: raw[4..raw.len() - 1].to_vec(), raw: raw.clone() };
            if 22 - 1 - raw.len() > 0 {
                queue.push_back(plain[1 + raw.len()..22].to_vec());
            }
            queue.push_back(f[25..64].to_vec());
            let mut rng = |n: usize| {
                let b = queue.pop_front().unwrap();
                assert_eq!(b.len(), n);
                b
            };
            rebuilt = frames::record_frame(&r, &key, &mut rng).unwrap();
            assert_eq!(ack[5], r.checksum()); // the device echoes the record checksum
            rec += 1;
        }
        assert_eq!(&rebuilt[..], &f[..]);
        assert!(frames::is_data_ack(ack, f));
        assert!(frames::echoes_frame(ack, f));
    }
    assert_eq!((erase, rec), (13, 398));
}

// ---- .sfm files --------------------------------------------------------------------------------------

fn make_sfm(text: &str) -> Vec<u8> {
    let mut plain = text.as_bytes().to_vec();
    let padded = (plain.len() + 15) / 16 * 16 + 16;
    plain.resize(padded, 0); // zero padded like the real files
    let key: [u8; 16] = [0x77, 0x0B, 0xAC, 0xD9, 0x28, 0x01, 0xCE, 0x8A, 0x30, 0x2D, 0xA2, 0x10, 0xCD, 0x24, 0x8D, 0x1F];
    let len = plain.len();
    let enc = cbc::Encryptor::<aes::Aes128>::new(&key.into(), &[0u8; 16].into())
        .encrypt_padded_mut::<NoPadding>(&mut plain, len)
        .unwrap()
        .to_vec();
    let mut out = vec![0u8; 16];
    out.extend(enc);
    out
}

fn rec(addr: u16, data: &[u8]) -> String {
    let mut raw = vec![data.len() as u8, (addr >> 8) as u8, addr as u8, 0];
    raw.extend_from_slice(data);
    let sum = raw.iter().fold(0u8, |a, &b| a.wrapping_add(b));
    raw.push(0u8.wrapping_sub(sum));
    format!(":{}", raw.iter().map(|b| format!("{b:02X}")).collect::<String>())
}

const EOF_LINE: &str = ":00000001FF";

#[test]
fn parses_a_wellformed_file_after_decrypting() {
    let text = format!("@0822MAXMK2\r\n$0400\r\n$0600\r\n{}\r\n{}\r\n{}\r\n", rec(0x0476, &[1, 2, 3]), rec(0x0486, &[0u8; 16]), EOF_LINE);
    let f = SfmFile::parse(&make_sfm(&text)).unwrap();
    assert_eq!(f.bootloader_id, "0822");
    assert_eq!(f.model, "MAXMK2");
    assert_eq!(f.erase_pages, vec![0x0400, 0x0600]);
    assert_eq!(f.records.len(), 2);
    assert_eq!(f.address_range(), (0x0476, 0x0495));
}

#[test]
fn rejects_malformed_text() {
    let bad_sum = "@0822MAXMK2\r\n$0400\r\n:10047600E4F590121513D28CB281E4000000000000FF\r\n:00000001FF\r\n";
    for text in ["no header\r\n", bad_sum] {
        assert!(SfmFile::parse_text([0u8; 16], text.as_bytes()).is_err(), "{text}");
    }
}

#[test]
fn rejects_missing_eof_records_outside_erased_pages_and_long_records() {
    let hdr = "@0822MAXMK2\r\n$0400\r\n";
    let parse = |t: String| SfmFile::parse_text([0u8; 16], t.as_bytes());
    assert!(parse(format!("{hdr}{}\r\n", rec(0x0476, &[0; 4]))).is_err()); // no EOF
    assert!(parse(format!("{hdr}{}\r\n{EOF_LINE}\r\n", rec(0x0A00, &[0; 4]))).is_err()); // not erased
    assert!(parse(format!("{hdr}{}\r\n{EOF_LINE}\r\n", rec(0x0476, &[0; 17]))).is_err()); // too long
}

#[test]
fn rejects_wrong_size_files() {
    assert!(SfmFile::parse(&[0u8; 40]).is_err());
}

#[test]
fn real_vendor_files_parse_if_present() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let p = format!("{dir}/Axon_MAX_MK2_Servo_Mode (3).sfm");
    if let Ok(bytes) = std::fs::read(&p) {
        let f = SfmFile::parse(&bytes).unwrap();
        assert_eq!((f.bootloader_id.as_str(), f.model.as_str()), ("0822", "MAXMK2"));
        assert_eq!((f.erase_pages.len(), f.records.len()), (13, 398));
        let (lo, hi) = f.address_range();
        assert!((0x0400..=0x1C5F).contains(&lo) && (0x0400..=0x1C5F).contains(&hi));
    } // the vendor file is not part of the repo
}

// ---- flasher against the simulated device -------------------------------------------------------------

fn run_flash(dev: &mut SimulatedDevice, image: &SfmFile) -> Result<Vec<FlashProgress>, axon_core::update::FlashError> {
    let mut seen = Vec::new();
    let mut rng = |n: usize| random_bytes(n);
    flash(dev, image, &FlashOptions::default(), &mut rng, &mut |p| seen.push(p))?;
    Ok(seen)
}

#[test]
fn flash_writes_exactly_the_image_into_the_simulated_flash() {
    let image = image_from_capture(&load_capture());
    let mut dev = SimulatedDevice::new();
    let seen = run_flash(&mut dev, &image).unwrap();

    assert!(dev.finished);
    let mut expected = BTreeMap::new();
    for r in &image.records {
        for (i, b) in r.data.iter().enumerate() {
            expected.insert(r.address + i as u16, *b);
        }
    }
    assert_eq!(dev.flash, expected);
    // pulse-off + enter + challenge + 13 erase + 398 records + finish
    assert_eq!(dev.frames_seen, 1 + 1 + 1 + 13 + 398 + 1);
    assert_eq!(seen.last().unwrap().phase, "Done");
}

#[test]
fn a_few_corrupted_acks_are_retried_and_the_flash_still_succeeds() {
    let image = image_from_capture(&load_capture());
    let mut dev = SimulatedDevice::new();
    dev.corrupt_next_acks = 3;
    run_flash(&mut dev, &image).unwrap();
    assert!(dev.finished);
    assert_eq!(dev.flash.len(), image.records.iter().map(|r| r.data.len()).sum::<usize>());
}

#[test]
fn persistent_bad_acks_abort_and_warn_that_the_servo_may_be_unbootable() {
    let image = image_from_capture(&load_capture());
    let mut dev = SimulatedDevice::new();
    dev.corrupt_next_acks = 1000;
    let err = run_flash(&mut dev, &image).unwrap_err();
    assert!(err.servo_may_be_unbootable);
    assert!(!dev.finished);
}

#[test]
fn wrong_bootloader_id_is_refused_before_anything_is_erased() {
    let image = image_from_capture(&load_capture());
    let mut dev = SimulatedDevice::new();
    dev.bootloader_id = "0915".into();
    let err = run_flash(&mut dev, &image).unwrap_err();
    assert!(!err.servo_may_be_unbootable);
    assert_eq!(dev.frames_seen, 3); // pulse-off, the harmless enter frame and the clean-up finish frame
    assert!(dev.flash.is_empty());
}

#[test]
fn probe_reports_the_bootloader_id_without_erasing() {
    let mut dev = SimulatedDevice::new();
    assert_eq!(probe_bootloader(&mut dev, &FlashOptions::default()).unwrap(), "0822");
    assert_eq!(dev.frames_seen, 1);
}

#[test]
fn without_pulse_off_the_device_garbles_data_acks_like_the_real_programmer_did() {
    // Reproduces the first real-hardware failure: enter + challenge fine, first erase frame acked with garbage.
    use axon_core::ProgrammerLink;
    use std::time::Duration;
    let mut dev = SimulatedDevice::new();
    let t = Duration::from_secs(1);
    dev.exchange(&frames::enter_frame(), &frames::is_enter_reply, t).unwrap();
    let ch = random_bytes(REGION_LEN);
    let reply = dev.exchange(&frames::challenge_frame(&ch).unwrap(), &|r| frames::is_challenge_reply(r, &ch), t).unwrap();
    let key = derive_key(&ch, &reply).unwrap();
    let mut zeros = |n: usize| vec![0u8; n];
    let frame = frames::erase_page_frame(0x0400, &key, &mut zeros);
    let ack = dev.exchange(&frame, &|r| frames::is_data_ack(r, &frame), t).unwrap();
    assert_ne!(ack[5], frames::ERASE_ACK);
}

// ---- every vendor firmware tracked in the repo ----------------------------------------------------------

#[test]
fn all_tracked_vendor_firmwares_parse_and_flash_into_the_simulated_device() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/original");
    let Ok(entries) = std::fs::read_dir(dir) else { return }; // not every checkout has the firmware folder
    let mut seen = 0;
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("sfm") {
            continue;
        }
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let image = SfmFile::load(&path).unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(!image.model.is_empty() && !image.erase_pages.is_empty() && !image.records.is_empty(), "{name}");

        let mut dev = SimulatedDevice::new();
        dev.bootloader_id = image.bootloader_id.clone();
        run_flash(&mut dev, &image).unwrap_or_else(|err| panic!("{name}: flash failed: {err}"));
        let expected: usize = image.records.iter().map(|r| r.data.len()).sum();
        assert!(dev.finished && dev.flash.len() == expected, "{name}");
        println!("{name}: model {}, bootloader {}, {} pages, {} records", image.model, image.bootloader_id, image.erase_pages.len(), image.records.len());
        seen += 1;
    }
    assert!(seen > 0 || !std::path::Path::new(dir).exists());
}

// ---- the flash-range guard: the bootloader must never be erased ---------------------------------------------

#[test]
fn images_that_touch_the_bootloader_area_are_refused_when_parsed() {
    let parse = |t: String| SfmFile::parse_text([0u8; 16], t.as_bytes());
    let ok_rec = rec(0x0476, &[1, 2, 3]);
    // erase pages below the application area (0x0000 is the start of the bootloader)
    for page in ["$0000", "$0200", "$03FF"] {
        let e = parse(format!("@0822MAXMK2
{page}
{ok_rec}
{EOF_LINE}
")).unwrap_err().to_string();
        assert!(e.contains("outside the application area"), "{page}: {e}");
    }
    // a record below 0x0400, even when its page is "erased" by a line we also reject
    let low = parse(format!("@0822MAXMK2
$0000
{}
{EOF_LINE}
", rec(0x0010, &[9])));
    assert!(low.is_err());
}

#[test]
fn images_beyond_the_vendor_range_or_off_page_boundaries_are_refused() {
    let parse = |t: String| SfmFile::parse_text([0u8; 16], t.as_bytes());
    let ok_rec = rec(0x0476, &[1, 2, 3]);
    // above the last page the vendor images use (0x1C00)
    assert!(parse(format!("@0822MAXMK2
$0400
$1E00
{ok_rec}
{EOF_LINE}
")).is_err());
    // not on a 0x200 page boundary
    assert!(parse(format!("@0822MAXMK2
$0401
{ok_rec}
{EOF_LINE}
")).is_err());
}

#[test]
fn the_whole_vendor_range_is_still_allowed() {
    let parse = |t: String| SfmFile::parse_text([0u8; 16], t.as_bytes());
    // first and last pages the vendor images use, with data at the very first and very last allowed bytes
    let text = format!("@0822MAXMK2
$0400
$1C00
{}
{}
{EOF_LINE}
", rec(0x0400, &[1]), rec(0x1DFF, &[2]));
    let image = parse(text).expect("0x0400 and 0x1C00..0x1DFF are inside the vendor range");
    assert_eq!(image.erase_pages, vec![0x0400, 0x1C00]);
}

#[test]
fn the_flasher_refuses_a_hand_built_image_before_sending_a_single_frame() {
    // Build the image by hand so the parser's check is bypassed, with an erase page inside the bootloader.
    let mut image = image_from_capture(&load_capture());
    image.erase_pages.insert(0, 0x0000);
    let mut dev = SimulatedDevice::new();
    let err = run_flash(&mut dev, &image).unwrap_err();
    assert!(err.message.contains("outside the application area"), "{}", err.message);
    assert!(!err.servo_may_be_unbootable);
    assert_eq!(dev.frames_seen, 0, "no frame may be sent");
    assert!(dev.flash.is_empty());
}

#[test]
fn every_tracked_vendor_firmware_passes_the_guard() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../firmware/original");
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        if e.path().extension().and_then(|x| x.to_str()) == Some("sfm") {
            let name = e.file_name().to_string_lossy().to_string();
            SfmFile::load(e.path()).unwrap_or_else(|err| panic!("{name}: {err}")).check_flash_range().unwrap();
        }
    }
}

#[test]
fn recover_check_reports_the_bootloader_and_leaves_update_mode_without_erasing() {
    let mut dev = SimulatedDevice::new();
    let info = check_bootloader(&mut dev, &FlashOptions::default()).unwrap();
    assert_eq!((info.version.as_str(), info.id.as_str()), ("V0.3", "0822"));
    assert_eq!(dev.frames_seen, 3); // pulse-off, enter, finish
    assert!(dev.flash.is_empty());
}

#[test]
fn recover_check_fails_with_a_message_when_nothing_answers() {
    use axon_core::{Error, ProgrammerLink};
    use std::time::Duration;
    struct Dead;
    impl ProgrammerLink for Dead {
        fn exchange(&mut self, _f: &[u8], _ok: &dyn Fn(&[u8]) -> bool, _t: Duration) -> Result<Vec<u8>, Error> {
            Err(Error::Timeout("no reply".into()))
        }
    }
    let msg = check_bootloader(&mut Dead, &FlashOptions::default()).unwrap_err();
    assert!(msg.contains("did not answer") && msg.contains("no answer"), "{msg}");
}

// ---- the v1 programmer ---------------------------------------------------------------------------------

mod v1_flash {
    use std::collections::BTreeMap;

    use axon_core::sim::SimulatedDevice;
    use axon_core::update::frames;
    use axon_core::update::{check_bootloader, flash, probe_bootloader, FlashOptions, SfmFile};
    use axon_core::v1::SimulatedV1Device;

    use super::common::random_bytes;

    fn sfw(name: &str) -> SfmFile {
        let bytes = std::fs::read(format!("{}/../../firmware/original/{name}", env!("CARGO_MANIFEST_DIR"))).expect("vendor firmware");
        SfmFile::parse(&bytes).unwrap()
    }

    fn run(dev: &mut dyn axon_core::link::ProgrammerLink, image: &SfmFile) -> Result<(), axon_core::update::FlashError> {
        let mut rng = |n: usize| random_bytes(n);
        flash(dev, image, &FlashOptions::default(), &mut rng, &mut |_| {})
    }

    #[test]
    fn the_v1_frames_match_the_stock_software_capture() {
        // docs/captures/v1-firmware-update-hid.txt: enter reply, finish frame and its echo
        let enter_reply = hex("04010001025630 2e33 0801".replace(' ', "").as_str());
        assert!(frames::is_enter_reply_v1(&enter_reply));
        assert!(!frames::is_enter_reply(&enter_reply), "the v2 check must not accept the v1 reply");
        assert_eq!(frames::bootloader_version(&enter_reply), "V0.3");
        assert_eq!(frames::bootloader_id(&enter_reply), "0801");
        assert_eq!(frames::finish_frame_v1()[..6], [0x04, 0x83, 0x16, 0xFF, 0x55, 0xAA]);
        assert!(frames::is_finish_reply_v1(&hex("040100ff55aa544314134e")));
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn a_v1_firmware_flashes_into_the_simulated_v1_bootloader() {
        for name in ["Axon_Mini_Servo_Mode (1).sfw", "Axon_Max_CR_Mode (2).sfw"] {
            let image = sfw(name);
            let mut dev = SimulatedV1Device::new();
            run(&mut dev, &image).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(dev.boot.finished, "{name}");
            let mut expected = BTreeMap::new();
            for r in &image.records {
                for (i, b) in r.data.iter().enumerate() {
                    expected.insert(r.address + i as u16, *b);
                }
            }
            assert_eq!(dev.boot.flash, expected, "{name}");
            assert_eq!(dev.boot.erased_pages.len(), image.erase_pages.len(), "{name}");
            assert_eq!(dev.boot.nonzero_tails, 0, "the v1 frames carry zeros after the 22 encrypted bytes");
            // enter + challenge + erases + records + finish, and no pulse-off frame
            assert_eq!(dev.frames_seen.len(), 1 + 1 + image.erase_pages.len() + image.records.len() + 1, "{name}");
            assert!(dev.frames_seen.iter().all(|f| f[1] != 0x91 && f[1] != 0xAC), "{name}: no v2 preparation frame");
            assert!(!dev.link_broken);
        }
    }

    #[test]
    fn a_v2_firmware_is_refused_by_a_v1_bootloader_before_anything_is_erased() {
        let image = SfmFile::load(format!("{}/../../firmware/original/Axon_MINI_MK2_Servo_Mode.sfm", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let mut dev = SimulatedV1Device::new();
        let err = run(&mut dev, &image).unwrap_err();
        assert!(!err.servo_may_be_unbootable, "{err}");
        assert!(err.message.contains("0822") && err.message.contains("0801"), "{err}");
        assert!(dev.boot.erased_pages.is_empty() && dev.boot.flash.is_empty());
    }

    #[test]
    fn a_v1_firmware_is_refused_by_a_v2_bootloader_before_anything_is_erased() {
        let image = sfw("Axon_Mini_Servo_Mode (1).sfw");
        let mut dev = SimulatedDevice::new();
        let err = run(&mut dev, &image).unwrap_err();
        assert!(!err.servo_may_be_unbootable, "{err}");
        assert!(dev.flash.is_empty());
    }

    #[test]
    fn the_recover_pre_check_and_the_probe_work_on_a_v1_programmer() {
        let mut dev = SimulatedV1Device::new();
        let info = check_bootloader(&mut dev, &FlashOptions::default()).unwrap();
        assert_eq!((info.version.as_str(), info.id.as_str()), ("V0.3", "0801"));
        assert!(dev.boot.erased_pages.is_empty(), "nothing is erased by the pre-check");
        let mut dev = SimulatedV1Device::new();
        assert_eq!(probe_bootloader(&mut dev, &FlashOptions::default()).unwrap(), "0801");
    }
}
