//! Turns SDL input into the engine's captured input, following OpenNOW's desktop capture
//! (MIT, opennow-streamer-platform `SdlInputCapture`): Windows virtual keys, ×120 wheel steps,
//! XInput button masks, a radial stick deadzone and a 100 ms controller keepalive.
//!
//! The mouse mode follows the game's cursor: when the server hides it the pointer is locked and
//! reports relative motion; when it is visible the pointer stays free and positions are sent as
//! absolute coordinates inside the letterboxed picture.

pub mod evdev;
mod gamepad;
mod keymap;
mod mouse;
pub mod rumble;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gfn_sdl::InputEvent;
use opennow_streamer_platform_webos::{CapturedInput, CapturedInputQueue, CapturedInputSample, RemoteCursor, RemoteCursorState};
use opennow_streamer_protocol::text_input::TextInputError;

use gamepad::Gamepads;
use mouse::{Arrow, StickMouse};

const KEEPALIVE: Duration = Duration::from_millis(100);
const VK_LSHIFT: u16 = 0xa0;
const SCANCODE_RETURN: i32 = 40;
const SCANCODE_ESCAPE: i32 = 41;
const SCANCODE_TAB: i32 = 43;
const SCANCODE_KP_ENTER: i32 = 88;
const NVST_SHIFT: u16 = 0x01;

/// On-screen keyboard output waiting to go out in order. The core carries one Unicode text at a
/// time, so text queues here while the previous one is still being sent, and the keys typed after
/// it wait behind it.
#[derive(Debug)]
enum Typed {
    Text(String),
    /// A virtual key and whether it is typed with Shift.
    Key(u16, bool),
}
const WHEEL_STEP: i32 = 120;

/// What the embedder should do with the local pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pointer {
    /// Input is not captured: normal desktop pointer.
    Free,
    /// Locked and hidden, raw motion only.
    Relative,
    /// Visible with this `SDL_SystemCursor` shape; positions go to the game as absolute.
    Absolute { shape: u8 },
}

pub struct InputCapture {
    queue: Arc<CapturedInputQueue>,
    cursor: Arc<RemoteCursor>,
    /// Whether the user has handed input to the stream. Always true on the TV, where there is
    /// no desktop to give the pointer back to.
    captured: bool,
    always_captured: bool,
    focused: bool,
    stream_size: (u32, u32),
    relative_available: bool,
    pressed_keys: HashMap<i32, u16>,
    pressed_buttons: u8,
    /// A Ctrl+Alt release swallows the matching key-ups so the game never sees half a chord.
    swallowed: Vec<i32>,
    gamepads: Gamepads,
    /// When the kernel took in the controller event being handled, if its reader said.
    event_at: Option<Instant>,
    last_keepalive: Instant,
    typing: VecDeque<Typed>,
    /// Set while the controller and the remote's arrows move a mouse instead of reaching the game.
    mouse: Option<StickMouse>,
}

impl InputCapture {
    pub fn new(queue: Arc<CapturedInputQueue>, cursor: Arc<RemoteCursor>, always_captured: bool) -> Self {
        Self {
            queue,
            cursor,
            captured: always_captured,
            always_captured,
            focused: always_captured,
            stream_size: (1920, 1080),
            relative_available: true,
            pressed_keys: HashMap::new(),
            pressed_buttons: 0,
            swallowed: Vec::new(),
            gamepads: Gamepads::default(),
            event_at: None,
            last_keepalive: Instant::now(),
            typing: VecDeque::new(),
            mouse: None,
        }
    }

    pub fn mouse_mode(&self) -> bool {
        self.mouse.is_some()
    }

    pub fn set_mouse_mode(&mut self, on: bool) {
        if on == self.mouse_mode() {
            return;
        }
        // Whatever is held belongs to the mode being left.
        self.release_all();
        for input in self.gamepads.neutral() {
            self.queue.push(input);
        }
        self.mouse = on.then(|| StickMouse::new(self.stream_size));
        self.send_mouse_position();
    }

    /// Whether [`InputCapture::tick`] should run at the display's rate.
    pub fn mouse_moving(&self) -> bool {
        self.mouse.as_ref().is_some_and(StickMouse::moving)
    }

