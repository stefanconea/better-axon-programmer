//! The background worker: it owns the USB connection, polls the programmer at a safe pace and runs commands.
//! The UI thread only sends [`Cmd`]s and receives [`Event`]s.
//!
//! Polling pace matters: every identity request is relayed to the servo, and the servo firmware has error paths that end
//! in an endless loop that only a power cycle clears. The stock program asks about once every 1.2 s while a servo is
//! present (about every 0.16 s while none is), so we do the same. Telemetry (0xAF) is answered by the programmer itself
//! and is polled faster. No polling happens while a flash runs.

use std::collections::VecDeque;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use axon_core::link::ProgrammerLink;
use axon_core::sim::SimulatedDevice;
use axon_core::update::{self, FlashError, FlashOptions, FlashProgress, SfmFile};
use axon_core::v1::{AgfBlock, SimulatedV1Device, V1Block, V1Client, V1Identity, V1Kind};
use axon_core::{Client, ConfigBlock, Generation, ServoIdentity, Telemetry};
use axon_hid::HidLink;
use rand::Rng;

pub enum Cmd {
    /// `sim_v1`: with `simulator`, simulate a v1 programmer and servo instead of a v2 one.
    Connect { simulator: bool, sim_v1: bool },
    Disconnect,
    Read,
    Write(ConfigBlock),
    /// Write a v1 settings block (built from what was read; only the edited settings differ).
    V1Write(V1Block),
    /// Write an AGFRC servo's 43 bytes (built from what was read; only the edited settings differ), then read back.
    AgfWrite(AgfBlock),
    TakeControl,
    SetPulse(i32),
    /// Mode dropdown: 0 = Manual, 1..=8 = Auto Level (the programmer sweeps the servo).
    SetMode(u8),
    Flash { image: Box<SfmFile>, recover: bool },
    /// Recover pre-check: does the bootloader answer, and is it the one this image is for? Nothing is written.
    CheckBootloader { image: Box<SfmFile>, source: String },
    SimServoPlugged(bool),
    SimPressJoystick,
    /// Simulator: the programmer's zero mode set the servo's neutral to this value.
    SimSetZero(i16),
}

pub enum Event {
    Log(String),
    Status(String),
    /// Sent right before `Connected`: which servo generation the programmer serves.
    Generation(Generation),
    Connected(String),
    ConnectFailed(String),
    Disconnected(String),
    ServoPresent(bool),
    Settings { identity: ServoIdentity, block: Box<ConfigBlock> },
    V1Settings { identity: V1Identity, block: Box<V1Block> },
    /// An AGFRC servo behind the v1 programmer.
    AgfSettings { identity: V1Identity, block: Box<AgfBlock> },
    Telemetry(Telemetry),
    FlashProgress(FlashProgress),
    FlashFinished(Result<(), FlashError>),
    /// Answer to `Cmd::CheckBootloader`; the image comes back so the GUI can go on to the confirmation box.
    BootloaderChecked { image: Box<SfmFile>, source: String, result: Result<update::BootloaderInfo, String> },
}

pub struct WorkerHandle {
    pub tx: Sender<Cmd>,
    pub rx: Receiver<Event>,
}

pub fn spawn(ctx: eframe::egui::Context) -> WorkerHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
    let (ev_tx, ev_rx) = mpsc::channel::<Event>();
    std::thread::Builder::new()
        .name("axon-worker".into())
        .spawn(move || Worker { cmd_rx, ev_tx, ctx, client: None, v1: None, servo_present: false, misses: 0, laptop_control: false, output_pulse_us: 1500 }.run())
        .expect("spawn worker");
    WorkerHandle { tx: cmd_tx, rx: ev_rx }
}

struct Worker {
    cmd_rx: Receiver<Cmd>,
    ev_tx: Sender<Event>,
    ctx: eframe::egui::Context,
    client: Option<Client<Box<dyn ProgrammerLink>>>,
    /// A v1 programmer, when that is what is connected (then `client` is `None`).
    v1: Option<V1Client<Box<dyn ProgrammerLink>>>,
    servo_present: bool,
    misses: u32,
    /// The laptop drives the servo signal (telemetry source), see `identity_poll_blocked`.
    laptop_control: bool,
    /// The pulse the programmer is driving right now (telemetry bytes 5..=6).
    output_pulse_us: u16,
}

