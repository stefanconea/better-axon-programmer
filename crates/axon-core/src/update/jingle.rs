//! A custom startup jingle for the Servo Mode firmware.

use std::collections::HashMap;

use thiserror::Error;

use super::sfm::{HexRecord, SfmFile};

pub const FSYS_HZ: f64 = 16_000_000.0;

const HOOK: u16 = 0x087E;
const HOOK_ORIGINAL: [u8; 6] = [0x75, 0x14, 0x02, 0x75, 0x15, 0x58];
const BEEP_DONE: u16 = 0x0BB2;
const BEEP_DONE_BYTES: [u8; 5] = [0xC2, 0xDE, 0x75, 0xFB, 0xFF];
const TONE: u16 = 0x1829;
const TONE_BYTES: [u8; 10] = [0x90, 0x19, 0x9B, 0xE4, 0x93, 0xF5, 0xD5, 0x90, 0x19, 0xA2];
const DELAY: u16 = 0x195E;
const DELAY_BYTES: [u8; 6] = [0xE4, 0xFE, 0xEE, 0xC3, 0x9F, 0x50];
const PLAYER: u16 = 0x1A08;
const FREE_END: u16 = 0x1AEF;
const STROBE: u8 = 0xDE;

const BURST_BASE_CYCLES: f64 = 74.0 + 27.0;
const BURST_CYCLES_PER_N: f64 = 48.0;

const STATE_BASE_CYCLES: f64 = 12.0;
const STATE_CYCLES_PER_N: f64 = 12.0;

pub const STOCK_N: u16 = 171;
const STOCK_BURSTS: f64 = 600.0;

const DELAY_CYCLES_PER_UNIT: f64 = 13803.0;

pub const MAX_DWELL_RATIO: f64 = 1.3;

pub const MAX_DRIVEN_RATIO: f64 = 3.0;

pub const MAX_HZ: f64 = 8000.0;
const MAX_N: u16 = (STOCK_N as f64 * MAX_DWELL_RATIO) as u16;

const GAP_UNITS: u8 = 6;

pub const MAX_STEP_MS: u16 = 10_000;

pub const MIN_STEP_MS: u16 = 10;

pub fn max_driven_ms() -> f64 {
    MAX_DRIVEN_RATIO * stock_driven_ms()
}

fn stock_driven_ms() -> f64 {
    STOCK_BURSTS * 2.0 * state_cycles(STOCK_N) / FSYS_HZ * 1000.0
}

fn burst_cycles(n: u16) -> f64 {
    BURST_CYCLES_PER_N * n as f64 + BURST_BASE_CYCLES
}

fn state_cycles(n: u16) -> f64 {
    STATE_CYCLES_PER_N * n as f64 + STATE_BASE_CYCLES
}

#[derive(Debug, Error, Clone, PartialEq)]
pub enum JingleError {
    #[error("Step {index}: {hz:.0} Hz is too low. The lowest pitch allowed is {min_hz:.0} Hz (the motor would hold each state longer than the stock beep does).")]
    TooLow {
        index: usize,

        hz: f64,

        min_hz: f64,
    },

    #[error("Step {index}: {hz:.0} Hz is too high. The highest pitch allowed is {max_hz:.0} Hz.")]
    TooHigh {
        index: usize,

        hz: f64,

        max_hz: f64,
    },

    #[error("Step {index}: a length of {ms} ms is not allowed. Use {MIN_STEP_MS} to {MAX_STEP_MS} ms.")]
    BadLength {
        index: usize,

        ms: u16,
    },

    #[error("This jingle has too many steps. At most {max} fit in the firmware.")]
    TooManySteps {
        max: usize,
    },

    #[error("{0}")]
    Parse(String),

    #[error("This firmware has no startup beep this tool knows how to replace: {0}")]
    NotSupported(String),
}

const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

pub fn midi_hz(midi: u8) -> f64 {
    440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0)
}

pub fn note_name(midi: u8) -> String {
    format!("{}{}", NAMES[(midi % 12) as usize], (midi / 12) as i32 - 1)
}