    /// Where to draw the mouse mode's pointer on a screen this size; `None` while the game hides
    /// the cursor, as in a first-person view.
    pub fn mouse_position(&self, width: u32, height: u32) -> Option<(f32, f32)> {
        let mouse = self.mouse.as_ref().filter(|_| self.pointer() != Pointer::Relative)?;
        let (left, top, w, h) = gfn_sdl::letterbox_rect(self.stream_size.0, self.stream_size.1, width, height);
        let on_screen = |at: f32, from: i32, extent: u32, stream: u32| from as f32 + at * extent as f32 / stream as f32;
        Some((on_screen(mouse.x, left, w, self.stream_size.0), on_screen(mouse.y, top, h, self.stream_size.1)))
    }

    fn send_mouse_position(&self) {
        let Some(mouse) = &self.mouse else { return };
        let limit = |value: u32| value.min(u32::from(u16::MAX)) as u16;
        self.queue.push(CapturedInput::MouseAbsolute {
            x: mouse.x as u16,
            y: mouse.y as u16,
            width: limit(self.stream_size.0),
            height: limit(self.stream_size.1),
        });
    }

    fn move_mouse(&mut self) {
        let hidden = self.pointer() == Pointer::Relative;
        let Some(mouse) = self.mouse.as_mut().filter(|mouse| mouse.moving()) else { return };
        let step = mouse.step(self.stream_size);
        if step.wheel != 0 {
            self.queue.push(CapturedInput::MouseWheel { delta_x: 0, delta_y: clamp_i16(step.wheel * WHEEL_STEP) });
        }
        if step.dx == 0.0 && step.dy == 0.0 {
            return;
        }
        if hidden {
            self.queue.push(CapturedInput::MouseMove {
                delta_x: clamp_i16(step.dx.round() as i32),
                delta_y: clamp_i16(step.dy.round() as i32),
            });
        } else {
            self.send_mouse_position();
        }
    }