/// Output pulses within this distance of 1500 us count as "at rest" (the idle joystick reads about 1515).
const REST_BAND_US: u16 = 40;

/// Identity requests are relayed to the servo over the same signal wire that carries the pulses, and each one
/// interrupts them: the automatic sweep stuttered, and a CR-mode servo spun with the joystick slowed down now and
/// then (confirmed: no slowdown with the requests off). So with a servo present none are sent while the laptop drives
/// the signal or the output is away from rest. With the output at rest they continue, so an unplugged servo is still
/// noticed. With no servo present they always run, to notice a plug-in.
fn identity_poll_blocked(servo_present: bool, laptop_control: bool, output_pulse_us: u16) -> bool {
    laptop_control || (servo_present && output_pulse_us.abs_diff(1500) > REST_BAND_US)
}

#[cfg(test)]
mod tests {
    use super::identity_poll_blocked as blocked;

    #[test]
    fn identity_requests_wait_while_the_servo_is_being_driven() {
        assert!(!blocked(true, false, 1515), "idle joystick: polling goes on");
        assert!(!blocked(true, false, 1500));
        assert!(blocked(true, false, 1700), "spinning: no requests");
        assert!(blocked(true, false, 1300));
        assert!(blocked(true, true, 1500), "laptop control: no requests");
        assert!(!blocked(false, false, 1900), "no servo yet: keep looking for one");
    }
}

const TELEMETRY_EVERY: Duration = Duration::from_millis(120);
const IDENTITY_WITH_SERVO: Duration = Duration::from_millis(1200);
const IDENTITY_NO_SERVO: Duration = Duration::from_millis(250);

impl Worker {
    fn send(&self, e: Event) {
        let _ = self.ev_tx.send(e);
        self.ctx.request_repaint();
    }
    fn log(&self, s: impl Into<String>) {
        self.send(Event::Log(s.into()));
    }