pub fn parse_note(s: &str) -> Option<u8> {
    let mut chars = s.chars();
    let base = match chars.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (shift, octave) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let midi = 12 * (octave.parse::<i32>().ok()? + 1) + base + shift;
    (0..=127).contains(&midi).then_some(midi as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Note {
        midi: u8,

        ms: u16,
    },

    Rest {
        ms: u16,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Jingle {
    pub steps: Vec<Step>,
}

impl Default for Jingle {
    fn default() -> Self {
        Jingle::parse("G6:70 C7:70 E7:70 G7:200").expect("the default jingle is valid")
    }
}

impl Jingle {
    pub fn parse(text: &str) -> Result<Jingle, JingleError> {
        let mut steps = Vec::new();
        for token in text.split(|c: char| c.is_whitespace() || c == ',').filter(|t| !t.is_empty()) {
            let (name, ms) = token.split_once(':').ok_or_else(|| JingleError::Parse(format!("'{token}' should look like G6:70 (a note, a colon, milliseconds).")))?;
            let ms: u16 = ms.parse().map_err(|_| JingleError::Parse(format!("'{ms}' in '{token}' is not a number of milliseconds.")))?;
            if name.eq_ignore_ascii_case("r") {
                steps.push(Step::Rest { ms });
            } else {
                let midi = parse_note(name).ok_or_else(|| JingleError::Parse(format!("'{name}' in '{token}' is not a note (use C, C#, Db ... then the octave, like G6).")))?;
                steps.push(Step::Note { midi, ms });
            }
        }
        Ok(Jingle { steps })
    }

    pub fn to_text(&self) -> String {
        self.steps
            .iter()
            .map(|s| match s {
                Step::Note { midi, ms } => format!("{}:{ms}", note_name(*midi)),
                Step::Rest { ms } => format!("r:{ms}"),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn requested_ms(&self) -> u32 {
        self.steps.iter().map(|s| match s { Step::Note { ms, .. } | Step::Rest { ms } => *ms as u32 }).sum()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    Tone {
        n: u16,

        bursts: u16,
    },

    Rest {
        units: u8,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub entries: Vec<Entry>,

    pub beyond_checked_length: bool,

    pub total_ms: f64,

    pub driven_ms: f64,
}

pub fn max_entries() -> usize {
    (FREE_END as usize + 1 - PLAYER as usize - assemble_player(0).len()) / 4 - 1
}

const PLAYBACK_CUTOFF_HZ: f64 = 2_500.0;
const PLAYBACK_LEVEL: f64 = 0.12;

pub fn step_times(jingle: &Jingle) -> Vec<(f64, f64)> {
    let gap_ms = GAP_UNITS as f64 * DELAY_CYCLES_PER_UNIT / FSYS_HZ * 1000.0;
    let mut t = 0.0;
    jingle
        .steps
        .iter()
        .map(|step| {
            let length = match *step {
                Step::Note { ms, .. } => ms as f64 + gap_ms,
                Step::Rest { ms } => ms as f64,
            };
            let span = (t, t + length);
            t += length;
            span
        })
        .collect()
}

pub fn render(jingle: &Jingle, scale_percent: u16, sample_rate: u32) -> Vec<i16> {
    let scale = scale_percent as f64 / 100.0;
    let rate = sample_rate as f64;
    let gap = (GAP_UNITS as f64 * DELAY_CYCLES_PER_UNIT / FSYS_HZ * rate) as usize;
    let fade = (0.004 * rate) as usize;
    let mut raw: Vec<f64> = Vec::new();
    for step in &jingle.steps {
        match *step {
            Step::Note { midi, ms } => {
                let wanted = midi_hz(midi) * scale;
                let n = ((FSYS_HZ / wanted - BURST_BASE_CYCLES) / BURST_CYCLES_PER_N).round().clamp(1.0, MAX_N as f64);
                let hz = FSYS_HZ / burst_cycles(n as u16);
                let samples = (ms as f64 / 1000.0 * rate) as usize;
                for i in 0..samples {
                    let square = if (i as f64 * hz / rate).fract() < 0.5 { 1.0 } else { -1.0 };
                    let edge = (i.min(samples - 1 - i) as f64 / fade.max(1) as f64).min(1.0);
                    raw.push(square * edge);
                }
                raw.extend(std::iter::repeat(0.0).take(gap));
            }
            Step::Rest { ms } => raw.extend(std::iter::repeat(0.0).take((ms as f64 / 1000.0 * rate) as usize)),
        }
    }
    let alpha = 1.0 - (-2.0 * std::f64::consts::PI * PLAYBACK_CUTOFF_HZ / rate).exp();
    let (mut a, mut b) = (0.0, 0.0);
    raw.into_iter()
        .map(|x| {
            a += alpha * (x - a);
            b += alpha * (a - b);
            (b * PLAYBACK_LEVEL * i16::MAX as f64) as i16
        })
        .collect()
}

pub fn plan(jingle: &Jingle, scale_percent: u16) -> Result<Plan, JingleError> {
    let scale = scale_percent as f64 / 100.0;
    let (mut entries, mut total_ms, mut driven_cycles) = (Vec::new(), 0.0, 0.0);
    for (i, step) in jingle.steps.iter().enumerate() {
        let index = i + 1;
        match *step {
            Step::Note { midi, ms } => {
                if !(MIN_STEP_MS..=MAX_STEP_MS).contains(&ms) {
                    return Err(JingleError::BadLength { index, ms });
                }
                let hz = midi_hz(midi) * scale;
                if hz > MAX_HZ {
                    return Err(JingleError::TooHigh { index, hz, max_hz: MAX_HZ });
                }
                let n = ((FSYS_HZ / hz - BURST_BASE_CYCLES) / BURST_CYCLES_PER_N).round();
                let min_hz = FSYS_HZ / burst_cycles(MAX_N);
                if n > MAX_N as f64 {
                    return Err(JingleError::TooLow { index, hz, min_hz });
                }
                if n < 1.0 {
                    return Err(JingleError::TooHigh { index, hz, max_hz: MAX_HZ });
                }
                let n = n as u16;
                let bursts = ((ms as f64 / 1000.0) * FSYS_HZ / burst_cycles(n)).round().max(1.0) as u16;
                entries.push(Entry::Tone { n, bursts });
                total_ms += bursts as f64 * burst_cycles(n) / FSYS_HZ * 1000.0 + GAP_UNITS as f64 * DELAY_CYCLES_PER_UNIT / FSYS_HZ * 1000.0;
                driven_cycles += bursts as f64 * 2.0 * state_cycles(n);
            }
            Step::Rest { ms } => {
                if !(1..=MAX_STEP_MS).contains(&ms) {
                    return Err(JingleError::BadLength { index, ms });
                }
                let mut units = (ms as f64 / 1000.0 * FSYS_HZ / DELAY_CYCLES_PER_UNIT).round().max(1.0) as u32;
                total_ms += units as f64 * DELAY_CYCLES_PER_UNIT / FSYS_HZ * 1000.0;
                while units > 0 {
                    let chunk = units.min(255);
                    entries.push(Entry::Rest { units: chunk as u8 });
                    units -= chunk;
                }
            }
        }
    }
    let driven_ms = driven_cycles / FSYS_HZ * 1000.0;
    if entries.len() > max_entries() {
        return Err(JingleError::TooManySteps { max: max_entries() });
    }
    Ok(Plan { entries, beyond_checked_length: driven_ms > max_driven_ms(), total_ms, driven_ms })
}

fn table_bytes(plan: &Plan) -> Vec<u8> {
    let mut t = Vec::new();
    for e in &plan.entries {
        match *e {
            Entry::Tone { n, bursts } => t.extend_from_slice(&[n as u8, (n >> 8) as u8, bursts as u8, (bursts >> 8) as u8]),
            Entry::Rest { units } => t.extend_from_slice(&[0x00, 0xFF, units, 0x00]),
        }
    }
    t.extend_from_slice(&[0, 0, 0, 0]);
    t
}

struct Asm {
    code: Vec<u8>,
    labels: HashMap<&'static str, usize>,
    fixups: Vec<(usize, &'static str)>,
}

impl Asm {
    fn new() -> Self {
        Asm { code: Vec::new(), labels: HashMap::new(), fixups: Vec::new() }
    }
    fn label(&mut self, name: &'static str) {
        self.labels.insert(name, self.code.len());
    }
    fn raw(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }
    fn rel(&mut self, opcode: u8, name: &'static str) {
        self.code.push(opcode);
        self.fixups.push((self.code.len(), name));
        self.code.push(0);
    }
    fn call(&mut self, target: u16) {
        self.raw(&[0x12, (target >> 8) as u8, target as u8]);
    }
    fn finish(mut self) -> Vec<u8> {
        for (pos, name) in &self.fixups {
            let offset = self.labels[name] as i64 - (*pos as i64 + 1);
            assert!((-128..=127).contains(&offset), "jump to {name} is out of range");
            self.code[*pos] = offset as u8;
        }
        self.code
    }
}

fn assemble_player(table_addr: u16) -> Vec<u8> {
    let mut a = Asm::new();
    a.raw(&[0x78, table_addr as u8]);
    a.raw(&[0x79, (table_addr >> 8) as u8]);
    a.raw(&[0x75, 0x14, 0x02, 0x75, 0x15, 0x58]);
    a.label("next");
    a.raw(&[0x89, 0x83, 0x88, 0x82]);
    a.raw(&[0xE4, 0x93, 0xFF]);
    a.raw(&[0x74, 0x01, 0x93, 0xFE]);
    a.raw(&[0x4F]);
    a.rel(0x60, "done");
    a.raw(&[0x74, 0x02, 0x93, 0xFB]);
    a.raw(&[0x74, 0x03, 0x93, 0xFA]);
    a.raw(&[0xE8, 0x24, 0x04, 0xF8]);
    a.raw(&[0xE4, 0x39, 0xF9]);
    a.raw(&[0xEE]);
    a.rel(0xB4, "cycle");
    a.code.insert(a.code.len() - 1, 0xFF);
    a.fixups.last_mut().expect("just added").0 += 1;
    a.raw(&[0xEB, 0xFF]);
    a.call(DELAY);
    a.rel(0x80, "next");
    a.label("cycle");
    a.call(TONE);
    a.raw(&[0xC2, STROBE]);
    a.raw(&[0xE5, 0x15, 0xF4, 0xF5, 0xFB]);
    a.raw(&[0xE5, 0x14, 0xF4, 0xF5, 0xFC]);
    a.raw(&[0xD2, STROBE]);
    a.raw(&[0xE5, 0x15, 0x15, 0x15]);
    a.rel(0x70, "s1");
    a.raw(&[0x15, 0x14]);
    a.label("s1");
    a.raw(&[0xD3, 0xE5, 0x15, 0x94, 0x2C, 0xE5, 0x14, 0x94, 0x01]);
    a.rel(0x50, "s2");
    a.raw(&[0x75, 0x14, 0x02, 0x75, 0x15, 0x58]);
    a.label("s2");
    a.raw(&[0xEB]);
    a.rel(0x70, "s3");
    a.raw(&[0x1A]);
    a.label("s3");
    a.raw(&[0x1B, 0xEA, 0x4B]);
    a.rel(0x70, "cycle");
    a.raw(&[0x7F, GAP_UNITS]);
    a.call(DELAY);
    a.rel(0x80, "next");
    a.label("done");
    a.raw(&[0x75, 0x14, 0x01, 0x75, 0x15, 0x2C]);
    a.raw(&[0x22]);
    a.finish()
}

fn memory(image: &SfmFile) -> HashMap<u16, u8> {
    let mut mem = HashMap::new();
    for r in &image.records {
        for (i, b) in r.data.iter().enumerate() {
            mem.insert(r.address + i as u16, *b);
        }
    }
    mem
}

fn holds(mem: &HashMap<u16, u8>, at: u16, bytes: &[u8]) -> bool {
    bytes.iter().enumerate().all(|(i, b)| mem.get(&(at + i as u16)) == Some(b))
}

pub fn check_supported(image: &SfmFile) -> Result<(), JingleError> {
    let mem = memory(image);
    let no = |why: &str| Err(JingleError::NotSupported(why.to_string()));
    if !holds(&mem, HOOK, &HOOK_ORIGINAL) {
        return no("the startup beep's code is not where Servo Mode firmware has it (CR Mode firmware, a custom firmware, or one that already has a custom jingle)");
    }
    if !holds(&mem, BEEP_DONE, &BEEP_DONE_BYTES) || !holds(&mem, TONE, &TONE_BYTES) || !holds(&mem, DELAY, &DELAY_BYTES) {
        return no("the firmware's tone routine is not the one this tool knows");
    }
    if mem.keys().any(|a| (PLAYER..=FREE_END).contains(a)) {
        return no("the flash space for the player is already in use");
    }
    let erased = |addr: u16| image.erase_pages.iter().any(|p| addr >= *p && addr < p + super::sfm::PAGE_SIZE);
    if !erased(PLAYER) || !erased(FREE_END) {
        return no("the flash space for the player is not erased by this firmware");
    }
    Ok(())
}

fn record(address: u16, data: &[u8]) -> HexRecord {
    let mut raw = vec![data.len() as u8, (address >> 8) as u8, address as u8, 0x00];
    raw.extend_from_slice(data);
    raw.push(0u8.wrapping_sub(raw.iter().fold(0u8, |a, &b| a.wrapping_add(b))));
    HexRecord { address, data: data.to_vec(), raw }
}

pub fn apply(image: &SfmFile, jingle: &Jingle, scale_percent: u16) -> Result<(SfmFile, Plan), JingleError> {
    check_supported(image)?;
    let plan = plan(jingle, scale_percent)?;
    let player_len = assemble_player(0).len();
    let mut block = assemble_player(PLAYER + player_len as u16);
    block.extend_from_slice(&table_bytes(&plan));
    assert!(PLAYER as usize + block.len() - 1 <= FREE_END as usize, "plan() keeps the table inside the gap");

    let hook = [0x12, (PLAYER >> 8) as u8, PLAYER as u8, 0x02, (BEEP_DONE >> 8) as u8, BEEP_DONE as u8];
    let mut records = image.records.clone();
    for r in &mut records {
        let mut touched = false;
        for (i, b) in hook.iter().enumerate() {
            let a = HOOK + i as u16;
            if a >= r.address && ((a - r.address) as usize) < r.data.len() {
                r.data[(a - r.address) as usize] = *b;
                touched = true;
            }
        }
        if touched {
            *r = record(r.address, &r.data);
        }
    }
    for (i, chunk) in block.chunks(16).enumerate() {
        records.push(record(PLAYER + (i * 16) as u16, chunk));
    }
    let patched = SfmFile { header: image.header, bootloader_id: image.bootloader_id.clone(), model: image.model.clone(), erase_pages: image.erase_pages.clone(), records };
    patched.check_flash_range().map_err(|e| JingleError::NotSupported(e.to_string()))?;
    Ok((patched, plan))
}

pub fn parse_rtttl(text: &str) -> Result<(Jingle, i32), JingleError> {
    let err = |m: String| JingleError::Parse(m);
    let mut parts = text.trim().splitn(3, ':');
    let (_name, settings, notes) = (parts.next(), parts.next(), parts.next());
    let (Some(settings), Some(notes)) = (settings, notes) else { return Err(err("A ringtone looks like Name:b=95,o=5,d=4:c4,8c6,... (name, settings, notes separated by colons).".into())) };
    let (mut bpm, mut octave, mut duration) = (63.0, 6i32, 4u32);
    for item in settings.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (k, v) = item.split_once('=').ok_or_else(|| err(format!("'{item}' in the ringtone settings should look like b=95.")))?;
        let num: f64 = v.trim().parse().map_err(|_| err(format!("'{item}' in the ringtone settings is not a number.")))?;
        match k.trim() {
            "b" => bpm = num,
            "o" => octave = num as i32,
            "d" => duration = num as u32,
            _ => {}
        }
    }
    if bpm <= 0.0 || duration == 0 {
        return Err(err("The ringtone's tempo (b) and default length (d) must be above zero.".into()));
    }
    let whole_ms = 240_000.0 / bpm;
    let mut steps: Vec<(Option<i32>, u16)> = Vec::new();
    for token in notes.split(',').map(str::trim).filter(|t| !t.is_empty()) {
        let mut c = token.chars().peekable();
        let mut digits = String::new();
        while let Some(d) = c.peek().copied().filter(char::is_ascii_digit) {
            digits.push(d);
            c.next();
        }
        let len: u32 = if digits.is_empty() { duration } else { digits.parse().map_err(|_| err(format!("'{token}': bad length.")))? };
        let letter = c.next().ok_or_else(|| err(format!("'{token}' has no note.")))?.to_ascii_lowercase();
        let mut sharp = false;
        let mut dotted = false;
        let mut oct = octave;
        for ch in c {
            match ch {
                '#' => sharp = true,
                '.' => dotted = true,
                d if d.is_ascii_digit() => oct = d as i32 - '0' as i32,
                _ => return Err(err(format!("'{token}': unexpected '{ch}'."))),
            }
        }
        if len == 0 {
            return Err(err(format!("'{token}': the length cannot be zero.")));
        }
        let ms = (whole_ms / len as f64 * if dotted { 1.5 } else { 1.0 }).round().clamp(1.0, MAX_STEP_MS as f64) as u16;
        if letter == 'p' {
            steps.push((None, ms));
            continue;
        }
        let base = match letter {
            'c' => 0,
            'd' => 2,
            'e' => 4,
            'f' => 5,
            'g' => 7,
            'a' => 9,
            'b' => 11,
            _ => return Err(err(format!("'{token}': '{letter}' is not a note (use a to g, or p for a pause)."))),
        };
        steps.push((Some(12 * (oct + 1) + base + sharp as i32), ms));
    }
    let midis: Vec<i32> = steps.iter().filter_map(|s| s.0).collect();
    if midis.is_empty() {
        return Err(err("The ringtone has no notes.".into()));
    }
    let hz = |m: i32| midi_hz(m.clamp(0, 127) as u8);
    let (low_hz, high_hz) = (FSYS_HZ / burst_cycles(MAX_N), MAX_HZ);
    let outside = |o: i32| midis.iter().filter(|&&m| m + 12 * o < 0 || m + 12 * o > 127 || hz(m + 12 * o) < low_hz || hz(m + 12 * o) > high_hz).count();

    let moved = (-6..=6).min_by_key(|&o| (outside(o), o.abs())).unwrap_or(0);
    let steps = steps
        .into_iter()
        .map(|(m, ms)| match m {
            None => Step::Rest { ms },
            Some(mut m) => {
                m += 12 * moved;
                while m < 127 - 12 && hz(m) < low_hz {
                    m += 12;
                }
                while m > 12 && hz(m) > high_hz {
                    m -= 12;
                }
                Step::Note { midi: m as u8, ms }
            }
        })
        .collect();
    Ok((Jingle { steps }, moved))
}

pub const DEFAULT_RTTTL: &str = "Startup:b=214,o=6,d=16:g,c7,e7,8g7.";

#[derive(Clone, Debug, PartialEq)]
pub struct Prefs {
    pub enabled: bool,

    pub rtttl: String,

    pub scale_percent: u16,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { enabled: false, rtttl: DEFAULT_RTTTL.to_string(), scale_percent: 100 }
    }
}

impl Prefs {
    pub fn resolve(&self) -> Result<(Jingle, i32), JingleError> {
        parse_rtttl(&self.rtttl)
    }

    pub fn title(&self) -> String {
        let name = self.rtttl.split(':').next().unwrap_or("").trim();
        if name.is_empty() { "unnamed ringtone".to_string() } else { name.to_string() }
    }

    pub fn to_text(&self) -> String {
        format!("enabled={}\nscale={}\nrtttl={}\n", self.enabled as u8, self.scale_percent, self.rtttl.replace('\n', " "))
    }

    pub fn from_text(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("enabled", v)) => p.enabled = v.trim() == "1",
                Some(("scale", v)) => p.scale_percent = v.trim().parse().ok().filter(|s| (50..=200).contains(s)).unwrap_or(100),
                Some(("rtttl", v)) if parse_rtttl(v).is_ok() => p.rtttl = v.trim().to_string(),
                _ => {}
            }
        }
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::stock::STOCK_FIRMWARE;

    fn stock(file: &str) -> SfmFile {
        STOCK_FIRMWARE.iter().find(|f| f.file_name == file).unwrap().load().unwrap()
    }

    #[test]
    fn note_names_and_frequencies() {
        assert_eq!(note_name(69), "A4");
        assert_eq!(note_name(91), "G6");
        assert_eq!(note_name(61), "C#4");
        assert!((midi_hz(69) - 440.0).abs() < 1e-9);
        assert_eq!(parse_note("G6"), Some(91));
        assert_eq!(parse_note("Db4"), Some(61));
        assert_eq!(parse_note("H4"), None);
    }

    #[test]
    fn text_round_trips() {
        let j = Jingle::parse("G6:70, C7:70 r:40 E7:200").unwrap();
        assert_eq!(j.to_text(), "G6:70 C7:70 r:40 E7:200");
        assert!(matches!(Jingle::parse("G6"), Err(JingleError::Parse(_))));
        assert!(matches!(Jingle::parse("X6:10"), Err(JingleError::Parse(_))));
    }

    #[test]
    fn default_jingle_uses_the_verified_pitches() {
        let p = plan(&Jingle::default(), 100).unwrap();
        let ns: Vec<u16> = p.entries.iter().filter_map(|e| if let Entry::Tone { n, .. } = e { Some(*n) } else { None }).collect();
        assert_eq!(ns, [210, 157, 124, 104]);
        assert!(p.driven_ms < max_driven_ms());
    }

    #[test]
    fn limits_are_enforced() {
        assert!(matches!(plan(&Jingle::parse("C4:100").unwrap(), 100), Err(JingleError::TooLow { .. })));
        assert!(matches!(plan(&Jingle::parse("C9:100").unwrap(), 100), Err(JingleError::TooHigh { .. })));
        assert!(matches!(plan(&Jingle::parse("G6:5").unwrap(), 100), Err(JingleError::BadLength { .. })));
        let long = plan(&Jingle::parse("G6:2000 G6:2000").unwrap(), 100).unwrap();
        assert!(long.beyond_checked_length, "past the checked length is allowed but flagged");
        assert!(!plan(&Jingle::default(), 100).unwrap().beyond_checked_length);
        let many = vec!["G6:10"; 40].join(" ");
        assert!(matches!(plan(&Jingle::parse(&many).unwrap(), 100), Err(JingleError::TooManySteps { .. })));
    }

    #[test]
    fn sfm_round_trips_for_every_stock_image() {
        for f in STOCK_FIRMWARE.iter().filter(|f| !f.is_v1()) {
            let image = f.load().unwrap();
            assert_eq!(image.to_bytes(), f.bytes(), "{}", f.file_name);
        }
    }

    #[test]
    fn servo_mode_images_patch_and_only_six_old_bytes_change() {
        for file in ["Axon_MAX_MK2_Servo_Mode.sfm", "Axon_MINI_MK2_Servo_Mode.sfm"] {
            let image = stock(file);
            let (patched, _) = apply(&image, &Jingle::default(), 100).unwrap();
            let (old, new) = (memory(&image), memory(&patched));
            let changed: Vec<u16> = old.iter().filter(|(a, b)| new[a] != **b).map(|(a, _)| *a).collect();
            assert_eq!(changed.len(), 6, "{file}");
            assert!(changed.iter().all(|a| (HOOK..HOOK + 6).contains(a)));
            assert!(new.keys().filter(|a| !old.contains_key(a)).all(|a| (PLAYER..=FREE_END).contains(a)));
            for r in &patched.records {
                assert_eq!(r.checksum(), *r.raw.last().unwrap(), "checksum");
            }
            patched.check_flash_range().unwrap();
            let reparsed = SfmFile::parse(&patched.to_bytes()).unwrap();
            assert_eq!(reparsed.records.len(), patched.records.len());

            assert!(matches!(apply(&patched, &Jingle::default(), 100), Err(JingleError::NotSupported(_))));
        }
    }

    #[test]
    fn prefs_round_trip_and_survive_junk() {
        let p = Prefs { enabled: true, rtttl: "Tiny:b=120,o=7,d=8:c,p,e".into(), scale_percent: 120 };
        assert_eq!(Prefs::from_text(&p.to_text()), p);
        assert_eq!(p.title(), "Tiny");
        let junk = Prefs::from_text("enabled=1\nscale=9999\nrtttl=nonsense\n???");
        assert!(junk.enabled && junk.scale_percent == 100 && junk.rtttl == DEFAULT_RTTTL);

        let (j, moved) = Prefs::default().resolve().unwrap();
        assert_eq!(moved, 0);
        let notes: Vec<u8> = j.steps.iter().map(|s| match s { Step::Note { midi, .. } => *midi, _ => 0 }).collect();
        assert_eq!(notes, [91, 96, 100, 103]);
    }

    #[test]
    fn rtttl_is_read_and_moved_into_range() {
        let (j, octaves) = parse_rtttl("Amongus:b=95,o=5,d=4:c4,8c6,8d#6,8f6,8f#6,8f6,8d#6,c6,8c6,16a#,16d6,c6").unwrap();
        assert_eq!(j.steps.len(), 12);
        assert_eq!(octaves, 1);

        assert_eq!(j.steps[0], Step::Note { midi: 96, ms: 632 });
        assert_eq!(j.steps[1], Step::Note { midi: 96, ms: 316 });
        assert!(plan(&j, 100).is_ok());
        let (p, _) = parse_rtttl("x:d=4,o=6,b=120:8c,p,4e.").unwrap();
        assert!(matches!(p.steps[1], Step::Rest { ms: 500 }) && matches!(p.steps[2], Step::Note { ms: 750, .. }));
        assert!(parse_rtttl("nonsense").is_err() && parse_rtttl("a:b=1:zz").is_err());
    }

    #[test]
    fn render_has_the_right_length_and_pitch() {
        let j = Jingle::parse("G7:100 r:50 G7:100").unwrap();
        let pcm = render(&j, 100, 48_000);
        let seconds = pcm.len() as f64 / 48_000.0;
        assert!((seconds - 0.2604).abs() < 0.005, "{seconds}");
        let window = &pcm[1_000..3_000];
        let crossings = window.windows(2).filter(|w| (w[0] >= 0) != (w[1] >= 0)).count() as f64;
        let hz = crossings / 2.0 / (2_000.0 / 48_000.0);
        assert!((hz - 3136.0).abs() / 3136.0 < 0.05, "{hz}");
        assert!(pcm[5_100..7_300].iter().all(|&v| v.abs() < 20));
        assert!(pcm.iter().all(|&v| (v as i32).abs() < (0.13 * i16::MAX as f64) as i32));
    }

    #[test]
    fn step_times_follow_the_rendered_length() {
        let j = Jingle::parse("G7:100 r:50 G7:100").unwrap();
        let times = step_times(&j);
        assert_eq!(times.len(), 3);
        assert_eq!(times[0].0, 0.0);
        assert!((times[0].1 - times[1].0).abs() < 1e-9 && (times[1].1 - times[2].0).abs() < 1e-9);
        let pcm = render(&j, 100, 48_000);
        assert!((times[2].1 / 1000.0 - pcm.len() as f64 / 48_000.0).abs() < 0.002);
    }

    #[test]
    fn cr_mode_images_are_refused() {
        for file in ["Axon_MAX_MK2_CR_Mode.sfm"] {
            assert!(matches!(apply(&stock(file), &Jingle::default(), 100), Err(JingleError::NotSupported(_))));
        }
    }
}
