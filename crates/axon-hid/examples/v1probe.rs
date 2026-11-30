//! Read-only probe for a v1 programmer: hello, identity polls until a servo is plugged in, then two rounds of settings
//! reads with 40 ms before every request, printing every raw reply (an AGFRC servo, identity byte 5 = 0x33, is read as
//! one 43-byte request). Never writes. `cargo run -p axon-hid --example v1probe`
use std::time::Duration;

use axon_core::frame::hex;
use axon_core::link::ProgrammerLink;
use axon_core::v1;
use axon_hid::HidLink;

fn show(link: &mut HidLink, name: &str, frame: &[u8]) {
    println!("> {name:10} {}", hex(&frame[..8]));
    match link.exchange(frame, &|_| true, Duration::from_millis(1500)) {
        Ok(r) => println!("< {} bytes: {}", r.len(), hex(&r)),
        Err(e) => println!("< error: {e}"),
    }
}

fn main() {
    let mut link = match HidLink::open() {
        Ok(l) => l,
        Err(e) => return println!("open failed: {e}"),
    };
    println!("opened: {} / {:?}", link.description(), link.generation());
    show(&mut link, "hello", &v1::hello_frame());
    // poll identity every 1.2 s for up to 60 s, printing only changes; read once a servo answers
    let mut last = String::new();
    for i in 0..50 {
        let r = link.exchange(&v1::identity_frame(), &|_| true, Duration::from_millis(1500));
        let text = match &r {
            Ok(r) => hex(&r[..r.len().min(12)]),
            Err(e) => format!("error: {e}"),
        };
        if text != last {
            println!("[{:5.1}s] identity -> {text}", i as f64 * 1.2);
            last = text;
        }
        if let Ok(r) = r {
            if v1::is_identity_response(&r) && r[2] == 0 {
                std::thread::sleep(Duration::from_millis(300));
                std::thread::sleep(Duration::from_millis(80));
                for round in 1..=2 {
                    println!("-- round {round}, 40 ms before every request");
                    // identity byte 5 = 0x33 is an AGFRC servo: 43-byte block, one request (read from the AGF program's code)
                    let reads: Vec<(&str, _)> = if r[5] == 0x33 {
                        vec![("read 0/2b", v1::read_frame(0x00, 0x2B)), ("identity", v1::identity_frame())]
                    } else {
                        vec![("read 0/3b", v1::read_frame(0x00, 0x3B)), ("read 3b/24", v1::read_frame(0x3B, 0x24)), ("identity", v1::identity_frame())]
                    };
                    for (name, f) in reads {
                        show(&mut link, name, &f);
                        std::thread::sleep(Duration::from_millis(40));
                    }
                    std::thread::sleep(Duration::from_millis(1200));
                }
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(1200));
    }
    println!("no servo answered within 60 s");
}