    fn run(mut self) {
        let mut queue: VecDeque<Cmd> = VecDeque::new();
        let mut next_telemetry = Instant::now();
        let mut next_identity = Instant::now();
        loop {
            match self.cmd_rx.recv_timeout(Duration::from_millis(25)) {
                Ok(c) => queue.push_back(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            while let Ok(c) = self.cmd_rx.try_recv() {
                queue.push_back(c);
            }
            // Dragging the position slider must not build a backlog: the latest value wins.
            while queue.len() >= 2 && matches!(queue[0], Cmd::SetPulse(_)) && matches!(queue[1], Cmd::SetPulse(_)) {
                queue.pop_front();
            }
            while let Some(cmd) = queue.pop_front() {
                if self.handle(cmd) {
                    next_identity = Instant::now();
                }
            }

            if self.v1.is_some() {
                // v1: identity only (the stock v1 program sends no telemetry request), slower than its 0.31 s.
                if Instant::now() >= next_identity {
                    self.poll_v1();
                    next_identity = Instant::now() + if self.servo_present { IDENTITY_WITH_SERVO } else { IDENTITY_NO_SERVO };
                }
                continue;
            }
            if self.client.is_none() {
                continue;
            }
            let now = Instant::now();
            if now >= next_telemetry {
                next_telemetry = now + TELEMETRY_EVERY;
                match self.client.as_mut().unwrap().read_telemetry() {
                    Ok(Some(t)) => {
                        self.laptop_control = t.source == axon_core::telemetry::ControlSource::Laptop;
                        self.output_pulse_us = t.output_pulse_us;
                        self.send(Event::Telemetry(t));
                    }
                    Ok(None) => {}
                    Err(e) => {
                        self.lost(format!("Programmer lost: {e}"));
                        continue;
                    }
                }
            }
            if now >= next_identity && identity_poll_blocked(self.servo_present, self.laptop_control, self.output_pulse_us) {
                next_identity = now + IDENTITY_WITH_SERVO; // keep the pulses undisturbed while the servo is being driven
            } else if now >= next_identity {
                match self.client.as_mut().unwrap().try_read_identity() {
                    Ok(Some(_)) => {
                        self.misses = 0;
                        if !self.servo_present {
                            self.servo_present = true;
                            self.send(Event::ServoPresent(true));
                            self.log("Servo plug-in!");
                            self.read_settings();
                        }
                    }
                    Ok(None) => {
                        if self.servo_present {
                            self.misses += 1;
                            if self.misses >= 2 {
                                self.servo_present = false;
                                self.misses = 0;
                                self.send(Event::ServoPresent(false));
                                self.log("Servo plug-out!");
                            }
                        }
                    }
                    Err(e) => {
                        self.lost(format!("Programmer lost: {e}"));
                        continue;
                    }
                }
                next_identity = Instant::now() + if self.servo_present { IDENTITY_WITH_SERVO } else { IDENTITY_NO_SERVO };
            }
        }
    }

    fn lost(&mut self, message: String) {
        self.client = None;
        self.v1 = None;
        self.servo_present = false;
        self.send(Event::Disconnected(message));
    }

    /// Returns true when the identity poll should run again soon (for example after connecting).
    fn handle(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Connect { simulator, sim_v1 } => {
                if self.client.is_some() || self.v1.is_some() {
                    return false;
                }
                // The link is opened inside this thread and never moves, so it needs no `Send`.
                let link: Result<Box<dyn ProgrammerLink>, String> = if simulator && sim_v1 {
                    Ok(Box::new(SimulatedV1Device::new()))
                } else if simulator {
                    Ok(Box::new(SimulatedDevice::new()))
                } else {
                    HidLink::open().map(|l| Box::new(l) as Box<dyn ProgrammerLink>).map_err(|e| e.to_string())
                };
                match link {
                    Ok(l) if l.generation() == Generation::V1 => {
                        let mut c = V1Client::new(l);
                        let desc = c.description();
                        self.log(format!("Connected: {desc}"));
                        match c.handshake() {
                            Ok(()) => {
                                self.log("v1 handshake sent.");
                                self.v1 = Some(c);
                                self.servo_present = false;
                                self.misses = 0;
                                self.send(Event::Generation(Generation::V1));
                                self.send(Event::Connected(desc));
                                return true;
                            }
                            Err(e) => self.send(Event::ConnectFailed(format!("Handshake failed: {e}"))),
                        }
                    }
                    Ok(l) => {
                        let mut c = Client::new(l);
                        let desc = c.description();
                        self.log(format!("Connected: {desc}"));
                        match c.handshake() {
                            Ok(()) => {
                                self.log("Handshake sent (software announced to the programmer).");
                                self.client = Some(c);
                                self.servo_present = false;
                                self.misses = 0;
                                self.send(Event::Generation(Generation::V2));
                                self.send(Event::Connected(desc));
                                return true;
                            }
                            Err(e) => self.send(Event::ConnectFailed(format!("Handshake failed: {e}"))),
                        }
                    }
                    Err(e) => self.send(Event::ConnectFailed(e)),
                }
            }
            Cmd::Disconnect => {
                if self.client.take().is_some() | self.v1.take().is_some() {
                    self.servo_present = false;
                    self.send(Event::Disconnected("Disconnected.".into()));
                }
            }
            Cmd::Read if self.v1.is_some() => self.read_v1(),
            Cmd::Read => self.read_settings(),
            Cmd::V1Write(block) => self.write_v1(&block),
            Cmd::AgfWrite(block) => self.write_agf(&block),
            Cmd::Write(block) => self.write_settings(&block),
            Cmd::TakeControl => {
                if let Some(c) = self.client.as_mut() {
                    match c.take_control() {
                        Ok(()) => self.log("Laptop took control (output 1500 us)."),
                        Err(e) => self.send(Event::Status(format!("Take control failed: {e}"))),
                    }
                }
            }
            Cmd::SetPulse(us) => {
                if let Some(c) = self.client.as_mut() {
                    match c.set_pulse(us) {
                        Ok(v) => self.send(Event::Status(format!("Position: {v} us"))),
                        Err(e) => self.send(Event::Status(format!("Position failed: {e}"))),
                    }
                }
            }
            Cmd::SetMode(level) => {
                if let Some(c) = self.client.as_mut() {
                    match c.set_auto_mode(level) {
                        Ok(()) if level == 0 => self.log("Mode: Manual."),
                        Ok(()) => self.log(format!("Mode: Auto Level {level} (the programmer sweeps the servo).")),
                        Err(e) => self.send(Event::Status(format!("Mode change failed: {e}"))),
                    }
                }
            }
            Cmd::Flash { image, recover } => self.run_flash(&image, recover),
            Cmd::CheckBootloader { image, source } => {
                let result = match self.update_link() {
                    Some(link) => update::check_bootloader(link, &FlashOptions::default()),
                    None => Err("The programmer is not connected".to_string()),
                };
                match &result {
                    Ok(info) => self.log(format!("Bootloader responded: {} / {}.", info.version, info.id)),
                    Err(e) => self.log(format!("Bootloader check failed: {e}.")),
                }
                self.send(Event::BootloaderChecked { image, source, result });
            }
            Cmd::SimServoPlugged(on) => {
                if let Some(sim) = self.client.as_mut().and_then(|c| c.link.as_simulated()) {
                    sim.servo_present = on;
                }
            }
            Cmd::SimSetZero(neutral) => {
                if let Some(sim) = self.client.as_mut().and_then(|c| c.link.as_simulated()) {
                    sim.joystick_set_zero(neutral);
                }
            }
            Cmd::SimPressJoystick => {
                if let Some(sim) = self.client.as_mut().and_then(|c| c.link.as_simulated()) {
                    sim.press_joystick();
                }
            }
        }
        false
    }

    /// v1 presence poll: same plug-in / plug-out handling as v2.
    fn poll_v1(&mut self) {
        let Some(c) = self.v1.as_mut() else { return };
        match c.try_read_identity() {
            Ok(Some(_)) => {
                self.misses = 0;
                if !self.servo_present {
                    self.servo_present = true;
                    self.send(Event::ServoPresent(true));
                    self.log("v1 servo plug-in!");
                    self.read_v1();
                }
            }
            Ok(None) => {
                if self.servo_present {
                    self.misses += 1;
                    if self.misses >= 2 {
                        self.servo_present = false;
                        self.misses = 0;
                        self.send(Event::ServoPresent(false));
                        self.log("v1 servo plug-out!");
                    }
                }
            }
            Err(e) => self.lost(format!("Programmer lost: {e}")),
        }
    }

    fn read_v1(&mut self) {
        enum Read {
            Axon(V1Identity, V1Block),
            Agf(V1Identity, AgfBlock),
        }
        let result = {
            let Some(c) = self.v1.as_mut() else { return };
            c.try_read_identity().and_then(|id| {
                let id = id.ok_or_else(|| axon_core::Error::Protocol("No servo is attached to the programmer.".into()))?;
                match id.kind() {
                    V1Kind::Axon | V1Kind::AxonCr => c.read_block().map(|b| Read::Axon(id, b)),
                    V1Kind::Agfrc => c.read_agf_block().map(|b| Read::Agf(id, b)),
                    V1Kind::Other(k) => {
                        // Not shown or edited, but the settings block is read (a read changes nothing) and put into the message,
                        // so a new servo type can be added from a log.
                        let raw = match c.read_block() {
                            Ok(b) => format!(" Raw settings block: {}", axon_core::frame::hex(b.bytes())),
                            Err(e) => format!(" The settings could not be read either: {e}"),
                        };
                        Err(axon_core::Error::Protocol(format!(
                            "This servo (identity {}, type 0x{k:02X}) is not supported yet. Nothing was written.{raw}",
                            id.version()
                        )))
                    }
                }
            })
        };
        match result {
            Ok(Read::Axon(identity, block)) => {
                self.send(Event::V1Settings { identity, block: Box::new(block) });
                self.log("Read v1 parameters OK.");
                self.send(Event::Status("Read OK.".into()));
            }
            Ok(Read::Agf(identity, block)) => {
                self.send(Event::AgfSettings { identity, block: Box::new(block) });
                self.log("Read AGFRC parameters OK.");
                self.send(Event::Status("Read OK (AGFRC servo).".into()));
            }
            Err(e) => {
                self.log(format!("Read failed: {e}"));
                self.send(Event::Status(format!("Read failed: {e}")));
            }
        }
    }

    /// Every write reprograms the servo's settings: only on the user's Write.
    fn write_v1(&mut self, block: &V1Block) {
        let result = match self.v1.as_mut() {
            Some(c) => c.write_block(block),
            None => return,
        };
        match result {
            Ok(()) => {
                self.log("Write OK (v1 servo).");
                self.read_v1();
                self.send(Event::Status("Write OK.".into()));
            }
            Err(e) => {
                self.log(format!("Write failed: {e}"));
                self.send(Event::Status(format!("Write failed: {e}")));
            }
        }
    }

    /// AGFRC write: one 43-byte frame, then the client reads it back and requires it to match.
    fn write_agf(&mut self, block: &AgfBlock) {
        let result = match self.v1.as_mut() {
            Some(c) => c.write_agf_block(block),
            None => return,
        };
        match result {
            Ok(()) => {
                self.log("Write OK (AGFRC servo; read back and checked).");
                self.read_v1();
                self.send(Event::Status("Write OK.".into()));
            }
            Err(e) => {
                self.log(format!("Write failed: {e}"));
                self.send(Event::Status(format!("Write failed: {e}")));
                self.read_v1(); // show what the servo holds now
            }
        }
    }

    fn read_settings(&mut self) {
        let Some(c) = self.client.as_mut() else { return };
        let result = c.read_identity().and_then(|id| c.read_block().map(|b| (id, b)));
        match result {
            Ok((identity, block)) => {
                self.send(Event::Settings { identity, block: Box::new(block) });
                self.log("Read parameters OK.");
                self.send(Event::Status("Read OK.".into()));
            }
            Err(e) => {
                self.log(format!("Read failed: {e}"));
                self.send(Event::Status(format!("Read failed: {e}")));
            }
        }
    }

    /// Write is read-modify-write: bytes we do not understand are sent back exactly as read.
    fn write_settings(&mut self, block: &ConfigBlock) {
        let Some(c) = self.client.as_mut() else { return };
        match c.write_block(block) {
            Ok(()) => {
                self.log("Write OK (the servo erased and reprogrammed its settings page).");
                self.read_settings();
                self.send(Event::Status("Write OK.".into()));
            }
            Err(e) => {
                self.log(format!("Write failed: {e}"));
                self.send(Event::Status(format!("Write failed: {e}")));
            }
        }
    }

    /// The raw link of whichever programmer is connected (v2 or v1): the update frames go through it either way.
    fn update_link(&mut self) -> Option<&mut Box<dyn ProgrammerLink>> {
        if let Some(c) = self.client.as_mut() {
            return Some(&mut c.link);
        }
        self.v1.as_mut().map(|c| &mut c.link)
    }

    fn run_flash(&mut self, image: &SfmFile, recover: bool) {
        if self.client.is_none() && self.v1.is_none() {
            return;
        }
        self.log(format!("{} started.", if recover { "Recover" } else { "Flash" }));
        let tx = self.ev_tx.clone();
        let ctx = self.ctx.clone();
        let Some(link) = self.update_link() else { return };
        let mut progress = |p: FlashProgress| {
            let _ = tx.send(Event::FlashProgress(p));
            ctx.request_repaint();
        };
        let mut rng = |n: usize| {
            let mut v = vec![0u8; n];
            rand::thread_rng().fill(&mut v[..]);
            v
        };
        // No polling happens during this call: the worker thread is busy.
        let result = update::flash(link, image, &FlashOptions::default(), &mut rng, &mut progress);
        match &result {
            Ok(()) => {
                self.log("Update finished. The servo is restarting...");
                self.servo_present = false; // the poll re-detects the servo and reads it again
                self.send(Event::ServoPresent(false));
            }
            Err(e) => self.log(format!("Update failed: {e}")),
        }
        self.send(Event::FlashFinished(result));
    }
}
