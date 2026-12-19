//! Controller vibration, for the evdev controllers of [`crate::evdev`].
//!
//! A controller vibrates when its kernel driver offers force feedback (`FF_RUMBLE`, such as xpad
//! for Xbox controllers on USB): it gets an evdev rumble effect. Controllers over Bluetooth do
//! not: on LG's TVs the Bluetooth stack runs in user space and does not pass the controller's
//! rumble report on (see docs/TECHNICAL-NOTES.md).
//!
//! The game says how strong each motor is and for how long; a write goes out only when the
//! strength changes, and never sooner than [`MIN_GAP`] after the last one to the same controller,
//! so a game that changes it every frame cannot flood the driver.

use std::time::Duration;

/// The least time between two writes to one controller.
pub const MIN_GAP: Duration = Duration::from_millis(40);
/// The longest a vibration lasts without being asked for again.
const LONGEST: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// The evdev node of a controller whose driver offers `FF_RUMBLE`.
    Attach(i32, String),
    Detach(i32),
    /// Strong (low-frequency) and weak (high-frequency) motors, 0 to 65535.
    Set { id: i32, strong: u16, weak: u16, duration: Duration },
}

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

    use super::{Command, MIN_GAP, lasting};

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

    struct Motor {
        path: String,
        fd: i32,
        /// The evdev effect uploaded, -1 before the first.
        effect: i16,
        shown: (u16, u16),
        wanted: (u16, u16),
        until: Option<Instant>,
        written: Option<Instant>,
        failed: bool,
    }

    impl Drop for Motor {
        fn drop(&mut self) {
            if self.fd >= 0 {
                unsafe { libc::close(self.fd) };
            }
        }
    }

    impl Motor {
        fn due(&self) -> Option<Instant> {
            let gap = self.written.map(|at| at + MIN_GAP);
            let write = (self.wanted != self.shown && !self.failed).then(|| gap.unwrap_or_else(Instant::now));
            [write, self.until].into_iter().flatten().min()
        }

        fn write(&mut self) -> Result<(), String> {
            if self.fd < 0 {
                let path = &self.path;
                let c_path = CString::new(path.as_str()).map_err(|e| e.to_string())?;
                self.fd = unsafe { libc::open(c_path.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC) };
                if self.fd < 0 {
                    return Err(format!("{path}: {}", std::io::Error::last_os_error()));
                }
            }
            let (strong, weak) = self.wanted;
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
                value: i32::from(self.wanted != (0, 0)),
            };
            let size = std::mem::size_of::<libc::input_event>();
            if unsafe { libc::write(self.fd, (&play as *const libc::input_event).cast(), size) } < 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(())
        }
    }

    /// Whether an evdev device's driver offers rumble.
    pub fn offers_rumble(ff_bits: &[u16]) -> bool {
        ff_bits.contains(&FF_RUMBLE)
    }

    pub fn run(commands: &Receiver<Command>) {
        let mut motors: HashMap<i32, Motor> = HashMap::new();
        loop {
            let next = motors.values().filter_map(Motor::due).min();
            let timeout = next.map_or(Duration::from_secs(3600), |at| at.saturating_duration_since(Instant::now()));
            match commands.recv_timeout(timeout) {
                Ok(Command::Attach(id, path)) => {
                    eprintln!("rumble: controller {id} through {path}");
                    let motor =
                        Motor { path, fd: -1, effect: -1, shown: (0, 0), wanted: (0, 0), until: None, written: None, failed: false };
                    motors.insert(id, motor);
                }
                Ok(Command::Detach(id)) => {
                    motors.remove(&id);
                }
                Ok(Command::Set { id, strong, weak, duration }) => {
                    if let Some(motor) = motors.get_mut(&id) {
                        motor.wanted = (strong, weak);
                        motor.until = (motor.wanted != (0, 0)).then(|| Instant::now() + lasting(duration));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            for (id, motor) in &mut motors {
                if motor.until.is_some_and(|until| until <= now) {
                    motor.wanted = (0, 0);
                    motor.until = None;
                }
                let ready = motor.written.is_none_or(|at| now >= at + MIN_GAP);
                if motor.wanted == motor.shown || motor.failed || !ready {
                    continue;
                }
                motor.written = Some(now);
                match motor.write() {
                    Ok(()) => motor.shown = motor.wanted,
                    Err(error) => {
                        // Once per controller: a game asks again and again.
                        eprintln!("rumble: controller {id}: {error}");
                        motor.failed = true;
                    }
                }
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
