//! The button hints at the foot of a screen, drawn for what is in the user's hands: a controller's
//! own buttons (A and B, or cross and circle), or a remote's keys. Many remotes, including newer
//! Magic Remotes and generic ones, have no colour keys, so a colour is only named once one has been
//! pressed.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use gfn_sdl::Window;

use crate::gfx::{Align, Icon, Painter, Rect, Rgba};
use crate::lang::tr;

/// Whose buttons the hints show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyphs {
    Remote,
    Xbox,
    PlayStation,
}

impl Glyphs {
    /// From a controller's layout in `gfn-input` (`xbox`, `sony`, `sony-generic`).
    pub fn of_layout(layout: &str) -> Self {
        if layout.starts_with("sony") { Self::PlayStation } else { Self::Xbox }
    }

    /// From the setting: `auto` follows what was used last.
    pub fn chosen(setting: &str, last: Self) -> Self {
        match setting {
            "xbox" => Self::Xbox,
            "playstation" => Self::PlayStation,
            "remote" => Self::Remote,
            _ => last,
        }
    }
}

/// The setting's choices: stored value, then its English and Spanish names.
pub const CHOICES: [(&str, &str, &str); 4] = [
    ("auto", "Automatic", "Automático"),
    ("xbox", "Xbox", "Xbox"),
    ("playstation", "PlayStation", "PlayStation"),
    ("remote", "Remote", "Control remoto"),
];

/// What a hint's button does, whatever it is called on the device in hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    /// OK on a remote, A or cross on a controller.
    Ok,
    /// Back, B or circle.
    Back,
    /// Green, X or square: plays the game in focus.
    Play,
    /// LB and RB, L1 and R1: a page at a time. Remotes have none.
    Pages,
    LeftRight,
    UpDown,
    Up,
    Down,
    /// No button: the label alone.
    None,
}

/// A screen's hints: each button and what it does there.
pub type Hints = &'static [(Key, &'static str)];

static GLYPHS: AtomicU8 = AtomicU8::new(0);
static COLOUR_KEYS: AtomicBool = AtomicBool::new(false);

pub fn set(glyphs: Glyphs) {
    GLYPHS.store(glyphs as u8, Ordering::Relaxed);
}

pub fn current() -> Glyphs {
    match GLYPHS.load(Ordering::Relaxed) {
        1 => Glyphs::Xbox,
        2 => Glyphs::PlayStation,
        _ => Glyphs::Remote,
    }
}

/// A colour key arrived: this remote has them, so hints may name them.
pub fn colour_keys_seen() {
    COLOUR_KEYS.store(true, Ordering::Relaxed);
}

pub fn colour_keys() -> bool {
    COLOUR_KEYS.load(Ordering::Relaxed)
}

