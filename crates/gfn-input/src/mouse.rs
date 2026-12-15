//! A mouse moved with a controller or the remote's arrow keys, for launchers and dialogs that take
//! nothing else. TVs without a Magic Remote have no other pointer.

use std::time::{Duration, Instant};

/// Full stick, in 1080p pixels per second.
const STICK_SPEED: f32 = 1_300.0;
/// Arrow keys start slowly, to reach small buttons, and speed up while held.
const KEY_SPEED: (f32, f32) = (220.0, 1_300.0);
const KEY_RAMP: Duration = Duration::from_millis(1_200);
const DEADZONE: f32 = 0.15;
/// Wheel notches per second with the stick fully pushed.
const SCROLL_SPEED: f32 = 14.0;
/// A late tick must not throw the pointer across the screen.
const LONGEST_STEP: Duration = Duration::from_millis(50);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Default, PartialEq)]
pub struct Step {
    pub dx: f32,
    pub dy: f32,
    /// Whole wheel notches, positive up.
    pub wheel: i32,
}

#[derive(Debug)]
pub struct StickMouse {
    /// In stream pixels.
    pub x: f32,
    pub y: f32,
    stick: (i16, i16),
    scroll: i16,
    arrows: [bool; 4],
    arrows_since: Instant,
    scrolled: f32,
    last: Instant,
}

impl StickMouse {
    pub fn new((width, height): (u32, u32)) -> Self {
        Self {
            x: width as f32 / 2.0,
            y: height as f32 / 2.0,
            stick: (0, 0),
            scroll: 0,
            arrows: [false; 4],
            arrows_since: Instant::now(),
            scrolled: 0.0,
            last: Instant::now(),
        }
    }

    /// `SDL_GameControllerAxis` numbering: the left stick moves, the right one scrolls.
    pub fn axis(&mut self, axis: u8, value: i16) {
        let was_moving = self.moving();
        match axis {
            0 => self.stick.0 = value,
            1 => self.stick.1 = value,
            3 => self.scroll = value,
            _ => return,
        }
        self.woke(was_moving);
    }

    pub fn arrow(&mut self, arrow: Arrow, pressed: bool) {
        let was_moving = self.moving();
        if pressed && !self.arrows.contains(&true) {
            self.arrows_since = Instant::now();
        }
        self.arrows[arrow as usize] = pressed;
        self.woke(was_moving);
    }

    /// Lets go of the sticks and arrows; the pointer stays where it is.
    pub fn rest(&mut self) {
        (self.stick, self.scroll, self.arrows, self.scrolled) = ((0, 0), 0, [false; 4], 0.0);
    }

    pub fn moving(&self) -> bool {
        let (x, y) = curve(self.stick.0, self.stick.1);
        x != 0.0 || y != 0.0 || curve(0, self.scroll).1 != 0.0 || self.arrows.contains(&true)
    }

    /// The time at rest is not part of the first step.
    fn woke(&mut self, was_moving: bool) {
        if !was_moving {
            self.last = Instant::now();
        }
    }

    /// Moves by the time since the last call, staying on the picture.
    pub fn step(&mut self, (width, height): (u32, u32)) -> Step {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.last).min(LONGEST_STEP).as_secs_f32();
        self.last = now;
        self.advance(elapsed, now.saturating_duration_since(self.arrows_since), width as f32, height as f32)
    }

    fn advance(&mut self, seconds: f32, held: Duration, width: f32, height: f32) -> Step {
        let scale = height / 1080.0 * seconds;
        let (x, y) = curve(self.stick.0, self.stick.1);
        let ramp = (held.as_secs_f32() / KEY_RAMP.as_secs_f32()).min(1.0);
        let key_speed = KEY_SPEED.0 + (KEY_SPEED.1 - KEY_SPEED.0) * ramp * ramp;
        let key = |back: Arrow, forward: Arrow| f32::from(i8::from(self.arrows[forward as usize]) - i8::from(self.arrows[back as usize]));
        let dx = (x * STICK_SPEED + key(Arrow::Left, Arrow::Right) * key_speed) * scale;
        let dy = (y * STICK_SPEED + key(Arrow::Up, Arrow::Down) * key_speed) * scale;
        (self.x, self.y) = ((self.x + dx).clamp(0.0, width - 1.0), (self.y + dy).clamp(0.0, height - 1.0));
        self.scrolled -= curve(0, self.scroll).1 * SCROLL_SPEED * seconds;
        let wheel = self.scrolled.trunc();
        self.scrolled -= wheel;
        Step { dx, dy, wheel: wheel as i32 }
    }
}

/// Stick position as a direction and 0-1 strength, squared so that small pushes are precise.
fn curve(x: i16, y: i16) -> (f32, f32) {
    let (x, y) = (f32::from(x) / 32_767.0, f32::from(y) / 32_767.0);
    let length = x.hypot(y);
    if length <= DEADZONE {
        return (0.0, 0.0);
    }
    let strength = ((length.min(1.0) - DEADZONE) / (1.0 - DEADZONE)).powi(2);
    (x / length * strength, y / length * strength)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: (f32, f32) = (1920.0, 1080.0);

    #[test]
    fn the_stick_moves_the_pointer_and_stops_at_the_edges() {
        let mut mouse = StickMouse::new((1920, 1080));
        assert!(!mouse.moving());
        mouse.axis(0, 3_000);
        assert!(!mouse.moving(), "inside the dead zone");
        mouse.axis(0, i16::MAX);
        assert!(mouse.moving());
        let step = mouse.advance(0.1, Duration::ZERO, HD.0, HD.1);
        assert!((step.dx - 130.0).abs() < 1.0 && step.dy == 0.0, "{step:?}");
        (0..100).for_each(|_| drop(mouse.advance(0.1, Duration::ZERO, HD.0, HD.1)));
        assert_eq!((mouse.x, mouse.y), (1919.0, 540.0));
    }

    #[test]
    fn arrows_speed_up_while_held() {
        let mut mouse = StickMouse::new((1920, 1080));
        mouse.arrow(Arrow::Up, true);
        let first = mouse.advance(0.016, Duration::ZERO, HD.0, HD.1).dy;
        let later = mouse.advance(0.016, KEY_RAMP, HD.0, HD.1).dy;
        assert!(first < 0.0 && later < first * 4.0, "{first} {later}");
        mouse.arrow(Arrow::Up, false);
        assert!(!mouse.moving());
    }

    #[test]
    fn the_right_stick_scrolls_whole_notches() {
        let mut mouse = StickMouse::new((1920, 1080));
        mouse.axis(3, i16::MAX); // down
        let notches: i32 = (0..100).map(|_| mouse.advance(0.01, Duration::ZERO, HD.0, HD.1).wheel).sum();
        assert!((-14..=-13).contains(&notches), "{notches}");
    }
}