    /// What the mouse mode takes for itself; the rest goes on as usual.
    fn mouse_event(&mut self, event: &InputEvent) -> bool {
        let Some(mouse) = &mut self.mouse else { return false };
        match *event {
            InputEvent::ControllerAxis { axis, value, .. } => mouse.axis(axis, value),
            InputEvent::ControllerButton { button, pressed, .. } => match button {
                0 => self.button(1, pressed),
                1 => self.button(3, pressed),
                3 => self.key(SCANCODE_RETURN, 0, pressed, false),
                9 => self.key(SCANCODE_ESCAPE, 0, pressed, false),
                10 => self.key(SCANCODE_TAB, 0, pressed, false),
                // The D-pad stays a keyboard, for lists.
                11 => self.key(82, 0, pressed, false),
                12 => self.key(81, 0, pressed, false),
                13 => self.key(80, 0, pressed, false),
                14 => self.key(79, 0, pressed, false),
                // Guide still opens the menu.
                5 => return false,
                _ => {}
            },
            InputEvent::Key { repeat: true, .. } => return true,
            InputEvent::Key { scancode, pressed, .. } => match scancode {
                79 => mouse.arrow(Arrow::Right, pressed),
                80 => mouse.arrow(Arrow::Left, pressed),
                81 => mouse.arrow(Arrow::Down, pressed),
                82 => mouse.arrow(Arrow::Up, pressed),
                SCANCODE_RETURN | SCANCODE_KP_ENTER => self.button(1, pressed),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    pub fn set_stream_size(&mut self, width: u32, height: u32) {
        self.stream_size = (width.max(1), height.max(1));
    }

    /// webOS's SDL has no relative mode and the Magic Remote is an absolute pointer: deltas from
    /// it stop at the screen edge and drift from the game's cursor, so positions are sent instead.
    pub fn set_relative_unavailable(&mut self) {
        self.relative_available = false;
    }

    pub fn relative_available(&self) -> bool {
        self.relative_available
    }

    pub fn is_captured(&self) -> bool {
        self.captured && self.focused
    }

    pub fn pointer(&self) -> Pointer {
        if !self.is_captured() {
            return Pointer::Free;
        }
        match self.cursor.state() {
            RemoteCursorState::Hidden => Pointer::Relative,
            RemoteCursorState::Predefined(id) => Pointer::Absolute { shape: system_cursor(id) },
            RemoteCursorState::Unknown | RemoteCursorState::Custom(_) => {
                Pointer::Absolute { shape: gfn_sdl::SystemCursors::ARROW }
            }
        }
    }

    /// Text from the on-screen keyboard, for the game to receive as typed characters.
    ///
    /// What a US keyboard types goes as key presses, the layout the session asks the cloud PC for
    /// (the core's `keyboardLayout`, en-US unless set): pages that read keys rather than text, such
    /// as one-box-per-digit code fields, only see those. The rest (accents, ñ, ¿) goes as Unicode
    /// text, which has no key on that layout.
    pub fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            match keymap::us_key(c) {
                Some((virtual_key, shift)) => self.typing.push_back(Typed::Key(virtual_key, shift)),
                None => match self.typing.back_mut() {
                    Some(Typed::Text(pending)) => pending.push(c),
                    _ => self.typing.push_back(Typed::Text(c.to_string())),
                },
            }
        }
        self.flush_typing();
    }

    /// An editing key (Backspace, Enter, ...) pressed on the on-screen keyboard, kept in order
    /// with the text around it.
    pub fn type_key(&mut self, scancode: i32) {
        if let Some(virtual_key) = keymap::virtual_key(scancode) {
            self.typing.push_back(Typed::Key(virtual_key, false));
            self.flush_typing();
        }
    }

    fn flush_typing(&mut self) {
        while let Some(next) = self.typing.front() {
            match next {
                Typed::Text(text) => match self.queue.submit_text(text.as_bytes()) {
                    Err(TextInputError::Busy) => return,
                    Err(TextInputError::Unavailable) => {
                        let text = text.clone();
                        self.type_as_keys(&text);
                    }
                    Ok(()) | Err(TextInputError::Invalid | TextInputError::TooLarge) => {}
                },
                Typed::Key(virtual_key, shift) => self.tap_typed(*virtual_key, *shift),
            }
            self.typing.pop_front();
        }
    }

    /// For a server that takes no Unicode text: what a US keyboard can type, as key presses.
    fn type_as_keys(&self, text: &str) {
        for (virtual_key, shift) in text.chars().filter_map(keymap::us_key) {
            self.tap_typed(virtual_key, shift);
        }
    }

    /// One typed character's key, with Shift held around it when it needs it.
    fn tap_typed(&self, virtual_key: u16, shift: bool) {
        if shift {
            self.queue.push(CapturedInput::Key { virtual_key: VK_LSHIFT, modifiers: 0, pressed: true });
        }
        self.tap(virtual_key, if shift { NVST_SHIFT } else { 0 });
        if shift {
            self.queue.push(CapturedInput::Key { virtual_key: VK_LSHIFT, modifiers: 0, pressed: false });
        }
    }

    fn tap(&self, virtual_key: u16, modifiers: u16) {
        self.queue.push(CapturedInput::Key { virtual_key, modifiers, pressed: true });
        self.queue.push(CapturedInput::Key { virtual_key, modifiers, pressed: false });
    }

    /// Says when the kernel took in the controller event handed over next, so the server is told
    /// that time rather than when this thread got round to it.
    pub fn controller_event_at(&mut self, at: Instant) {
        self.event_at = Some(at);
    }

    /// Call once per main-loop iteration: re-sends controller state the server times out without.
    pub fn tick(&mut self) {
        self.flush_typing();
        self.move_mouse();
        for (input, captured_at) in self.gamepads.moved() {
            self.queue.push_sample(CapturedInputSample { input, captured_at });
        }
        if self.last_keepalive.elapsed() >= KEEPALIVE {
            self.last_keepalive = Instant::now();
            for input in self.gamepads.keepalive() {
                self.queue.push(input);
            }
        }
    }

    pub fn controller_connected(&mut self, instance_id: i32) {
        if let Some(input) = self.gamepads.connect(instance_id) {
            self.queue.push(input);
        }
    }

    /// The controller playing in the game's `slot` (0 to 3).
    pub fn controller_in_slot(&self, slot: u8) -> Option<i32> {
        self.gamepads.in_slot(usize::from(slot))
    }

    pub fn controller_disconnected(&mut self, instance_id: i32) {
        if let Some(input) = self.gamepads.disconnect(instance_id) {
            self.queue.push(input);
        }
    }

    /// Lets go of everything the game holds (keys, buttons, controllers back to neutral) and, off
    /// the TV, gives the pointer back; for when the app takes input over, e.g. to show a menu.
    pub fn release(&mut self) {
        self.release_all();
        self.typing.clear();
        self.queue.discard_text();
        if let Some(mouse) = &mut self.mouse {
            mouse.rest();
        }
        for input in self.gamepads.neutral() {
            self.queue.push(input);
        }
        if !self.always_captured {
            self.captured = false;
        }
    }

    /// `window_size` is in window coordinates (what mouse events use).
    pub fn handle(&mut self, event: InputEvent, window_size: (u32, u32)) {
        let event_at = self.event_at.take();
        if self.mouse_event(&event) {
            return;
        }
        match event {
            InputEvent::FocusGained => self.focused = true,
            InputEvent::FocusLost => {
                self.release_all();
                self.focused = false;
                // The TV never waits for a capturing click, so input must come back with focus
                // after the keyboard panel or a system overlay.
                if !self.always_captured {
                    self.captured = false;
                }
            }
            InputEvent::Key { scancode, modifiers, pressed, repeat, .. } => self.key(scancode, modifiers, pressed, repeat),
            InputEvent::MouseMotion { x, y, xrel, yrel } => self.motion(x, y, xrel, yrel, window_size),
            InputEvent::MouseButton { button, pressed } => self.button(button, pressed),
            InputEvent::MouseWheel { x, y, flipped } if self.is_captured() && (x != 0 || y != 0) => {
                let sign = if flipped { -1 } else { 1 };
                self.queue.push(CapturedInput::MouseWheel {
                    delta_x: clamp_i16(x.saturating_mul(WHEEL_STEP).saturating_mul(sign)),
                    delta_y: clamp_i16(y.saturating_mul(WHEEL_STEP).saturating_mul(sign)),
                });
            }
            InputEvent::ControllerButton { instance_id, button, pressed } => {
                let captured_at = event_at.unwrap_or_else(Instant::now);
                if let Some(input) = self.gamepads.button(instance_id, button, pressed) {
                    self.queue.push_sample(CapturedInputSample { input, captured_at });
                }
            }
            InputEvent::ControllerAxis { instance_id, axis, value } => {
                let at = event_at.unwrap_or_else(Instant::now);
                self.gamepads.axis(instance_id, axis, value, at);
            }
            _ => {}
        }
    }

    fn key(&mut self, scancode: i32, keymod: u16, pressed: bool, repeat: bool) {
        if !pressed {
            if let Some(index) = self.swallowed.iter().position(|&s| s == scancode) {
                self.swallowed.swap_remove(index);
                return;
            }
            if let Some(virtual_key) = self.pressed_keys.remove(&scancode) {
                let modifiers = keymap::modifiers(scancode, keymod);
                self.queue.push(CapturedInput::Key { virtual_key, modifiers, pressed: false });
            }
            return;
        }
        if repeat || !self.is_captured() {
            return;
        }
        if (keymap::is_ctrl(scancode) || keymap::is_alt(scancode)) && keymap::has_ctrl_and_alt(keymod) {
            self.swallowed.push(scancode);
            self.release_all();
            self.captured = false;
            return;
        }
        let Some(virtual_key) = keymap::virtual_key(scancode) else { return };
        if self.pressed_keys.insert(scancode, virtual_key).is_none() {
            let modifiers = keymap::modifiers(scancode, keymod);
            self.queue.push(CapturedInput::Key { virtual_key, modifiers, pressed: true });
        }
    }

    fn motion(&mut self, x: i32, y: i32, xrel: i32, yrel: i32, window_size: (u32, u32)) {
        match self.pointer() {
            Pointer::Free => {}
            Pointer::Relative if self.relative_available => {
                if xrel != 0 || yrel != 0 {
                    self.queue.push(CapturedInput::MouseMove { delta_x: clamp_i16(xrel), delta_y: clamp_i16(yrel) });
                }
            }
            Pointer::Relative | Pointer::Absolute { .. } => {
                let (stream_w, stream_h) = self.stream_size;
                let (left, top, width, height) = gfn_sdl::letterbox_rect(stream_w, stream_h, window_size.0, window_size.1);
                let (width, height) = (width.max(1), height.max(1));
                // The server places the cursor at x/y in stream pixels and ignores the reference
                // size, so a 1080p window on a 1440p stream reached only the top-left 1920x1080.
                let scale = |offset: i32, extent: u32, stream: u32| {
                    let offset = i64::from(offset.clamp(0, extent as i32 - 1));
                    (offset * i64::from(stream) / i64::from(extent)).min(i64::from(u16::MAX)) as u16
                };
                self.queue.push(CapturedInput::MouseAbsolute {
                    x: scale(x - left, width, stream_w),
                    y: scale(y - top, height, stream_h),
                    width: stream_w.min(u32::from(u16::MAX)) as u16,
                    height: stream_h.min(u32::from(u16::MAX)) as u16,
                });
            }
        }
    }

    fn button(&mut self, button: u8, pressed: bool) {
        if !(1..=5).contains(&button) {
            return;
        }
        let mask = 1 << button;
        if pressed && !self.captured {
            // The click that hands input to the stream is not the game's click.
            self.captured = true;
            self.focused = true;
            return;
        }
        if pressed && self.is_captured() && self.pressed_buttons & mask == 0 {
            self.pressed_buttons |= mask;
            self.queue.push(CapturedInput::MouseButton { button, pressed: true });
        } else if !pressed && self.pressed_buttons & mask != 0 {
            self.pressed_buttons &= !mask;
            self.queue.push(CapturedInput::MouseButton { button, pressed: false });
        }
    }

    /// Leaving capture must not strand a held key or button in the game.
    fn release_all(&mut self) {
        for (_, virtual_key) in self.pressed_keys.drain() {
            self.queue.push(CapturedInput::Key { virtual_key, modifiers: 0, pressed: false });
        }
        for button in 1..=5u8 {
            if self.pressed_buttons & (1 << button) != 0 {
                self.queue.push(CapturedInput::MouseButton { button, pressed: false });
            }
        }
        self.pressed_buttons = 0;
    }
}

/// Server predefined cursor ids to `SDL_SystemCursor`, as the desktop client maps them.
fn system_cursor(id: u8) -> u8 {
    use gfn_sdl::SystemCursors as C;
    match id {
        2 => C::IBEAM,
        3 => C::WAIT,
        4 => C::CROSSHAIR,
        5 => C::WAITARROW,
        6 => C::SIZENWSE,
        7 => C::SIZENESW,
        8 => C::SIZEWE,
        9 => C::SIZENS,
        10 => C::SIZEALL,
        12 => C::HAND,
        _ => C::ARROW,
    }
}

fn clamp_i16(value: i32) -> i16 {
    value.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn capture(always: bool) -> (InputCapture, Arc<CapturedInputQueue>, Arc<RemoteCursor>) {
        let queue = Arc::new(CapturedInputQueue::default());
        let cursor = Arc::new(RemoteCursor::default());
        (InputCapture::new(Arc::clone(&queue), Arc::clone(&cursor), always), queue, cursor)
    }

    fn drain(queue: &CapturedInputQueue) -> Vec<CapturedInput> {
        std::iter::from_fn(|| queue.take()).collect()
    }

    fn key(scancode: i32, modifiers: u16, pressed: bool) -> InputEvent {
        InputEvent::Key { scancode, keycode: 0, modifiers, pressed, repeat: false }
    }

    const WINDOW: (u32, u32) = (1280, 720);

    #[test]
    fn first_click_captures_without_reaching_the_game() {
        let (mut input, queue, _) = capture(false);
        input.handle(key(4, 0, true), WINDOW);
        input.handle(InputEvent::MouseButton { button: 1, pressed: true }, WINDOW);
        input.handle(InputEvent::MouseButton { button: 1, pressed: false }, WINDOW);
        assert!(drain(&queue).is_empty());
        input.handle(key(4, 0, true), WINDOW);
        assert_eq!(drain(&queue), vec![CapturedInput::Key { virtual_key: 0x41, modifiers: 0, pressed: true }]);
    }

    #[test]
    fn ctrl_alt_releases_held_input_and_swallows_the_chord() {
        let (mut input, queue, _) = capture(true);
        input.handle(key(26, 0, true), WINDOW); // W held
        input.handle(InputEvent::MouseButton { button: 3, pressed: true }, WINDOW);
        input.handle(key(224, 0x0040, true), WINDOW); // LCtrl
        input.handle(key(226, 0x0040 | 0x0100, true), WINDOW); // LAlt -> release
        input.handle(key(226, 0x0040, false), WINDOW);
        input.handle(key(224, 0, false), WINDOW);
        input.handle(key(26, 0, false), WINDOW);
        let events = drain(&queue);
        assert!(!input.is_captured());
        assert!(events.contains(&CapturedInput::Key { virtual_key: 0x57, modifiers: 0, pressed: false }));
        assert!(events.contains(&CapturedInput::Key { virtual_key: 0xa2, modifiers: 0, pressed: false }));
        assert!(events.contains(&CapturedInput::MouseButton { button: 3, pressed: false }));
        assert!(!events.iter().any(|e| matches!(e, CapturedInput::Key { virtual_key: 0xa4, .. })));
        let key_ups = events.iter().filter(|e| matches!(e, CapturedInput::Key { pressed: false, .. })).count();
        assert_eq!(key_ups, 2, "{events:?}");
    }

    #[test]
    fn mouse_mode_clicks_where_the_stick_points_and_hides_the_pad_from_the_game() {
        let (mut input, queue, cursor) = capture(true);
        cursor.apply(&[0, 1, 0]); // a visible arrow
        input.controller_connected(7);
        drain(&queue);
        input.set_mouse_mode(true);
        assert_eq!(drain(&queue).last(), Some(&CapturedInput::MouseAbsolute { x: 960, y: 540, width: 1920, height: 1080 }));
        assert_eq!(input.mouse_position(1920, 1080), Some((960.0, 540.0)));
        input.handle(InputEvent::ControllerButton { instance_id: 7, button: 0, pressed: true }, WINDOW);
        input.handle(InputEvent::ControllerButton { instance_id: 7, button: 0, pressed: false }, WINDOW);
        let click = |pressed| CapturedInput::MouseButton { button: 1, pressed };
        assert_eq!(drain(&queue), vec![click(true), click(false)]);
        input.handle(key(40, 0, true), WINDOW); // OK on the remote
        assert_eq!(drain(&queue), vec![click(true)]);
        input.set_mouse_mode(false);
        assert!(drain(&queue).contains(&click(false)), "a held click is let go");
        input.handle(InputEvent::ControllerButton { instance_id: 7, button: 0, pressed: true }, WINDOW);
        assert!(matches!(drain(&queue)[..], [CapturedInput::Gamepad { buttons: 0x1000, .. }]));
    }

    #[test]
    fn the_arrows_move_the_mouse_until_let_go() {
        let (mut input, queue, cursor) = capture(true);
        cursor.apply(&[0, 1, 0]);
        input.set_mouse_mode(true);
        drain(&queue);
        input.handle(key(79, 0, true), WINDOW);
        std::thread::sleep(Duration::from_millis(20));
        input.tick();
        assert!(matches!(drain(&queue)[..], [CapturedInput::MouseAbsolute { x: 961.., y: 540, .. }]));
        input.handle(key(79, 0, false), WINDOW);
        assert!(!input.mouse_moving());
        input.tick();
        assert!(drain(&queue).is_empty());
    }

    #[test]
    fn guide_still_opens_the_menu_in_mouse_mode() {
        let (mut input, queue, _) = capture(true);
        input.controller_connected(7);
        input.set_mouse_mode(true);
        drain(&queue);
        input.handle(InputEvent::ControllerButton { instance_id: 7, button: 5, pressed: true }, WINDOW);
        assert_eq!(drain(&queue), [CapturedInput::Guide]);
    }

    #[test]
    fn release_lets_go_of_keys_and_controllers() {
        let (mut input, queue, _) = capture(false);
        input.handle(InputEvent::MouseButton { button: 1, pressed: true }, WINDOW); // captures
        input.controller_connected(7);
        input.handle(key(26, 0, true), WINDOW);
        input.handle(InputEvent::ControllerButton { instance_id: 7, button: 0, pressed: true }, WINDOW);
        drain(&queue);
        input.release();
        let events = drain(&queue);
        assert!(!input.is_captured());
        assert!(events.contains(&CapturedInput::Key { virtual_key: 0x57, modifiers: 0, pressed: false }));
        assert!(events.iter().any(|e| matches!(e, CapturedInput::Gamepad { buttons: 0, .. })), "{events:?}");
    }

    #[test]
    fn pointer_mode_follows_the_game_cursor() {
        let (mut input, queue, cursor) = capture(true);
        input.handle(InputEvent::MouseMotion { x: 640, y: 360, xrel: 3, yrel: -2 }, WINDOW);
        assert_eq!(
            drain(&queue),
            vec![CapturedInput::MouseAbsolute { x: 960, y: 540, width: 1920, height: 1080 }]
        );
        cursor.apply(&[0, 0]);
        assert_eq!(input.pointer(), Pointer::Relative);
        input.handle(InputEvent::MouseMotion { x: 640, y: 360, xrel: 3, yrel: -2 }, WINDOW);
        assert_eq!(drain(&queue), vec![CapturedInput::MouseMove { delta_x: 3, delta_y: -2 }]);
    }

    #[test]
    fn absolute_positions_are_relative_to_the_letterboxed_picture() {
        let (mut input, queue, _) = capture(true);
        input.handle(InputEvent::MouseMotion { x: 500, y: 0, xrel: 0, yrel: 0 }, (1000, 1000));
        assert_eq!(drain(&queue), vec![CapturedInput::MouseAbsolute { x: 960, y: 0, width: 1920, height: 1080 }]);
    }

    #[test]
    fn always_captured_input_returns_with_focus() {
        let (mut input, queue, _) = capture(true);
        input.handle(InputEvent::FocusLost, WINDOW);
        assert!(!input.is_captured());
        input.handle(InputEvent::FocusGained, WINDOW);
        assert!(input.is_captured());
        drain(&queue);
        input.handle(key(26, 0, true), WINDOW);
        assert!(!drain(&queue).is_empty());
    }

    #[test]
    fn hidden_cursor_gets_positions_when_relative_mode_is_unavailable() {
        let (mut input, queue, cursor) = capture(true);
        input.set_relative_unavailable();
        cursor.apply(&[0, 0]);
        assert_eq!(input.pointer(), Pointer::Relative);
        input.handle(InputEvent::MouseMotion { x: 0, y: 0, xrel: -5, yrel: -5 }, WINDOW);
        assert_eq!(drain(&queue), vec![CapturedInput::MouseAbsolute { x: 0, y: 0, width: 1920, height: 1080 }]);
    }

    #[test]
    fn absolute_positions_cover_a_stream_larger_than_the_window() {
        let (mut input, queue, _) = capture(true);
        input.set_stream_size(2560, 1440);
        input.handle(InputEvent::MouseMotion { x: 1919, y: 1079, xrel: 0, yrel: 0 }, (1920, 1080));
        assert_eq!(drain(&queue), vec![CapturedInput::MouseAbsolute { x: 2558, y: 1438, width: 2560, height: 1440 }]);
        input.handle(InputEvent::MouseMotion { x: 960, y: 540, xrel: 0, yrel: 0 }, (1920, 1080));
        assert_eq!(drain(&queue), vec![CapturedInput::MouseAbsolute { x: 1280, y: 720, width: 2560, height: 1440 }]);
    }

    fn text_of(input: &CapturedInput) -> Option<&str> {
        match input {
            CapturedInput::Text(text) => Some(text.as_str()),
            _ => None,
        }
    }

    #[test]
    fn typed_text_and_editing_keys_keep_their_order() {
        let (mut input, queue, _) = capture(true);
        queue.set_text_ready(1, true);
        input.type_text("áé");
        // Still being sent: the slot stays busy while the transport holds the text.
        let in_flight = drain(&queue);
        assert_eq!(in_flight.len(), 1);
        assert_eq!(text_of(&in_flight[0]), Some("áé"));
        input.type_text("í");
        input.type_key(42); // Backspace
        input.type_text("ó");
        assert!(drain(&queue).is_empty());
        drop(in_flight);
        input.tick();
        // The key follows its text in the same queue, so it may go out at once; the next text
        // waits for the slot.
        let sent = drain(&queue);
        assert_eq!(text_of(&sent[0]), Some("í"));
        assert_eq!(sent[1..], [
            CapturedInput::Key { virtual_key: 0x08, modifiers: 0, pressed: true },
            CapturedInput::Key { virtual_key: 0x08, modifiers: 0, pressed: false },
        ]);
        drop(sent);
        input.tick();
        let sent = drain(&queue);
        assert_eq!(sent.len(), 1);
        assert_eq!(text_of(&sent[0]), Some("ó"));
    }

    #[test]
    fn letters_and_digits_go_as_key_presses_even_with_unicode_text() {
        // A verification code: one box per character, which only reads key presses.
        let (mut input, queue, _) = capture(true);
        queue.set_text_ready(1, true);
        input.type_text("a7B");
        assert_eq!(
            drain(&queue),
            vec![
                CapturedInput::Key { virtual_key: 0x41, modifiers: 0, pressed: true },
                CapturedInput::Key { virtual_key: 0x41, modifiers: 0, pressed: false },
                CapturedInput::Key { virtual_key: 0x37, modifiers: 0, pressed: true },
                CapturedInput::Key { virtual_key: 0x37, modifiers: 0, pressed: false },
                CapturedInput::Key { virtual_key: 0xa0, modifiers: 0, pressed: true },
                CapturedInput::Key { virtual_key: 0x42, modifiers: 1, pressed: true },
                CapturedInput::Key { virtual_key: 0x42, modifiers: 1, pressed: false },
                CapturedInput::Key { virtual_key: 0xa0, modifiers: 0, pressed: false },
            ]
        );
    }

    #[test]
    fn accents_between_keys_keep_their_place() {
        let (mut input, queue, _) = capture(true);
        queue.set_text_ready(1, true);
        input.type_text("añb");
        // Keys and text share one queue, so "b" can follow "ñ" at once and still lands after it.
        let sent = drain(&queue);
        assert_eq!(sent.len(), 5);
        assert_eq!(sent[0], CapturedInput::Key { virtual_key: 0x41, modifiers: 0, pressed: true });
        assert_eq!(text_of(&sent[2]), Some("ñ"));
        assert_eq!(sent[3], CapturedInput::Key { virtual_key: 0x42, modifiers: 0, pressed: true });
    }

    #[test]
    fn without_unicode_text_characters_become_us_key_presses() {
        let (mut input, queue, _) = capture(true);
        input.type_text("A1ł");
        assert_eq!(
            drain(&queue),
            vec![
                CapturedInput::Key { virtual_key: 0xa0, modifiers: 0, pressed: true },
                CapturedInput::Key { virtual_key: 0x41, modifiers: 1, pressed: true },
                CapturedInput::Key { virtual_key: 0x41, modifiers: 1, pressed: false },
                CapturedInput::Key { virtual_key: 0xa0, modifiers: 0, pressed: false },
                CapturedInput::Key { virtual_key: 0x31, modifiers: 0, pressed: true },
                CapturedInput::Key { virtual_key: 0x31, modifiers: 0, pressed: false },
            ]
        );
    }

    #[test]
    fn wheel_uses_windows_detents() {
        let (mut input, queue, _) = capture(true);
        input.handle(InputEvent::MouseWheel { x: 0, y: -1, flipped: false }, WINDOW);
        assert_eq!(drain(&queue), vec![CapturedInput::MouseWheel { delta_x: 0, delta_y: -120 }]);
    }
}
