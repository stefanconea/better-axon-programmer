//! Command line for the Axon MK2 servo programmer.
//!
//! ```text
//! axon-cli info  [--sim]                read identity and settings (read only)
//! axon-cli dump  [--sim]                print the raw 59-byte settings block as hex
//! axon-cli pulse <500..2500> --yes      MOVE the servo to that pulse width (us), clamped
//! axon-cli set [--damping N ...] --yes  WRITE the named settings (only those), then read back and check
//! axon-cli restore <hex> --yes          WRITE a saved 59-byte settings block back (its 44 writable bytes), read back, check
//! axon-cli bootprobe [--sim]            ask the programmer for its bootloader id (writes nothing)
//! axon-cli flash <file.sfm> --yes       ERASE and flash the servo with a firmware file
//! ```

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use axon_core::frame::hex;
use axon_core::link::ProgrammerLink;
use axon_core::sim::SimulatedDevice;
use axon_core::update::{self, FlashOptions, SfmFile};
use axon_core::{Client, ConfigBlock, EditableSettings, Sensitivity, ServoIdentity};
use axon_hid::HidLink;
use clap::{Parser, Subcommand};
use rand::Rng;

#[derive(Parser)]
#[command(name = "axon-cli", about = "Axon MK2 servo programmer", version)]
struct Cli {
    /// Use a simulated programmer and servo (no hardware).
    #[arg(long, global = true)]
    sim: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Read the servo's identity and settings (read only).
    Info,
    /// Print the raw 59-byte settings block as hex (read only).
    Dump,
    /// Move the servo to a pulse width in microseconds (clamped to 500..2500).
    Pulse {
        us: i32,
        /// Confirm: this physically moves the servo.
        #[arg(long)]
        yes: bool,
    },
    /// Ask the programmer for its bootloader id (writes nothing).
    Bootprobe,
    /// Write a saved settings block back (the output of `dump`): only its 44 writable bytes can be written; reads back
    /// and checks. For after a firmware update, which resets the settings to the image's defaults.
    Restore {
        /// The 59 bytes as hex (spaces allowed), as printed by `dump`.
        block: String,
        /// Confirm: this writes the servo's settings.
        #[arg(long)]
        yes: bool,
    },
    /// Change the named settings and write them (only those; every other byte goes back as read), then read the servo
    /// back and check. Prints the raw block first, as a backup. Every write reprograms a flash page on the servo.
    Set {
        /// Damping factor, 0..=255.
        #[arg(long)]
        damping: Option<u8>,
        /// Sensitivity: low, medium, high or ultra.
        #[arg(long)]
        sensitivity: Option<String>,
        /// PWM power in percent.
        #[arg(long)]
        pwm_power: Option<f32>,
        /// Soft start level, 1..=11.
        #[arg(long)]
        soft_start: Option<u8>,
        /// Centre offset, -100..=100.
        #[arg(long, allow_hyphen_values = true)]
        neutral: Option<f32>,
        /// Left range, 10..=255.
        #[arg(long)]
        left_range: Option<f32>,
        /// Right range, 10..=255.
        #[arg(long)]
        right_range: Option<f32>,
        /// Inversion: on or off.
        #[arg(long)]
        inversion: Option<String>,
        /// Confirm: this writes the servo's settings.
        #[arg(long)]
        yes: bool,
    },
    /// Erase the servo's firmware and flash a .sfm file.
    Flash {
        file: PathBuf,
        /// Confirm: this erases the servo's firmware and settings.
        #[arg(long)]
        yes: bool,
    },
    /// Write a copy of a Servo Mode .sfm with its startup beep replaced by a custom jingle (no servo needed).
    Jingle {
        /// The stock or other Servo Mode image to start from.
        input: PathBuf,
        /// Where to write the patched image.
        output: PathBuf,
        /// An RTTTL ringtone, like "Name:b=95,o=5,d=4:c4,8c6,8d#6". Default: the built-in jingle.
        #[arg(long)]
        rtttl: Option<String>,
        /// Pitch correction in percent (100 = as written).
        #[arg(long, default_value_t = 100)]
        scale: u16,
    },
}

fn open_link(sim: bool) -> Result<Box<dyn ProgrammerLink>, String> {
    Ok(if sim { Box::new(SimulatedDevice::new()) } else { Box::new(HidLink::open().map_err(|e| e.to_string())?) })
}

