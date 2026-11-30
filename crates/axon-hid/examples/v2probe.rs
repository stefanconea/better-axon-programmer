//! Read-only probe for the v2 (MK2) programmer, to see whether it can reach a servo that is not an MK2 (for example an
//! AGFRC servo): the v2 start-up (hello, init), identity polls until a servo answers, then a 43-byte and a 59-byte
//! settings read, printing every raw reply. Never writes, never moves the servo.
//! `cargo run -p axon-hid --example v2probe`
use std::time::Duration;

use axon_core::frame::{build, cmd, hex, REPORT_ID};
use axon_core::link::{Generation, ProgrammerLink};
use axon_hid::HidLink;

/// Any reply except the programmer's telemetry stream.
fn not_telemetry(r: &[u8]) -> bool {
    r.len() >= 5 && r[0] == REPORT_ID && r[4] != cmd::TELEMETRY
}

fn show(link: &mut HidLink, name: &str, frame: &[u8]) -> Option<Vec<u8>> {
    println!("> {name:10} {}", hex(&frame[..8]));
    match link.exchange(frame, &not_telemetry, Duration::from_millis(1500)) {
        Ok(r) => {
            println!("< {} bytes: {}", r.len(), hex(&r));
            Some(r)
        }
        Err(e) => {
            println!("< error: {e}");
            None
        }
    }
}

fn main() {
    let mut link = match HidLink::open() {
        Ok(l) => l,
        Err(e) => return println!("open failed: {e}"),
    };
    println!("opened: {} / {:?}", link.description(), link.generation());
    if link.generation() != Generation::V2 {
        return println!("this is not the v2 programmer (VID 0x0473); plug the v2 programmer in and try again");
    }
    show(&mut link, "hello", &build(cmd::HELLO, 0, 0, &[]).unwrap());
    std::thread::sleep(Duration::from_millis(40));
    show(&mut link, "init", &build(cmd::INIT, 1, 0, &[]).unwrap());

    // identity every 1.2 s (the v2 programmer's safe pace) for up to 60 s, printing only changes
    let identity = build(cmd::IDENTITY, 0, 4, &[]).unwrap();
    let mut last = String::new();
    for i in 0..50 {
        std::thread::sleep(Duration::from_millis(if i == 0 { 40 } else { 1200 }));
        let r = link.exchange(&identity, &|r| r.len() >= 9 && r[0] == REPORT_ID && r[4] == cmd::IDENTITY, Duration::from_millis(1500));
        let text = match &r {
            Ok(r) => hex(&r[..12]),
            Err(e) => format!("error: {e}"),
        };
        if text != last {
            println!("[{:5.1}s] identity -> {text}", i as f64 * 1.2);
            last = text;
        }
        if let Ok(r) = r {
            if r[1] == 0x01 {
                for count in [0x2Bu8, 0x3B] {
                    std::thread::sleep(Duration::from_millis(80));
                    show(&mut link, &format!("read 0/{count:02x}"), &build(cmd::READ_BLOCK, 0, count, &[]).unwrap());
                }
                return;
            }
        }
    }
    println!("no servo answered within 60 s");
}
