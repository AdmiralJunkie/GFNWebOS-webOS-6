//! Controller vibration, for the evdev controllers of [`crate::evdev`].
//!
//! A controller vibrates when its kernel driver offers force feedback (`FF_RUMBLE`): xpad for Xbox
//! controllers on USB, and on newer TVs (webOS 26) also hid-playstation for PlayStation controllers
//! over Bluetooth. An offer is no promise: on webOS 26 hid-microsoft takes every write for an Xbox
//! controller over Bluetooth and the controller never moves. On older TVs (webOS 4) the Bluetooth
//! stack runs in user space and passes no rumble on (see docs/TECHNICAL-NOTES.md).
//!
//! The game says how strong each motor is and for how long; a write goes out only when the
//! strength changes, and never sooner than [`MIN_GAP`] after the last one to the same controller,
//! so a game that changes it every frame cannot flood the driver.
//!
//! A motor left running is the failure that matters: the effect is uploaded to play until stopped,
//! and over Bluetooth the controller itself keeps a report going (hid-microsoft asks an Xbox
//! controller for up to 65 s). So the stop is written once more [`STOP_AGAIN`] later, every
//! controller is held still whenever no stream is on screen ([`Command::Hold`]), and a write that
//! failed is tried again instead of given up on.
//!
//! Every write, the stop included, plays the effect at the strength wanted, zero for a stop. These
//! drivers (xpad, hid-microsoft, hid-playstation) share the kernel's ff-memless layer, which sends
//! the controller a report only when an effect starts or stops: stopping an effect already stopped
//! sends nothing, so a second stop written as a stop would never reach a controller that missed
//! the first. Playing at zero always does.

use std::time::Duration;

/// The least time between two writes to one controller.
pub const MIN_GAP: Duration = Duration::from_millis(40);
/// The longest a vibration lasts without being asked for again.
const LONGEST: Duration = Duration::from_secs(5);
/// A stop is written a second time this long after the first, in case the first was lost on its
/// way (a Bluetooth report): one more write, not a burst.
pub const STOP_AGAIN: Duration = Duration::from_millis(250);
/// After a failed write, how long until the next try.
const RETRY_AFTER: Duration = Duration::from_secs(1);
/// How many of what a game asks for go to the log, per stream.
const LOGGED_CHANGES: u32 = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// The evdev node of a controller whose driver offers `FF_RUMBLE`.
    Attach(i32, String),
    Detach(i32),
    /// Strong (low-frequency) and weak (high-frequency) motors, 0 to 65535.
    Set { id: i32, strong: u16, weak: u16, duration: Duration },
    /// While held, every controller is kept still and what the game asks for is dropped: the
    /// stream is not on screen (its menu is open, the app is in the background, it ended).
    Hold(bool),
    /// Writes to the log what each controller was asked for since the last report.
    Report,
    /// Both motors of every controller for [`TEST_FOR`], held or not: Settings' vibration test.
    Test,
}

/// How long the vibration test runs.
pub const TEST_FOR: Duration = Duration::from_millis(600);

/// How long a requested vibration runs: never zero, never past [`LONGEST`].
pub fn lasting(duration: Duration) -> Duration {
    if duration.is_zero() { Duration::from_secs(1) } else { duration.min(LONGEST) }
}

#[cfg(target_os = "linux")]
pub(crate) mod linux {
    use std::collections::HashMap;
    use std::ffi::CString;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::{Duration, Instant};

    use super::{Command, LOGGED_CHANGES, MIN_GAP, RETRY_AFTER, STOP_AGAIN, TEST_FOR, lasting};

    const EV_FF: u16 = 0x15;
    const FF_RUMBLE: u16 = 0x50;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FfPair {
        a: u16,
        b: u16,
    }

