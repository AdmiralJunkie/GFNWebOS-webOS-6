//! Who is playing: the accounts saved on this TV, side by side, opened from the header's person
//! button. Choosing another account loads its library; the account in use stays in use the next
//! time the app starts.

use super::*;

const TITLE_Y: f32 = 200.0;
const AVATAR_Y: f32 = 340.0;
const AVATAR: f32 = 220.0;
/// Each account's column, wider than its picture for the e-mail address under it.
const COLUMN: f32 = 380.0;
const RADIUS: f32 = 28.0;
const SIGN_OUT_Y: f32 = 820.0;
/// A page of its own over the library.
const VEIL: Rgba = BACKGROUND;
/// Avatar colours, picked by account so that each keeps its own.
const COLOURS: [Rgba; 6] = [
    [59, 130, 246, 255],
    [139, 92, 246, 255],
    [234, 88, 12, 255],
    [13, 148, 136, 255],
    [219, 39, 119, 255],
    [202, 138, 4, 255],
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    /// An account, or the add button after them.
    Tile(usize),
    SignOut,
}

pub(super) struct Profiles {
    focus: Spot,
}

/// One column of the picker.
struct Tile {
    name: String,
    provider: String,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Kind {
    Active,
    Other(String),
    Add,
}

/// What a tile's picture shows: the account name's first letter or digit.
fn initial(name: &str) -> String {
    name.chars().find(|c| c.is_alphanumeric()).map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

/// An e-mail address on two lines, the name and then "@domain", when it does not fit on one.
fn name_lines(name: &str, fits: impl Fn(&str) -> bool) -> (String, Option<String>) {
    match name.find('@') {
        Some(at) if at > 0 && !fits(name) => (name[..at].to_owned(), Some(name[at..].to_owned())),
        _ => (name.to_owned(), None),
    }
}

/// The same colour for an account every time (FNV-1a of its id).
fn colour(user_id: &str) -> Rgba {
    let hash = user_id.bytes().fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
    COLOURS[hash as usize % COLOURS.len()]
}

impl App {
    pub(super) fn open_profiles(&mut self) {
        self.profiles = Some(Profiles { focus: Spot::Tile(0) });
        self.dirty = true;
    }

    /// The account in use first, then the others, then the add button.
    fn profile_tiles(&self) -> Vec<Tile> {
        let active = Tile {
            name: if self.user.is_empty() { tr!("Your account", "Tu cuenta").to_owned() } else { self.user.clone() },
            provider: self.provider.clone(),
            kind: Kind::Active,
        };
        let others = self.others.iter().map(|account| Tile {
            name: account.name.clone(),
            provider: account.provider.clone(),
            kind: Kind::Other(account.user_id.clone()),
        });
        let add = Tile { name: tr!("Add account", "Agregar cuenta").to_owned(), provider: String::new(), kind: Kind::Add };
        std::iter::once(active).chain(others).chain(std::iter::once(add)).collect()
    }

    /// Each tile's picture, then the sign-out button. Many accounts make the columns narrower.
    fn profiles_layout(&self, tiles: usize) -> (Vec<Rect>, Rect, f32) {
        let column = COLUMN.min((CANVAS_W - 2.0 * MARGIN) / tiles.max(1) as f32);
        let side = AVATAR.min(column - 40.0);
        let left = (CANVAS_W - column * tiles as f32) / 2.0;
        let avatars = (0..tiles).map(|i| Rect::new(left + column * i as f32 + (column - side) / 2.0, AVATAR_Y, side, side)).collect();
        let label = tr!("Sign out of the account in use", "Cerrar sesión en la cuenta en uso");
        let w = self.painter.text_width(label, 28.0, true) + 96.0;
        (avatars, Rect::new((CANVAS_W - w) / 2.0, SIGN_OUT_Y, w, 64.0), column)
    }

    pub(super) fn profiles_nav(&mut self, nav: Nav) {
        let tiles = self.profile_tiles();
        let Some(profiles) = &mut self.profiles else { return };
        self.dirty = true;
        match (nav, profiles.focus) {
            (Nav::Left, Spot::Tile(i)) => profiles.focus = Spot::Tile(i.saturating_sub(1)),
            (Nav::Right, Spot::Tile(i)) => profiles.focus = Spot::Tile((i + 1).min(tiles.len() - 1)),
            (Nav::Down, Spot::Tile(_)) => profiles.focus = Spot::SignOut,
            (Nav::Up, Spot::SignOut) => profiles.focus = Spot::Tile(0),
            (Nav::Select, spot) => self.choose_profile(spot, &tiles),
            (Nav::Back, _) => {
                self.profiles = None;
                // Back to the question it was opened from, if the library did not load.
                self.show_library_failure();
            }
            _ => {}
        }
    }

    fn choose_profile(&mut self, spot: Spot, tiles: &[Tile]) {
        let action = match spot {
            Spot::SignOut => Action::AskSignOut,
            Spot::Tile(i) => match tiles.get(i).map(|tile| &tile.kind) {
                Some(Kind::Other(user_id)) => Action::SwitchAccount(user_id.clone()),
                Some(Kind::Add) => Action::AddAccount,
                Some(Kind::Active) | None => {
                    self.profiles = None;
                    if self.library_failure.is_some() {
                        self.act(Action::RetryLibrary);
                    }
                    return;
                }
            },
        };
        // The sign-out question opens over the picker, which Cancel goes back to.
        self.act(action);
    }

    /// Where the pointer is, if on something that takes focus.
    fn profile_spot(&self) -> Option<Spot> {
        let (x, y) = self.mouse;
        let tiles = self.profile_tiles().len();
        let (avatars, sign_out, column) = self.profiles_layout(tiles);
        if sign_out.contains(x, y) {
            return Some(Spot::SignOut);
        }
        // The name under a picture belongs to it too.
        avatars.iter().position(|a| Rect::new(a.x - (column - a.w) / 2.0, a.y, column, a.h + 140.0).contains(x, y)).map(Spot::Tile)
    }

    pub(super) fn profiles_hover(&mut self) {
        let spot = self.profile_spot();
        if let (Some(spot), Some(profiles)) = (spot, &mut self.profiles) {
            if profiles.focus != spot {
                profiles.focus = spot;
                self.dirty = true;
            }
        }
    }

    pub(super) fn profiles_click(&mut self) {
        if let Some(spot) = self.profile_spot() {
            let tiles = self.profile_tiles();
            self.choose_profile(spot, &tiles);
        }
    }

    pub(super) fn draw_profiles(&mut self, window: &mut Window) {
        let Some(focus) = self.profiles.as_ref().map(|profiles| profiles.focus) else { return };
        let tiles = self.profile_tiles();
        let (avatars, sign_out, column) = self.profiles_layout(tiles.len());
        let active_id = self.scope["userId"].as_str().unwrap_or_default().to_owned();
        let p = &mut self.painter;
        p.fill(window, Rect::new(-CANVAS_W, -CANVAS_H, CANVAS_W * 3.0, CANVAS_H * 3.0), VEIL);
        p.text(window, tr!("Who's playing?", "¿Quién va a jugar?"), CANVAS_W / 2.0, TITLE_Y, 64.0, TEXT, true, Align::Center);
        for (i, (tile, avatar)) in tiles.iter().zip(&avatars).enumerate() {
            let focused = focus == Spot::Tile(i);
            if focused {
                p.halo(window, *avatar, RADIUS, 6.0, ACCENT);
            }
            match &tile.kind {
                Kind::Add => {
                    p.round_rect(window, *avatar, RADIUS, if focused { BUTTON } else { PANEL });
                    let (cx, cy, arm, bar) = (avatar.x + avatar.w / 2.0, avatar.y + avatar.h / 2.0, avatar.w * 0.2, 12.0);
                    let color = if focused { TEXT } else { DIM };
                    p.round_rect(window, Rect::new(cx - arm, cy - bar / 2.0, 2.0 * arm, bar), bar / 2.0, color);
                    p.round_rect(window, Rect::new(cx - bar / 2.0, cy - arm, bar, 2.0 * arm), bar / 2.0, color);
                }
                kind => {
                    let id = match kind {
                        Kind::Other(user_id) => user_id.as_str(),
                        _ => active_id.as_str(),
                    };
                    p.round_rect(window, *avatar, RADIUS, colour(id));
                    let size = avatar.h * 0.5;
                    let top = avatar.y + (avatar.h - size * 1.15) / 2.0;
                    p.text(window, &initial(&tile.name), avatar.x + avatar.w / 2.0, top, size, TEXT, true, Align::Center);
                }
            }
            let cx = avatar.x + avatar.w / 2.0;
            let mut y = avatar.y + avatar.h + 28.0;
            let width = column - 24.0;
            let (name, domain) = name_lines(&tile.name, |text| p.text_width(text, 26.0, true) <= width);
            let name = p.fit(&name, 26.0, true, width);
            p.text(window, &name, cx, y, 26.0, if focused { TEXT } else { [196, 199, 206, 255] }, true, Align::Center);
            y += 38.0;
            if let Some(domain) = domain {
                p.text(window, &p.fit(&domain, 24.0, false, width), cx, y, 24.0, if focused { TEXT } else { [196, 199, 206, 255] }, false, Align::Center);
                y += 38.0;
            }
            if !tile.provider.is_empty() {
                p.text(window, &p.fit(&tile.provider, 24.0, false, width), cx, y, 24.0, DIM, false, Align::Center);
                y += 38.0;
            }
            if tile.kind == Kind::Active {
                p.text(window, tr!("In use", "En uso"), cx, y, 22.0, ACCENT, true, Align::Center);
            }
        }
        let focused = focus == Spot::SignOut;
        p.round_rect(window, sign_out, 32.0, if focused { ACCENT } else { BUTTON });
        let label = tr!("Sign out of the account in use", "Cerrar sesión en la cuenta en uso");
        p.text(window, label, sign_out.x + sign_out.w / 2.0, sign_out.y + 16.0, 28.0, if focused { ON_ACCENT } else { TEXT }, true, Align::Center);
        let hint = tr!("Left/Right  Move     OK  Choose     Back  Close", "Izquierda/Derecha  Mover     OK  Elegir     Atrás  Cerrar");
        super::footer(p, window, hint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_shows_its_first_letter_and_keeps_its_colour() {
        assert_eq!(initial("juan@example.com"), "J");
        assert_eq!(initial("  9lives"), "9");
        assert_eq!(initial("ñandú"), "Ñ");
        assert_eq!(initial(""), "?");
        assert_eq!(colour("user-1"), colour("user-1"));
        let distinct: HashSet<Rgba> = (0..40).map(|i| colour(&format!("user-{i}"))).collect();
        assert!(distinct.len() > 3, "{distinct:?}");
    }

    #[test]
    fn a_long_address_breaks_before_the_at_sign() {
        let long = |text: &str| text.len() <= 12;
        assert_eq!(name_lines("ana@ex.co", long), ("ana@ex.co".to_owned(), None));
        assert_eq!(name_lines("juan.perdomo@gmail.com", long), ("juan.perdomo".to_owned(), Some("@gmail.com".to_owned())));
        assert_eq!(name_lines("Player Two of Many", long), ("Player Two of Many".to_owned(), None));
    }
}
