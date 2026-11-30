//! Command line for the Axon MK2 servo programmer.
//!
//! ```text
//! axon-cli info  [--sim]                read identity and settings (read only)
//! axon-cli dump  [--sim]                print the raw 59-byte settings block as hex
//! axon-cli pulse <500..2500> --yes      MOVE the servo to that pulse width (us), clamped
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
use axon_core::{Client, ServoIdentity};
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

fn open(sim: bool) -> Result<Client<Box<dyn ProgrammerLink>>, String> {
    let link: Box<dyn ProgrammerLink> = if sim {
        Box::new(SimulatedDevice::new())
    } else {
        Box::new(HidLink::open().map_err(|e| e.to_string())?)
    };
    if link.generation() == axon_core::Generation::V1 {
        return Err("This is a v1 programmer (VID 0x0471). The command line tool supports v2 (MK2) servos only so far; use the app for v1 servos.".into());
    }
    Ok(Client::new(link))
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
    let mut c = open(cli.sim)?;
    println!("Connected: {}", c.description());
    c.handshake().map_err(|e| e.to_string())?;

    match cli.cmd {
        Cmd::Jingle { .. } => unreachable!("handled before connecting"),
        Cmd::Bootprobe => {
            let id = update::probe_bootloader(&mut c.link, &FlashOptions::default()).map_err(|e| e.to_string())?;
            println!("Bootloader id: {id}");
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