    /// The kernel's `struct ff_effect`; the union is as large as its biggest member, the periodic
    /// effect with a pointer (28 bytes on 32-bit, 32 on 64-bit).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub(super) struct FfEffect {
        kind: u16,
        id: i16,
        direction: u16,
        trigger: FfPair,
        replay: FfPair,
        u: FfUnion,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    union FfUnion {
        rumble: FfPair,
        #[cfg(target_pointer_width = "32")]
        periodic: [usize; 7],
        #[cfg(target_pointer_width = "64")]
        periodic: [usize; 4],
    }

    const EVIOCSFF: u32 = (1 << 30) | ((std::mem::size_of::<FfEffect>() as u32) << 16) | ((b'E' as u32) << 8) | 0x80;

    /// What one controller was asked for since the last report.
    #[derive(Default)]
    struct Tally {
        asked: u32,
        logged: u32,
        writes: u32,
        stopped_again: u32,
        held_back: u32,
        failures: u32,
        on_since: Option<Instant>,
        longest_on: Duration,
        /// The strongest each motor was asked to run, 0 to 65535.
        peak: (u16, u16),
    }

    struct Motor {
        path: String,
        fd: i32,
        /// The evdev effect uploaded through `fd`, -1 before the first.
        effect: i16,
        /// What the controller was last told; `None` after a failed write, when it is unknown.
        shown: Option<(u16, u16)>,
        wanted: (u16, u16),
        until: Option<Instant>,
        written: Option<Instant>,
        /// When to write the stop a second time.
        confirm_at: Option<Instant>,
        retry_at: Option<Instant>,
        tally: Tally,
    }

    impl Drop for Motor {
        fn drop(&mut self) {
            self.close();
        }
    }

    impl Motor {
        fn new(path: String) -> Self {
            Motor {
                path,
                fd: -1,
                effect: -1,
                shown: Some((0, 0)),
                wanted: (0, 0),
                until: None,
                written: None,
                confirm_at: None,
                retry_at: None,
                tally: Tally::default(),
            }
        }

        /// Closing the node makes the kernel erase (and so stop) the effects uploaded through it.
        fn close(&mut self) {
            if self.fd >= 0 {
                unsafe { libc::close(self.fd) };
            }
            self.fd = -1;
            self.effect = -1;
        }

        fn needs_write(&self) -> bool {
            self.shown != Some(self.wanted)
        }

        /// When this motor next has something to do.
        fn due(&self) -> Option<Instant> {
            let write = self.needs_write().then(|| {
                let gap = self.written.map(|at| at + MIN_GAP);
                [gap, self.retry_at].into_iter().flatten().max().unwrap_or_else(Instant::now)
            });
            [write, self.confirm_at, self.until].into_iter().flatten().min()
        }

        fn want(&mut self, wanted: (u16, u16), until: Option<Instant>) {
            self.wanted = wanted;
            self.until = until;
        }