/// How one button is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Glyph {
    /// A remote's key, by its name.
    Name(&'static str),
    /// A round face button with its letter.
    Letter(&'static str, Rgba),
    /// A round face button with its shape.
    Shape(Icon, Rgba),
    /// Shoulder buttons, by their names.
    Shoulders(&'static str),
    /// Arrows, the same on every device.
    Arrows(&'static str),
}

const A_GREEN: Rgba = [96, 176, 64, 255];
const B_RED: Rgba = [214, 64, 58, 255];
const X_BLUE: Rgba = [56, 120, 214, 255];
const CROSS_BLUE: Rgba = [124, 168, 228, 255];
const CIRCLE_RED: Rgba = [232, 104, 96, 255];
const SQUARE_PINK: Rgba = [222, 146, 204, 255];

/// How `key` is drawn with `glyphs`; `None` when that device has no such button and the hint is
/// left out.
fn glyph(key: Key, glyphs: Glyphs, colour_keys: bool) -> Option<Glyph> {
    use Glyphs::{PlayStation, Remote, Xbox};
    Some(match (key, glyphs) {
        (Key::None, _) => return None,
        (Key::LeftRight, _) => Glyph::Arrows("←  →"),
        (Key::UpDown, _) => Glyph::Arrows("↑  ↓"),
        (Key::Up, _) => Glyph::Arrows("↑"),
        (Key::Down, _) => Glyph::Arrows("↓"),
        (Key::Ok, Remote) => Glyph::Name("OK"),
        (Key::Back, Remote) => Glyph::Name(tr!("Back", "Atrás")),
        (Key::Play, Remote) if colour_keys => Glyph::Name(tr!("Green", "Verde")),
        (Key::Play | Key::Pages, Remote) => return None,
        (Key::Ok, Xbox) => Glyph::Letter("A", A_GREEN),
        (Key::Back, Xbox) => Glyph::Letter("B", B_RED),
        (Key::Play, Xbox) => Glyph::Letter("X", X_BLUE),
        (Key::Pages, Xbox) => Glyph::Shoulders("LB  RB"),
        (Key::Ok, PlayStation) => Glyph::Shape(Icon::Cross, CROSS_BLUE),
        (Key::Back, PlayStation) => Glyph::Shape(Icon::Circle, CIRCLE_RED),
        (Key::Play, PlayStation) => Glyph::Shape(Icon::Square, SQUARE_PINK),
        (Key::Pages, PlayStation) => Glyph::Shoulders("L1  R1"),
    })
}

/// What is drawn for `hints`: each kept hint's glyph and label. A hint whose button the device
/// lacks is left out, unless it has no button at all.
fn shown(hints: Hints, glyphs: Glyphs, colour_keys: bool) -> Vec<(Option<Glyph>, &'static str)> {
    hints
        .iter()
        .filter_map(|&(key, label)| match glyph(key, glyphs, colour_keys) {
            Some(glyph) => Some((Some(glyph), label)),
            None if key == Key::None => Some((None, label)),
            None => None,
        })
        .collect()
}

const GAP_IN: f32 = 0.45;
const GAP_BETWEEN: f32 = 1.6;

/// Draws `hints` on one line ending at `right`, text `size` units tall from `y` down.
pub fn draw(p: &mut Painter, window: &mut Window, hints: Hints, right: f32, y: f32, size: f32, color: Rgba) {
    let mut x = right;
    for (glyph, label) in shown(hints, current(), colour_keys()).into_iter().rev() {
        p.text(window, label, x, y, size, color, false, Align::Right);
        x -= p.text_width(label, size, false);
        if let Some(glyph) = glyph {
            x -= size * GAP_IN;
            x -= draw_glyph(p, window, glyph, x, y, size, color);
        }
        x -= size * GAP_BETWEEN;
    }
}

/// Draws `glyph` ending at `right`; returns its width.
fn draw_glyph(p: &mut Painter, window: &mut Window, glyph: Glyph, right: f32, y: f32, size: f32, color: Rgba) -> f32 {
    // The text's line box is about 1.2 sizes tall; glyphs are centred on it.
    let middle = y + size * 0.6;
    let disc = size * 1.25;
    match glyph {
        Glyph::Name(name) | Glyph::Arrows(name) => {
            p.text(window, name, right, y, size, TEXT_STRONG, true, Align::Right);
            p.text_width(name, size, true)
        }
        Glyph::Letter(letter, fill) => {
            let r = Rect::new(right - disc, middle - disc / 2.0, disc, disc);
            p.round_rect(window, r, disc / 2.0, fill);
            let letter_size = size * 0.8;
            p.text(window, letter, r.x + disc / 2.0, middle - letter_size * 0.6, letter_size, ON_BUTTON, true, Align::Center);
            disc
        }
        Glyph::Shape(icon, tint) => {
            let r = Rect::new(right - disc, middle - disc / 2.0, disc, disc);
            p.round_rect(window, r, disc / 2.0, FACE);
            p.icon(window, icon, r.x + disc / 2.0, middle, disc * 0.64, tint);
            disc
        }
        Glyph::Shoulders(names) => {
            let small = size * 0.72;
            let w = p.text_width(names, small, true) + size;
            let r = Rect::new(right - w, middle - disc * 0.42, w, disc * 0.84);
            p.round_rect(window, r, disc * 0.3, FACE);
            p.text(window, names, r.x + w / 2.0, middle - small * 0.6, small, color, true, Align::Center);
            w
        }
    }
}

/// A key's name or arrows: brighter than the labels.
const TEXT_STRONG: Rgba = [236, 238, 244, 255];
/// A letter on a coloured face button.
const ON_BUTTON: Rgba = [255, 255, 255, 255];
/// A dark face button, for shapes and shoulders.
const FACE: Rgba = [58, 62, 74, 255];

#[cfg(test)]
mod tests {
    use super::*;

    const GRID: Hints = &[(Key::Ok, "Details"), (Key::Play, "Play"), (Key::Pages, "Page"), (Key::Back, "Exit")];

    fn names(hints: Hints, glyphs: Glyphs, colour_keys: bool) -> Vec<&'static str> {
        shown(hints, glyphs, colour_keys).into_iter().map(|(_, label)| label).collect()
    }

    #[test]
    fn a_remote_without_colour_keys_is_not_told_to_press_green() {
        assert_eq!(names(GRID, Glyphs::Remote, false), ["Details", "Exit"]);
        assert_eq!(names(GRID, Glyphs::Remote, true), ["Details", "Play", "Exit"]);
    }

    #[test]
    fn controllers_show_their_own_buttons() {
        assert_eq!(names(GRID, Glyphs::Xbox, false), ["Details", "Play", "Page", "Exit"]);
        let xbox: Vec<_> = shown(GRID, Glyphs::Xbox, false).into_iter().map(|(glyph, _)| glyph).collect();
        assert_eq!(xbox[0], Some(Glyph::Letter("A", A_GREEN)));
        assert_eq!(xbox[1], Some(Glyph::Letter("X", X_BLUE)));
        let ps: Vec<_> = shown(GRID, Glyphs::PlayStation, false).into_iter().map(|(glyph, _)| glyph).collect();
        assert_eq!(ps[0], Some(Glyph::Shape(Icon::Cross, CROSS_BLUE)));
        assert_eq!(ps[3], Some(Glyph::Shape(Icon::Circle, CIRCLE_RED)));
    }

    #[test]
    fn a_label_without_a_button_stays() {
        let typing: Hints = &[(Key::None, "Type to search"), (Key::Back, "Done")];
        assert_eq!(names(typing, Glyphs::Xbox, false), ["Type to search", "Done"]);
    }

    #[test]
    fn the_setting_picks_or_follows() {
        assert_eq!(Glyphs::chosen("auto", Glyphs::PlayStation), Glyphs::PlayStation);
        assert_eq!(Glyphs::chosen("xbox", Glyphs::PlayStation), Glyphs::Xbox);
        assert_eq!(Glyphs::chosen("remote", Glyphs::Xbox), Glyphs::Remote);
        assert_eq!(Glyphs::of_layout("sony-generic"), Glyphs::PlayStation);
        assert_eq!(Glyphs::of_layout("xbox"), Glyphs::Xbox);
    }
}
