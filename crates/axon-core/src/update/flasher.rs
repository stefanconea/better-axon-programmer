//! Flashes an [`SfmFile`] through the programmer: free the signal wire, enter update mode, exchange the challenge,
//! erase the pages, send every record, finish. Stops at the first reply that is not what the protocol promises. The
//! programmer, not the servo's own software, drives the servo into its bootloader, so this also works on a servo
//! whose firmware no longer answers.

use std::fmt;
use std::time::Duration;

use super::frames::{self, Rng};
use super::sfm::SfmFile;
use crate::error::Error;
use crate::link::{Generation, ProgrammerLink};
use crate::pulse;

#[derive(Clone, Debug)]
pub struct FlashProgress {
    pub phase: String,
    pub done: usize,
    pub total: usize,
}

impl FlashProgress {
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.done as f32 / self.total as f32
        }
    }
}

#[derive(Clone, Debug)]
pub struct FlashError {
    pub message: String,
    /// True once the first erase command was sent: the servo's old firmware may be gone, so it may not start until it
    /// is flashed again (use Recover with the same file).
    pub servo_may_be_unbootable: bool,
}

impl fmt::Display for FlashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FlashError {}

#[derive(Clone, Debug)]
pub struct FlashOptions {
    /// Retransmissions of one frame whose ack is wrong, before giving up (the stock program also retries).
    pub max_retries: u32,
    pub ack_timeout: Duration,
}

impl Default for FlashOptions {
    fn default() -> Self {
        Self { max_retries: 3, ack_timeout: Duration::from_secs(2) }
    }
}

/// The pieces of the update that differ between the v2 programmer and the v1 programmer.
struct Style {
    v1: bool,
}

impl Style {
    fn of(link: &dyn ProgrammerLink) -> Self {
        Self { v1: link.generation() == Generation::V1 }
    }
    fn is_enter_reply(&self) -> fn(&[u8]) -> bool {
        if self.v1 { frames::is_enter_reply_v1 } else { frames::is_enter_reply }
    }
    fn finish_frame(&self) -> crate::frame::Frame {
        if self.v1 { frames::finish_frame_v1() } else { frames::finish_frame() }
    }
    fn is_finish_reply(&self) -> fn(&[u8]) -> bool {
        if self.v1 { frames::is_finish_reply_v1 } else { frames::is_finish_reply }
    }
    /// The v1 programmer needs no pulse-off step (it frees the servo's wire itself); the stock v1 software sends none.
    fn needs_pulse_off(&self) -> bool {
        !self.v1
    }
    /// Data frames: the stock v1 software pads with zeros after the 22 encrypted bytes, the v2 one with random bytes.
    fn shape(&self, mut frame: crate::frame::Frame) -> crate::frame::Frame {
        if self.v1 {
            frame[3 + frames::REGION_LEN..].fill(0);
        }
        frame
    }
}

/// Phase 1 only: asks the bootloader who it is. Safe, nothing is erased or written. Returns the bootloader id.
pub fn probe_bootloader(link: &mut dyn ProgrammerLink, opts: &FlashOptions) -> Result<String, Error> {
    let style = Style::of(link);
    let enter = link.exchange(&frames::enter_frame(), &style.is_enter_reply(), opts.ack_timeout)?;
    Ok(frames::bootloader_id(&enter))
}

/// What the bootloader said about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootloaderInfo {
    pub version: String,
    pub id: String,
}

/// The Recover pre-check: free the signal wire (pulse-off), ask the bootloader who it is, then leave update mode again
/// with the finish frame, which is what the stock program sends when it stops before erasing anything. Nothing is
/// erased or written. `Err` carries a message for the user: the programmer or the bootloader did not answer.
pub fn check_bootloader(link: &mut dyn ProgrammerLink, opts: &FlashOptions) -> Result<BootloaderInfo, String> {
    let style = Style::of(link);
    if style.needs_pulse_off() {
        link.exchange(&pulse::pulse_off_frame(), &pulse::is_pulse_off_reply, opts.ack_timeout)
            .map_err(|e| io(e, "The programmer did not answer the preparation frame"))?;
    }
    let enter = link
        .exchange(&frames::enter_frame(), &style.is_enter_reply(), opts.ack_timeout)
        .map_err(|e| io(e, "The bootloader did not respond"))?;
    let info = BootloaderInfo { version: frames::bootloader_version(&enter), id: frames::bootloader_id(&enter) };
    let _ = link.exchange(&style.finish_frame(), &style.is_finish_reply(), opts.ack_timeout);
    Ok(info)
}

