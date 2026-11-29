//! Shared test helpers: the recorded firmware update (docs/captures/firmware-update-servo-mode.txt).

#![allow(dead_code)]

use axon_core::frame::from_hex;
use axon_core::update::frames::REGION_LEN;
use axon_core::update::SfmFile;

pub struct Session {
    pub enter: Vec<u8>,
    pub enter_reply: Vec<u8>,
    pub challenge: Vec<u8>,
    pub challenge_reply: Vec<u8>,
    /// (frame, ack) for every 0x82 data frame, in order.
    pub data: Vec<(Vec<u8>, Vec<u8>)>,
    pub finish: Vec<u8>,
}

pub fn load_capture() -> Session {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/captures/firmware-update-servo-mode.txt");
    let text = std::fs::read_to_string(path).expect("capture file");
    let ev: Vec<(bool, Vec<u8>)> = text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let p: Vec<&str> = l.split(' ').collect();
            (p[1] == "W", from_hex(p[2]).unwrap())
        })
        .collect();

    let (mut enter, mut enter_reply, mut challenge, mut challenge_reply, mut finish) = (vec![], vec![], vec![], vec![], vec![]);
    let mut data = Vec::new();
    for i in 0..ev.len() {
        if !ev[i].0 {
            continue;
        }
        let f = &ev[i].1;
        let reply = ev[i + 1].1.clone();
        match f[1] {
            0x80 => {
                enter = f.clone();
                enter_reply = reply;
            }
            0x81 => {
                challenge = f[3..25].to_vec();
                challenge_reply = reply;
            }
            0x82 => data.push((f.clone(), reply)),
            0x83 => finish = f.clone(),
            _ => {}
        }
    }
    Session { enter, enter_reply, challenge, challenge_reply, data, finish }
}

pub fn decrypt(frame: &[u8], key: &[u8; REGION_LEN]) -> [u8; REGION_LEN] {
    let mut p = [0u8; REGION_LEN];
    for i in 0..REGION_LEN {
        p[i] = frame[3 + i] ^ key[i];
    }
    p
}

/// Rebuilds the firmware image (as the text the stock program sent) by decrypting the captured frames.
pub fn image_from_capture(s: &Session) -> SfmFile {
    use axon_core::update::frames::derive_key;
    let key = derive_key(&s.challenge, &s.challenge_reply).unwrap();
    let mut text = String::from("@0822MAXMK2\r\n");
    let mut records = String::new();
    for (f, _) in &s.data {
        let plain = decrypt(f, &key);
        if plain[0] == 0x0A {
            text.push_str(&format!("${:02X}{:02X}\r\n", plain[1], plain[2]));
        } else {
            let n = plain[1] as usize + 5;
            records.push(':');
            for b in &plain[1..1 + n] {
                records.push_str(&format!("{b:02X}"));
            }
            records.push_str("\r\n");
        }
    }
    text.push_str(&records);
    text.push_str(":00000001FF\r\n");
    SfmFile::parse_text([0u8; 16], text.as_bytes()).expect("image rebuilt from the capture")
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    use rand::Rng;
    let mut v = vec![0u8; n];
    rand::thread_rng().fill(&mut v[..]);
    v
}