/// The commands that work with a v1 programmer (VID 0x0471): the bootloader check and the firmware flash. Everything else on a
/// v1 servo is done in the app.
fn run_v1(link: Box<dyn ProgrammerLink>, cmd: Cmd) -> Result<u8, String> {
    use axon_core::v1::V1Client;
    let mut v = V1Client::new(link);
    println!("Connected: {}", v.description());
    v.handshake().map_err(|e| e.to_string())?;
    match cmd {
        Cmd::Bootprobe => {
            let info = update::check_bootloader(&mut v.link, &FlashOptions::default())?;
            println!("Bootloader: {} / id {}", info.version, info.id);
            Ok(0)
        }
        Cmd::Flash { file, yes } => {
            let image = SfmFile::load(&file).map_err(|e| e.to_string())?;
            let (lo, hi) = image.address_range();
            println!(
                "Firmware: model {}, bootloader {}, {} pages, {} records, 0x{lo:04X}..0x{hi:04X}",
                image.model,
                image.bootloader_id,
                image.erase_pages.len(),
                image.records.len()
            );
            // The same check as the stock program: the firmware must be for this servo model. (A Mini and a Max share the
            // bootloader id 0801, so the id alone would not stop a wrong-model flash.) Plug the servo in after the software
            // connected, as the v1 programmer needs.
            let mut found = None;
            for _ in 0..20 {
                if let Some(id) = v.try_read_identity().map_err(|e| e.to_string())? {
                    found = Some(id);
                    break;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            let Some(_) = found else {
                eprintln!("Programmer found, but no servo is attached. Plug the servo in now that the software is connected, then run the command again.");
                return Ok(3);
            };
            let model = v.read_block().map_err(|e| e.to_string())?.model();
            println!("Servo model: {model}");
            if !model.eq_ignore_ascii_case(&image.model) {
                eprintln!("This firmware is for {} but the servo is {}. Nothing was changed.", image.model, if model.is_empty() { "unknown".to_string() } else { model });
                return Ok(5);
            }
            if !yes {
                eprintln!("This ERASES the servo's firmware and settings. Re-run with --yes to confirm.");
                return Ok(2);
            }
            let mut last = String::new();
            let mut rng = |n: usize| {
                let mut b = vec![0u8; n];
                rand::thread_rng().fill(&mut b[..]);
                b
            };
            let mut progress = |p: update::FlashProgress| {
                if p.phase != last && (p.phase.starts_with("Erasing") || p.done % 50 == 0 || p.phase == "Done" || p.phase == "Finishing") {
                    println!("  {} ({}/{})", p.phase, p.done, p.total);
                }
                last = p.phase;
            };
            match update::flash(&mut v.link, &image, &FlashOptions::default(), &mut rng, &mut progress) {
                Ok(()) => {
                    println!("Flash finished. The servo restarts; its settings were reset by the update.");
                    Ok(0)
                }
                Err(e) => {
                    eprintln!("FLASH FAILED: {e}");
                    if e.servo_may_be_unbootable {
                        eprintln!("The servo may not start until it is flashed again. Run the same command again.");
                    }
                    Ok(4)
                }
            }
        }
        _ => Err("This is a v1 programmer (VID 0x0471). The command line tool supports flash and bootprobe for v1 servos; use the app for the rest.".into()),
    }
}

/// After the handshake the programmer needs a moment to find the servo (the app's monitor just keeps asking).
fn wait_for_servo(c: &mut Client<Box<dyn ProgrammerLink>>) -> Result<Option<ServoIdentity>, String> {
    for _ in 0..20 {
        if let Some(id) = c.try_read_identity().map_err(|e| e.to_string())? {
            return Ok(Some(id));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    Ok(None)
}

/// The settings with the named fields changed (everything else as read).
#[allow(clippy::too_many_arguments)]
fn edited(
    base: &EditableSettings,
    damping: Option<u8>,
    sensitivity: Option<&str>,
    pwm_power: Option<f32>,
    soft_start: Option<u8>,
    neutral: Option<f32>,
    left_range: Option<f32>,
    right_range: Option<f32>,
    inversion: Option<&str>,
) -> Result<EditableSettings, String> {
    let mut s = base.clone();
    if let Some(d) = damping {
        s.damping = d as f32;
    }
    if let Some(name) = sensitivity {
        let want = match name.to_ascii_lowercase().as_str() {
            "low" => Sensitivity::Low,
            "medium" => Sensitivity::Medium,
            "high" => Sensitivity::High,
            "ultra" | "ultra-high" | "ultrahigh" => Sensitivity::UltraHigh,
            other => return Err(format!("unknown sensitivity '{other}' (low, medium, high, ultra)")),
        };
        s.sensitivity = Some(want);
    }
    if let Some(p) = pwm_power {
        s.pwm_power = p.clamp(0.0, 100.0);
    }
    if let Some(l) = soft_start {
        if !(1..=11).contains(&l) {
            return Err("soft start must be 1..=11".into());
        }
        s.soft_start = Some(l);
    }
    if let Some(n) = neutral {
        s.neutral = n;
    }
    if let Some(l) = left_range {
        s.left_range = l;
    }
    if let Some(r) = right_range {
        s.right_range = r;
    }
    if let Some(i) = inversion {
        s.inversion = match i.to_ascii_lowercase().as_str() {
            "on" | "true" | "1" => true,
            "off" | "false" | "0" => false,
            other => return Err(format!("inversion must be on or off, not '{other}'")),
        };
    }
    Ok(s)
}

/// A settings block from the hex text `dump` prints (spaces allowed).
fn parse_block(text: &str) -> Result<ConfigBlock, String> {
    let bytes = axon_core::frame::from_hex(text).map_err(|e| e.to_string())?;
    ConfigBlock::new(&bytes).map_err(|e| e.to_string())
}

/// Addresses (1-based, as in the protocol doc) whose bytes differ.
fn differing(a: &ConfigBlock, b: &ConfigBlock) -> Vec<usize> {
    (1..=axon_core::config::BLOCK_SIZE).filter(|&addr| a.at(addr) != b.at(addr)).collect()
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn run(cli: Cli) -> Result<u8, String> {
    if let Cmd::Jingle { input, output, rtttl, scale } = &cli.cmd {
        let image = SfmFile::load(input).map_err(|e| e.to_string())?;
        let text = rtttl.clone().unwrap_or_else(|| update::jingle::DEFAULT_RTTTL.to_string());
        let (jingle, moved) = update::jingle::parse_rtttl(&text).map_err(|e| e.to_string())?;
        println!("Ringtone read; the tune was moved {moved:+} octaves to fit the servo's range (notes still outside it were moved on their own).");
        let (patched, plan) = update::jingle::apply(&image, &jingle, *scale).map_err(|e| e.to_string())?;
        std::fs::write(output, patched.to_bytes()).map_err(|e| e.to_string())?;
        println!("Jingle: {}", jingle.to_text());
        for e in &plan.entries {
            match e {
                update::jingle::Entry::Tone { n, bursts } => println!("  tone N={n} x{bursts}"),
                update::jingle::Entry::Rest { units } => println!("  rest {units} units"),
            }
        }
        println!("Sound about {:.0} ms (motor driven {:.0} ms). Wrote {}", plan.total_ms, plan.driven_ms, output.display());
        if plan.beyond_checked_length {
            println!("Note: the motor is driven for longer than the {:.0} ms the checks covered (3x the stock beep).", update::jingle::max_driven_ms());
        }
        return Ok(0);
    }
    let link = open_link(cli.sim)?;
    if link.generation() == axon_core::Generation::V1 {
        return run_v1(link, cli.cmd);
    }
    let mut c = Client::new(link);
    println!("Connected: {}", c.description());
    c.handshake().map_err(|e| e.to_string())?;

    match cli.cmd {
        Cmd::Jingle { .. } => unreachable!("handled before connecting"),
        Cmd::Bootprobe => {
            // The same safe sequence as the app's Recover check: free the wire, ask, then leave update mode again. (The
            // bare `probe_bootloader` asks without freeing the wire and without leaving: on real hardware that left the
            // programmer unresponsive until it was re-plugged.)
            let info = update::check_bootloader(&mut c.link, &FlashOptions::default())?;
            println!("Bootloader: {} / id {}", info.version, info.id);
            Ok(0)
        }

        Cmd::Set { damping, sensitivity, pwm_power, soft_start, neutral, left_range, right_range, inversion, yes } => {
            let Some(_) = wait_for_servo(&mut c)? else {
                eprintln!("Programmer found, but no servo is attached to it.");
                return Ok(3);
            };
            let before = c.read_block().map_err(|e| e.to_string())?;
            println!("Backup (raw block before the write):\n{}", hex(before.raw()));
            let base = EditableSettings::from_block(&before);
            let want = edited(&base, damping, sensitivity.as_deref(), pwm_power, soft_start, neutral, left_range, right_range, inversion.as_deref())?;
            if want == base {
                println!("Nothing to change: the servo already has these values.");
                return Ok(0);
            }
            let mut block = before.clone();
            want.apply(&mut block, &base);
            let planned = differing(&before, &block);
            let list = |b: &ConfigBlock, other: &ConfigBlock| -> String {
                differing(b, other).iter().map(|&a| format!("0x{a:02X}: {:02x} -> {:02x}", b.at(a), other.at(a))).collect::<Vec<_>>().join(", ")
            };
            println!("Bytes this write changes: {}", list(&before, &block));
            if !yes {
                eprintln!("This writes the servo's settings. Re-run with --yes to confirm.");
                return Ok(2);
            }
            c.write_block(&block).map_err(|e| format!("write failed: {e}"))?;
            std::thread::sleep(Duration::from_millis(300));
            let after = c.read_block().map_err(|e| format!("read-back failed: {e}"))?;
            let actual = differing(&before, &after);
            println!("Read back. Bytes that changed: {}", list(&before, &after));
            if actual != planned {
                eprintln!("UNEXPECTED: the servo does not hold exactly what was written (planned {planned:02x?}, changed {actual:02x?}).");
                return Ok(5);
            }
            println!("Write OK: the servo holds the new values and nothing else changed.");
            Ok(0)
        }

        Cmd::Restore { block, yes } => {
            let target = parse_block(&block)?;
            let Some(_) = wait_for_servo(&mut c)? else {
                eprintln!("Programmer found, but no servo is attached to it.");
                return Ok(3);
            };
            let current = c.read_block().map_err(|e| e.to_string())?;
            let writable = axon_core::config::WRITABLE_SIZE;
            let diff: Vec<usize> = differing(&current, &target).into_iter().filter(|&a| a <= writable).collect();
            let beyond: Vec<usize> = differing(&current, &target).into_iter().filter(|&a| a > writable).collect();
            if !beyond.is_empty() {
                println!("Note: bytes past the writable {writable} also differ ({beyond:02x?}) and cannot be written (model / date area).");
            }
            if diff.is_empty() {
                println!("The servo's writable settings are already identical to the saved block.");
                return Ok(0);
            }
            let list = diff.iter().map(|&a| format!("0x{a:02X}: {:02x} -> {:02x}", current.at(a), target.at(a))).collect::<Vec<_>>().join(", ");
            println!("Bytes this restore changes: {list}");
            if !yes {
                eprintln!("This writes the servo's settings. Re-run with --yes to confirm.");
                return Ok(2);
            }
            c.write_block(&target).map_err(|e| format!("write failed: {e}"))?;
            std::thread::sleep(Duration::from_millis(300));
            let after = c.read_block().map_err(|e| format!("read-back failed: {e}"))?;
            let wrong: Vec<usize> = differing(&after, &target).into_iter().filter(|&a| a <= writable).collect();
            if !wrong.is_empty() {
                eprintln!("UNEXPECTED: the servo does not hold the restored values at {wrong:02x?}.");
                return Ok(5);
            }
            println!("Restore OK: the servo's {writable} writable bytes now match the saved block.");
            Ok(0)
        }

        Cmd::Pulse { us, yes } => {
            if !yes {
                eprintln!("This moves the servo. Re-run with --yes to confirm.");
                return Ok(2);
            }
            let sent = c.set_pulse(us).map_err(|e| e.to_string())?;
            if sent as i32 == us {
                println!("Pulse sent: {sent} us");
            } else {
                println!("Pulse sent: {sent} us (clamped from {us}; allowed 500..2500)");
            }
            Ok(0)
        }

        Cmd::Flash { file, yes } => {
            let image = SfmFile::load(&file).map_err(|e| e.to_string())?;
            let (lo, hi) = image.address_range();
            println!(
                "Firmware: model {}, bootloader {}, {} pages, {} records, 0x{lo:04X}..0x{hi:04X}",
                image.model,
                image.bootloader_id,
                image.erase_pages.len(),
                image.records.len()
            );
            if !yes {
                eprintln!("This ERASES the servo's firmware and settings. Re-run with --yes to confirm.");
                return Ok(2);
            }
            let mut last = String::new();
            let mut rng = |n: usize| {
                let mut v = vec![0u8; n];
                rand::thread_rng().fill(&mut v[..]);
                v
            };
            let mut progress = |p: update::FlashProgress| {
                if p.phase != last && (p.phase.starts_with("Erasing") || p.done % 50 == 0 || p.phase == "Done" || p.phase == "Finishing") {
                    println!("  {} ({}/{})", p.phase, p.done, p.total);
                }
                last = p.phase;
            };
            match update::flash(&mut c.link, &image, &FlashOptions::default(), &mut rng, &mut progress) {
                Ok(()) => {
                    println!("Flash finished.");
                    Ok(0)
                }
                Err(e) => {
                    eprintln!("FLASH FAILED: {e}");
                    if e.servo_may_be_unbootable {
                        eprintln!("The servo may not start until it is flashed again. Run the same command again.");
                    }
                    Ok(4)
                }
            }
        }

        Cmd::Info | Cmd::Dump => {
            let Some(id) = wait_for_servo(&mut c)? else {
                eprintln!("Programmer found, but no servo is attached to it.");
                return Ok(3);
            };
            let block = c.read_block().map_err(|e| e.to_string())?;
            if matches!(cli.cmd, Cmd::Dump) {
                println!("{}", hex(block.raw()));
                return Ok(0);
            }
            println!("Firmware     : {} (device 0x{:02X})", id.firmware(), id.device_code);
            println!("Model        : {}", block.model());
            println!("Serial       : {}", block.serial());
            match block.manufacture_date() {
                Some((y, m, d)) => println!("Manufactured : {d:02}/{m:02}/{y}"),
                None => println!("Manufactured : unknown"),
            }
            match block.sensitivity() {
                Some(s) => println!("Sensitivity  : {}", s.label()),
                None => println!("Sensitivity  : unknown value 0x{:02X}", block.at(0x03)),
            }
            println!("Damping      : {}", block.damping());
            println!("PWM power    : {}%", block.pwm_power_percent());
            println!("Inversion    : {}", block.inversion());
            println!("Left range   : {}", block.left_range());
            println!("Right range  : {}", block.right_range());
            println!("Center offset: {}", block.neutral());
            for l in 1..=3 {
                println!("Over load {l}  : {} s, {}%", block.over_load_seconds(l), block.over_load_percent(l));
            }
            Ok(0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axon_core::sim::REAL_MAXMK2_HEX;

    fn base() -> EditableSettings {
        let b = ConfigBlock::new(&axon_core::frame::from_hex(REAL_MAXMK2_HEX).unwrap()).unwrap();
        EditableSettings::from_block(&b)
    }

    #[test]
    fn set_changes_only_the_named_fields() {
        let b = base();
        let s = edited(&b, Some(121), None, None, None, None, None, None, None).unwrap();
        assert_eq!(s.damping, 121.0);
        assert_eq!(EditableSettings { damping: b.damping, ..s.clone() }, b, "only damping differs");
        assert_eq!(edited(&b, None, None, None, None, None, None, None, None).unwrap(), b, "nothing named: nothing changes");
        let s = edited(&b, None, Some("Ultra"), None, Some(5), Some(-3.0), None, None, Some("off")).unwrap();
        assert_eq!((s.sensitivity, s.soft_start, s.neutral, s.inversion), (Some(Sensitivity::UltraHigh), Some(5), -3.0, false));
    }

    #[test]
    fn a_dumped_block_parses_back_and_a_bad_one_is_refused() {
        let b = ConfigBlock::new(&axon_core::frame::from_hex(REAL_MAXMK2_HEX).unwrap()).unwrap();
        assert_eq!(parse_block(&hex(b.raw())).unwrap(), b);
        assert_eq!(parse_block(REAL_MAXMK2_HEX).unwrap(), b, "spaces are fine");
        assert!(parse_block("3e78").is_err(), "too short");
        assert!(parse_block("zz").is_err(), "not hex");
    }

    #[test]
    fn set_rejects_bad_values() {
        let b = base();
        assert!(edited(&b, None, Some("loud"), None, None, None, None, None, None).is_err());
        assert!(edited(&b, None, None, None, Some(12), None, None, None, None).is_err());
        assert!(edited(&b, None, None, None, None, None, None, None, Some("maybe")).is_err());
    }
}