        fn write(&mut self) -> Result<(), String> {
            let (strong, weak) = self.wanted;
            if self.effect < 0 && (strong, weak) == (0, 0) {
                // Nothing was ever played through this node: nothing to stop.
                return Ok(());
            }
            if self.fd < 0 {
                let path = &self.path;
                let c_path = CString::new(path.as_str()).map_err(|e| e.to_string())?;
                self.fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) };
                if self.fd < 0 {
                    return Err(format!("{path}: {}", std::io::Error::last_os_error()));
                }
            }
            let mut effect = FfEffect {
                kind: FF_RUMBLE,
                id: self.effect,
                direction: 0,
                trigger: FfPair { a: 0, b: 0 },
                // Length 0 plays until stopped; the stop comes from here.
                replay: FfPair { a: 0, b: 0 },
                u: FfUnion { rumble: FfPair { a: strong, b: weak } },
            };
            if unsafe { libc::ioctl(self.fd, EVIOCSFF as _, &mut effect) } < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            self.effect = effect.id;
            let play = libc::input_event {
                time: libc::timeval { tv_sec: 0, tv_usec: 0 },
                type_: EV_FF,
                code: effect.id as u16,
                // Always played, even at zero: see the module's notes.
                value: 1,
            };
            let size = std::mem::size_of::<libc::input_event>();
            if unsafe { libc::write(self.fd, (&play as *const libc::input_event).cast(), size) } < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(())
        }

        /// Does what is due at `now`.
        fn step(&mut self, id: i32, now: Instant) {
            if self.until.is_some_and(|until| until <= now) {
                self.want((0, 0), None);
            }
            if self.needs_write() {
                let ready = self.written.is_none_or(|at| now >= at + MIN_GAP) && self.retry_at.is_none_or(|at| now >= at);
                if ready {
                    self.written = Some(now);
                    self.tally.writes += 1;
                    let wanted = self.wanted;
                    match self.write() {
                        Ok(()) => {
                            self.retry_at = None;
                            self.shown = Some(wanted);
                            self.track_on(wanted != (0, 0), now);
                            self.confirm_at = (wanted == (0, 0)).then(|| now + STOP_AGAIN);
                        }
                        Err(error) => self.failed(id, &error, now),
                    }
                }
                return;
            }
            if self.confirm_at.is_some_and(|at| at <= now) {
                self.confirm_at = None;
                self.written = Some(now);
                self.tally.stopped_again += 1;
                if let Err(error) = self.write() {
                    self.failed(id, &error, now);
                }
            }
        }

        fn failed(&mut self, id: i32, error: &str, now: Instant) {
            // Once per report: a game asks again and again.
            if self.tally.failures == 0 {
                eprintln!("rumble: controller {id}: {error}");
            }
            self.tally.failures += 1;
            self.shown = None;
            self.confirm_at = None;
            self.retry_at = Some(now + RETRY_AFTER);
            // A fresh node next time; the kernel stops what the old one played.
            self.close();
        }

        fn track_on(&mut self, on: bool, now: Instant) {
            match (on, self.tally.on_since) {
                (true, None) => self.tally.on_since = Some(now),
                (false, Some(since)) => {
                    self.tally.longest_on = self.tally.longest_on.max(now - since);
                    self.tally.on_since = None;
                }
                _ => {}
            }
        }

        fn report(&mut self, id: i32, now: Instant) {
            let tally = std::mem::take(&mut self.tally);
            let longest = tally.on_since.map_or(tally.longest_on, |since| tally.longest_on.max(now - since));
            if tally.asked + tally.held_back + tally.failures > 0 {
                eprintln!(
                    "rumble: controller {id}: {} asked, {} held back, {} written, stop sent again {} times, longest on {} ms, {} failed, strongest asked {}% strong {}% weak",
                    tally.asked,
                    tally.held_back,
                    tally.writes,
                    tally.stopped_again,
                    longest.as_millis(),
                    tally.failures,
                    percent(tally.peak.0),
                    percent(tally.peak.1),
                );
            }
            if self.shown != Some((0, 0)) {
                self.tally.on_since = tally.on_since;
            }
        }
    }

    /// Whether an evdev device's driver offers rumble.
    pub fn offers_rumble(ff_bits: &[u16]) -> bool {
        ff_bits.contains(&FF_RUMBLE)
    }

    fn percent(strength: u16) -> u32 {
        (u32::from(strength) * 100 + 32767) / 65535
    }

    pub fn run(commands: &Receiver<Command>) {
        let mut motors: HashMap<i32, Motor> = HashMap::new();
        let mut held = true;
        loop {
            let next = motors.values().filter_map(Motor::due).min();
            let timeout = next.map_or(Duration::from_secs(3600), |at| at.saturating_duration_since(Instant::now()));
            match commands.recv_timeout(timeout) {
                Ok(Command::Attach(id, path)) => {
                    eprintln!("rumble: controller {id} through {path}");
                    motors.insert(id, Motor::new(path));
                }
                Ok(Command::Detach(id)) => {
                    motors.remove(&id);
                }
                Ok(Command::Set { id, strong, weak, duration }) => {
                    if let Some(motor) = motors.get_mut(&id) {
                        if held {
                            motor.tally.held_back += 1;
                        } else {
                            motor.tally.asked += 1;
                            motor.tally.peak = (motor.tally.peak.0.max(strong), motor.tally.peak.1.max(weak));
                            if (strong, weak) != motor.wanted && motor.tally.logged < LOGGED_CHANGES {
                                motor.tally.logged += 1;
                                eprintln!("rumble: controller {id} strong={strong} weak={weak} for {} ms", duration.as_millis());
                            }
                            let until = ((strong, weak) != (0, 0)).then(|| Instant::now() + lasting(duration));
                            motor.want((strong, weak), until);
                        }
                    }
                }
                Ok(Command::Hold(hold)) => {
                    held = hold;
                    if hold {
                        for motor in motors.values_mut() {
                            motor.want((0, 0), None);
                        }
                    }
                }
                Ok(Command::Report) => {
                    let now = Instant::now();
                    for (id, motor) in &mut motors {
                        motor.report(*id, now);
                    }
                }
                Ok(Command::Test) => {
                    if motors.is_empty() {
                        eprintln!("rumble: test, but no controller here offers vibration");
                    }
                    for (id, motor) in &mut motors {
                        eprintln!("rumble: controller {id} test, both motors for {} ms", TEST_FOR.as_millis());
                        motor.tally.asked += 1;
                        motor.want((u16::MAX, u16::MAX), Some(Instant::now() + TEST_FOR));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            for (id, motor) in &mut motors {
                motor.step(*id, now);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn the_effect_has_the_kernels_size() {
            let expected = if cfg!(target_pointer_width = "64") { 48 } else { 44 };
            assert_eq!(std::mem::size_of::<super::FfEffect>(), expected);
        }

        use super::{Motor, RETRY_AFTER, STOP_AGAIN};
        use std::time::{Duration, Instant};

        #[test]
        fn a_failed_write_is_tried_again_and_the_stop_still_goes_out_twice() {
            let mut motor = Motor::new("/nonexistent/event99".into());
            let start = Instant::now();
            motor.want((40_000, 0), Some(start + Duration::from_secs(1)));
            motor.step(1, start);
            assert_eq!(motor.shown, None, "the node cannot be opened");
            assert_eq!(motor.due(), Some(start + RETRY_AFTER.min(Duration::from_secs(1))));
            // The game stops before the retry: the stop is due then, not dropped.
            motor.want((0, 0), None);
            motor.step(1, start + Duration::from_millis(500));
            assert_eq!(motor.shown, None);
            motor.step(1, start + RETRY_AFTER);
            assert_eq!(motor.shown, Some((0, 0)));
            assert_eq!(motor.due(), Some(start + RETRY_AFTER + STOP_AGAIN));
            motor.step(1, start + RETRY_AFTER + STOP_AGAIN);
            assert_eq!((motor.tally.stopped_again, motor.due()), (1, None));
        }

        #[test]
        fn a_vibration_nobody_renews_ends_by_itself() {
            let mut motor = Motor::new("/nonexistent/event99".into());
            let start = Instant::now();
            motor.want((0, 0), None);
            motor.step(1, start);
            assert_eq!((motor.tally.writes, motor.due()), (0, None), "still and never played: nothing to write");
            motor.until = Some(start + Duration::from_millis(300));
            assert_eq!(motor.due(), Some(start + Duration::from_millis(300)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vibration_always_ends() {
        assert_eq!(lasting(Duration::ZERO), Duration::from_secs(1));
        assert_eq!(lasting(Duration::from_millis(200)), Duration::from_millis(200));
        assert_eq!(lasting(Duration::from_secs(60)), LONGEST);
    }
}