pub fn flash(
    link: &mut dyn ProgrammerLink,
    image: &SfmFile,
    opts: &FlashOptions,
    rng: Rng,
    progress: &mut dyn FnMut(FlashProgress),
) -> Result<(), FlashError> {
    // Defence in depth: the image may have been built by hand rather than parsed. Nothing is sent if it fails.
    if let Err(e) = image.check_flash_range() {
        return Err(FlashError { message: e.to_string(), servo_may_be_unbootable: false });
    }
    let mut erased = false;
    let result = run(link, image, opts, rng, progress, &mut erased);
    match result {
        Ok(()) => Ok(()),
        Err(e) => {
            if !erased {
                // Nothing was erased: leave update mode the way the stock program does (it sends the finish frame).
                let style = Style::of(link);
                let _ = link.exchange(&style.finish_frame(), &style.is_finish_reply(), opts.ack_timeout);
            }
            Err(FlashError { message: e, servo_may_be_unbootable: erased })
        }
    }
}

fn io(e: Error, what: &str) -> String {
    match e {
        Error::Timeout(_) => format!("{what} (no answer from the programmer)"),
        other => format!("{what}: {other}"),
    }
}

fn run(
    link: &mut dyn ProgrammerLink,
    image: &SfmFile,
    opts: &FlashOptions,
    rng: Rng,
    progress: &mut dyn FnMut(FlashProgress),
    erased: &mut bool,
) -> Result<(), String> {
    let style = Style::of(link);
    let total = image.erase_pages.len() + image.records.len();
    let mut done = 0usize;
    let mut report = |phase: String, done: usize| progress(FlashProgress { phase, done, total });

    // 0. free the signal wire (the stock program does this before every update)
    report("Preparing".into(), 0);
    if style.needs_pulse_off() {
        link.exchange(&pulse::pulse_off_frame(), &pulse::is_pulse_off_reply, opts.ack_timeout)
            .map_err(|e| io(e, "The update preparation failed"))?;
    }

    // 1. enter update mode and check the image is for this bootloader
    report("Entering update mode".into(), 0);
    let enter = link
        .exchange(&frames::enter_frame(), &style.is_enter_reply(), opts.ack_timeout)
        .map_err(|e| io(e, "The update request failed"))?;
    let boot_id = frames::bootloader_id(&enter);
    if !boot_id.eq_ignore_ascii_case(&image.bootloader_id) {
        return Err(format!(
            "This firmware is for bootloader {}, but the programmer reports {} / {}. Nothing was changed.",
            image.bootloader_id,
            frames::bootloader_version(&enter),
            boot_id
        ));
    }

    // 2. challenge: the device's answer fixes the key for the whole session
    let challenge = rng(frames::REGION_LEN);
    let chal_frame = frames::challenge_frame(&challenge).map_err(|e| e.to_string())?;
    let reply = link
        .exchange(&chal_frame, &|r| frames::is_challenge_reply(r, &challenge), opts.ack_timeout)
        .map_err(|e| io(e, "The key exchange failed"))?;
    let key = frames::derive_key(&challenge, &reply).map_err(|e| e.to_string())?;

    // 3. erase pages (from here on the old firmware is being destroyed)
    for &page in &image.erase_pages {
        report(format!("Erasing 0x{page:04X}"), done);
        let frame = style.shape(frames::erase_page_frame(page, &key, rng));
        *erased = true; // from the moment an erase command is sent, the old firmware may already be gone
        send_data(link, &frame, frames::ERASE_ACK, opts, &format!("erase page 0x{page:04X}"))?;
        done += 1;
    }

    // 4. data records, in file order
    for rec in &image.records {
        if done % 8 == 0 {
            report(format!("Writing 0x{:04X}", rec.address), done);
        }
        let frame = style.shape(frames::record_frame(rec, &key, rng).map_err(|e| e.to_string())?);
        send_data(link, &frame, rec.checksum(), opts, &format!("record at 0x{:04X}", rec.address))?;
        done += 1;
    }

    // 5. finish
    report("Finishing".into(), done);
    link.exchange(&style.finish_frame(), &style.is_finish_reply(), opts.ack_timeout)
        .map_err(|e| io(e, "The programmer did not confirm the end of the update"))?;
    report("Done".into(), total);
    Ok(())
}

/// Sends one data frame and requires the ack: byte 5 must equal `expected_ack` (0x55 for erase, the record's checksum
/// for data) and the rest of the frame must be echoed. Resends on a bad ack.
fn send_data(link: &mut dyn ProgrammerLink, frame: &[u8], expected_ack: u8, o: &FlashOptions, what: &str) -> Result<(), String> {
    let mut attempt = 0u32;
    loop {
        match link.exchange(frame, &|r| frames::is_data_ack(r, frame), o.ack_timeout) {
            Ok(ack) => {
                if ack[5] == expected_ack && frames::echoes_frame(&ack, frame) {
                    return Ok(());
                }
                if attempt >= o.max_retries {
                    return Err(format!(
                        "The device rejected {what} (ack 0x{:02X}, expected 0x{expected_ack:02X}) after {} tries.",
                        ack[5],
                        attempt + 1
                    ));
                }
            }
            Err(Error::Timeout(_)) => {
                if attempt >= o.max_retries {
                    return Err(format!("No ack for {what}."));
                }
            }
            Err(e) => return Err(format!("{what}: {e}")),
        }
        attempt += 1;
    }
}
