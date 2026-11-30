//! Read-only watch for the v2 (MK2) programmer: reads the servo's settings, then polls telemetry (0xAF, answered by the
//! programmer itself; no identity requests reach the servo meanwhile) every 100 ms for the given seconds, printing the
//! raw reply whenever it changes, then reads the settings again and lists every byte that changed. Made to see what
//! the programmer's hidden joystick modes do (for example holding the joystick down to set the servo's zero).
//! Never writes. `cargo run -p axon-hid --example v2watch -- 90`
use std::time::{Duration, Instant};

use axon_core::frame::hex;
use axon_core::link::{Generation, ProgrammerLink};
use axon_core::{Client, ConfigBlock};
use axon_hid::HidLink;

fn read_settings(c: &mut Client<HidLink>, when: &str) -> Option<ConfigBlock> {
    match c.read_identity().and_then(|_| c.read_block()) {
        Ok(b) => {
            println!("{when}: neutral {} (bytes 0x17..0x18 = {:02x} {:02x})", b.neutral(), b.at(0x17), b.at(0x18));
            println!("{when}: block {}", hex(b.raw()));
            Some(b)
        }
        Err(e) => {
            println!("{when}: read failed: {e}");
            None
        }
    }
}

fn main() {
    let seconds: u64 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(90);
    let link = match HidLink::open() {
        Ok(l) => l,
        Err(e) => return println!("open failed: {e}"),
    };
    if link.generation() != Generation::V2 {
        return println!("this is not the v2 programmer (VID 0x0473)");
    }
    let mut c = Client::new(link);
    if let Err(e) = c.handshake() {
        return println!("handshake failed: {e}");
    }
    std::thread::sleep(Duration::from_millis(1200)); // let the programmer find the servo
    let before = read_settings(&mut c, "BEFORE");

    println!("--- watching telemetry for {seconds} s: do the joystick mode now ---");
    println!("    (bytes: 5-6 output pulse, 9-10 voltage, 13-14 current, 15 control source: 01 laptop, 02 joystick)");
    let start = Instant::now();
    let mut last: Vec<u8> = Vec::new();
    while start.elapsed() < Duration::from_secs(seconds) {
        let frame = axon_core::frame::build(axon_core::frame::cmd::TELEMETRY, 0, 0, &[]).unwrap();
        if let Ok(r) = c.link.exchange(&frame, &axon_core::frame::is_telemetry, Duration::from_secs(1)) {
            // ignore the noisy analogue bytes (voltage 9-10, current 13-14, and 7-8 / 11-12 / 17-18) for "changed"
            let key: Vec<u8> = r.iter().enumerate().filter(|(i, _)| ![7, 8, 9, 10, 11, 12, 13, 14, 17, 18].contains(i)).map(|(_, b)| *b).collect();
            if key != last {
                let pulse = u16::from_be_bytes([r[5], r[6]]);
                println!("[{:6.2}s] pulse {pulse:4} us  src {:02x}  raw {}", start.elapsed().as_secs_f64(), r[15], hex(&r[..32]));
                last = key;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    println!("--- done watching ---");
    let after = read_settings(&mut c, "AFTER");
    if let (Some(b), Some(a)) = (before, after) {
        let diff: Vec<String> = (1..=axon_core::config::BLOCK_SIZE)
            .filter(|&addr| b.at(addr) != a.at(addr))
            .map(|addr| format!("0x{addr:02X}: {:02x} -> {:02x}", b.at(addr), a.at(addr)))
            .collect();
        println!("changed bytes (address: before -> after): {}", if diff.is_empty() { "none".to_string() } else { diff.join(", ") });
    }
}
