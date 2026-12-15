//! The update window: the notes of the releases newer than this build, and a button that installs
//! the newest one. Where the TV doesn't allow that, it shows a QR code to the release page and how to
//! install it by hand. It opens by itself once after the app starts, and from the header's update button.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::detail::{date_parts, month_name};
use super::*;
use crate::install::Progress;
use crate::release::{self, Line, Package, Release};

const BOX: Rect = Rect { x: 240.0, y: 110.0, w: 1440.0, h: 860.0 };
const PAD: f32 = 56.0;
const QR_SIDE: f32 = 300.0;
const NOTES_TOP: f32 = BOX.y + PAD + 150.0;
const NOTES_BOTTOM: f32 = BUTTON_Y - 32.0;
const SIZE: f32 = 28.0;
const LINE_H: f32 = SIZE * 1.4;
const BULLET_INDENT: f32 = 36.0;
/// Lines moved by one press: a line at a time is slow going on a remote.
const STEP: usize = 3;
const BUTTON_Y: f32 = BOX.y + BOX.h - PAD - 68.0;
/// "Later" is asked again after this long; the header's button stays meanwhile.
const LATER_SECS: u64 = 24 * 60 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// The app can install the newest release.
    Offer,
    Downloading(u8),
    Installing,
    /// It has to be installed by hand; with why, if the app tried.
    Manual(Option<String>),
}

pub(super) struct Notes {
    /// The first line shown.
    first: usize,
    stage: Stage,
    focus: usize,
    qr: Option<(u32, Vec<u8>)>,
    texture: Option<Texture>,
}

impl Notes {
    fn busy(&self) -> bool {
        matches!(self.stage, Stage::Downloading(_) | Stage::Installing)
    }

    /// The QR code takes a column from the notes.
    fn width(&self) -> f32 {
        let all = BOX.w - 2.0 * PAD - 40.0;
        if matches!(self.stage, Stage::Manual(_)) { all - QR_SIDE - 24.0 } else { all }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Choice {
    Install,
    Later,
    Close,
}

impl Choice {
    fn label(self) -> &'static str {
        match self {
            Self::Install => tr!("Update now", "Actualizar ahora"),
            Self::Later => tr!("Later", "Más tarde"),
            Self::Close => tr!("Close", "Cerrar"),
        }
    }
}

/// One drawn line of the notes.
struct Row {
    text: String,
    indent: f32,
    bold: bool,
    color: Rgba,
    bullet: bool,
}

/// "17 Oct 2026" from an ISO 8601 date.
pub(super) fn day_text(iso: &str) -> Option<String> {
    let (year, month, day) = date_parts(iso)?;
    Some(format!("{day} {} {year}", month_name(month)))
}

/// "Version 0.1.0 · fc8dd23 · 17 Oct 2026", leaving out what the build does not know.
pub(super) fn version_text() -> String {
    let date = day_text(release::COMMIT_DATE);
    let parts = [Some(trf!("Version {}", "Versión {}", release::VERSION)), Some(release::COMMIT.to_owned()).filter(|c| !c.is_empty()), date];
    parts.into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

impl App {
    pub(super) fn found_releases(&mut self, newer: Vec<Release>, installable: bool) {
        if self.notes.as_ref().is_some_and(Notes::busy) {
            return;
        }
        self.library.set_update(!newer.is_empty());
        if newer.is_empty() {
            self.notes = None;
        }
        self.releases = newer;
        self.installable = installable;
        self.offer_update();
    }

    /// Opens the window by itself, once, when nothing else is going on in the library.
    pub(super) fn offer_update(&mut self) {
        let Some(newest) = self.releases.first().filter(|_| !self.offered) else { return };
        let free = matches!(self.screen, Screen::Library)
            && self.library.detail.is_none()
            && self.menu.is_none()
            && self.profiles.is_none()
            && self.notes.is_none()
            && self.keyboard.is_none()
            && !self.quitting;
        if !free {
            return;
        }
        self.offered = true;
        let put_off = std::fs::read(self.later_path()).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if put_off.is_some_and(|stored| put_off_still(&stored, &newest.version, now())) {
            return;
        }
        self.open_notes();
    }

    fn later_path(&self) -> PathBuf {
        self.settings_path.with_file_name("update-later.json")
    }

    pub(super) fn open_notes(&mut self) {
        let Some(newest) = self.releases.first() else { return };
        let url = if newest.url.is_empty() { release::releases_page() } else { newest.url.clone() };
        let stage = if self.installable { Stage::Offer } else { Stage::Manual(None) };
        self.notes = Some(Notes { first: 0, stage, focus: 0, qr: crate::qr::pixels(&url), texture: None });
        self.dirty = true;
    }

    pub(super) fn install_progress(&mut self, progress: Progress) {
        let Some(notes) = &mut self.notes else { return };
        notes.focus = 0;
        notes.stage = match progress {
            Progress::Downloading(percent) => Stage::Downloading(percent),
            Progress::Installing => Stage::Installing,
            Progress::Failed(error) => {
                notes.first = 0;
                Stage::Manual(Some(error))
            }
            Progress::Done => {
                self.request_quit();
                return;
            }
        };
        self.dirty = true;
    }

    fn notes_buttons(&self) -> Vec<(Choice, Rect)> {
        let Some(notes) = &self.notes else { return Vec::new() };
        let choices: &[Choice] = match notes.stage {
            Stage::Offer => &[Choice::Install, Choice::Later],
            Stage::Manual(None) => &[Choice::Later],
            Stage::Manual(Some(_)) => &[Choice::Close],
            Stage::Downloading(_) | Stage::Installing => &[],
        };
        let mut x = BOX.x + PAD;
        let button = |&choice: &Choice| {
            let w = (self.painter.text_width(choice.label(), 30.0, true) + 96.0).max(240.0);
            let rect = Rect::new(x, BUTTON_Y, w, 68.0);
            x += w + 24.0;
            (choice, rect)
        };
        choices.iter().map(button).collect()
    }

    pub(super) fn notes_nav(&mut self, nav: Nav) {
        let last = self.notes_rows().len().saturating_sub(visible_rows());
        let buttons = self.notes_buttons();
        let Some(notes) = &mut self.notes else { return };
        match nav {
            Nav::Up => notes.first = notes.first.saturating_sub(STEP),
            Nav::Down => notes.first = (notes.first + STEP).min(last),
            Nav::Left => notes.focus = notes.focus.saturating_sub(1),
            Nav::Right => notes.focus = (notes.focus + 1).min(buttons.len().saturating_sub(1)),
            Nav::Select => {
                if let Some(&(choice, _)) = buttons.get(notes.focus) {
                    self.notes_choose(choice);
                }
            }
            Nav::Back => {
                if let Some(&(choice, _)) = buttons.last() {
                    self.notes_choose(choice);
                }
            }
        }
        self.dirty = true;
    }

    fn notes_choose(&mut self, choice: Choice) {
        let Some(newest) = self.releases.first() else { return };
        match choice {
            Choice::Install => {
                install::start(newest, self.updates.clone());
                self.install_progress(Progress::Downloading(0));
            }
            Choice::Later => {
                let stored = serde_json::json!({"version": newest.version, "until": now() + LATER_SECS});
                if let Err(error) = std::fs::write(self.later_path(), stored.to_string()) {
                    eprintln!("update-later.json: {error}");
                }
                self.notes = None;
            }
            Choice::Close => self.notes = None,
        }
        self.dirty = true;
    }

    fn notes_button_under_mouse(&self) -> Option<(usize, Choice)> {
        let (x, y) = self.mouse;
        self.notes_buttons().into_iter().enumerate().find(|(_, (_, rect))| rect.contains(x, y)).map(|(i, (choice, _))| (i, choice))
    }

    pub(super) fn notes_hover(&mut self) {
        if let (Some((index, _)), Some(notes)) = (self.notes_button_under_mouse(), &mut self.notes) {
            if notes.focus != index {
                notes.focus = index;
                self.dirty = true;
            }
        }
    }

    pub(super) fn notes_click(&mut self) {
        if let Some((_, choice)) = self.notes_button_under_mouse() {
            self.notes_choose(choice);
        }
    }

    /// Every release newer than this one, newest first, wrapped to the notes column.
    fn notes_rows(&self) -> Vec<Row> {
        let p = &self.painter;
        let Some(column) = self.notes.as_ref().map(Notes::width) else { return Vec::new() };
        let mut rows = Vec::new();
        let body = [214, 216, 221, 255];
        for (index, release) in self.releases.iter().enumerate() {
            if index > 0 {
                rows.push(Row { text: String::new(), indent: 0.0, bold: false, color: body, bullet: false });
            }
            let heading = match day_text(&release.date) {
                Some(day) => trf!("Version {}  ·  {day}", "Versión {}  ·  {day}", release.version),
                None => trf!("Version {}", "Versión {}", release.version),
            };
            rows.push(Row { text: heading, indent: 0.0, bold: true, color: ACCENT, bullet: false });
            let lines = release::notes_lines(&release::notes_in(&release.notes, lang::current()));
            if lines.is_empty() {
                rows.push(Row { text: tr!("No notes for this release.", "Esta versión no tiene notas.").into(), indent: 0.0, bold: false, color: DIM, bullet: false });
            }
            for line in lines {
                let (text, indent, bold, color, bullet) = match line {
                    Line::Heading(text) => (text, 0.0, true, TEXT, false),
                    Line::Bullet(text) => (text, BULLET_INDENT, false, body, true),
                    Line::Text(text) => (text, 0.0, false, body, false),
                    Line::Gap => (String::new(), 0.0, false, body, false),
                };
                let width = column - indent;
                // A long link is one word to the wrapper; cut it rather than run past the column.
                for (i, text) in p.wrap(&text, SIZE, width).into_iter().enumerate() {
                    let text = p.fit(&text, SIZE, bold, width);
                    rows.push(Row { text, indent, bold, color, bullet: bullet && i == 0 });
                }
            }
        }
        rows
    }

    pub(super) fn draw_notes(&mut self, window: &mut Window) {
        if self.notes.is_none() {
            return;
        }
        let rows = self.notes_rows();
        let Some(newest) = self.releases.first() else { return };
        let title = trf!("Version {} is available", "La versión {} está disponible", newest.version);
        let buttons = self.notes_buttons();
        let notes = self.notes.as_mut().expect("checked");
        let column = notes.width();
        if notes.texture.is_none() && matches!(notes.stage, Stage::Manual(_)) {
            if let Some((side, pixels)) = notes.qr.as_ref() {
                notes.texture = window.texture(*side, *side, pixels).ok();
            }
        }
        let first = notes.first.min(rows.len().saturating_sub(visible_rows()));
        let p = &mut self.painter;
        p.fill(window, Rect::new(-CANVAS_W, -CANVAS_H, CANVAS_W * 3.0, CANVAS_H * 3.0), SCRIM);
        p.round_rect(window, BOX, 24.0, super::PANEL);
        let (x, y) = (BOX.x + PAD, BOX.y + PAD);
        p.text(window, &title, x, y, 44.0, TEXT, true, Align::Left);
        let (about, color) = match &notes.stage {
            Stage::Manual(Some(error)) => (trf!("It wasn't installed: {error}", "No se instaló: {error}"), WARN),
            Stage::Manual(None) => (
                trf!(
                    "You have {}. This TV doesn't let the app install updates: scan the code, download the new .ipk and install it over this app, without removing it. Your accounts and settings stay.",
                    "Tienes la {}. Esta TV no deja que la app instale actualizaciones: escanea el código, descarga el nuevo .ipk e instálalo encima de esta app, sin borrarla. Conservas tus cuentas y ajustes.",
                    release::VERSION
                ),
                DIM,
            ),
            _ => (
                trf!(
                    "You have {}. The app closes to update and opens again by itself; your accounts and settings stay.",
                    "Tienes la {}. La app se cierra, se actualiza y se abre sola; conservas tus cuentas y ajustes.",
                    release::VERSION
                ),
                DIM,
            ),
        };
        for (line, text) in p.wrap(&about, 26.0, BOX.w - 2.0 * PAD).iter().take(2).enumerate() {
            p.text(window, text, x, y + 62.0 + line as f32 * 34.0, 26.0, color, false, Align::Left);
        }

        let clip = p.area(Rect::new(x, NOTES_TOP, column, NOTES_BOTTOM - NOTES_TOP));
        window.clip(Some(clip));
        for (slot, row) in rows.iter().skip(first).take(visible_rows()).enumerate() {
            let row_y = NOTES_TOP + slot as f32 * LINE_H;
            if row.bullet {
                p.text(window, "•", x + 8.0, row_y, SIZE, DIM, false, Align::Left);
            }
            p.text(window, &row.text, x + row.indent, row_y, SIZE, row.color, row.bold, Align::Left);
        }
        window.clip(None);
        if rows.len() > visible_rows() {
            let track = Rect::new(x + column + 24.0, NOTES_TOP, 6.0, NOTES_BOTTOM - NOTES_TOP);
            let shown = visible_rows() as f32 / rows.len() as f32;
            let at = first as f32 / rows.len() as f32;
            p.round_rect(window, track, 3.0, BUTTON);
            p.round_rect(window, Rect::new(track.x, track.y + at * track.h, track.w, (shown * track.h).max(24.0)), 3.0, DIM);
        }

        if matches!(notes.stage, Stage::Manual(_)) {
            let qr = Rect::new(BOX.x + BOX.w - PAD - QR_SIDE, NOTES_TOP, QR_SIDE, QR_SIDE);
            p.round_rect(window, qr.inset(-12.0), 16.0, [255, 255, 255, 255]);
            if let Some(texture) = notes.texture.as_ref() {
                p.image(window, texture, qr, 255);
            }
            let caption = Rect::new(qr.x - 20.0, qr.y + qr.h + 36.0, qr.w + 40.0, 200.0);
            p.paragraph(window, tr!("Scan for the release page and its download", "Escanea para ver la página de la versión y descargarla"), caption, 24.0, DIM, Align::Center);
        }

        for (i, (choice, rect)) in buttons.iter().enumerate() {
            let focused = i == notes.focus;
            p.round_rect(window, *rect, 14.0, if focused { ACCENT } else { BUTTON });
            p.text(window, choice.label(), rect.x + rect.w / 2.0, rect.y + 15.0, 30.0, if focused { ON_ACCENT } else { TEXT }, true, Align::Center);
        }
        let (status, done) = match notes.stage {
            Stage::Downloading(percent) => (trf!("Downloading  {percent} %", "Descargando  {percent} %"), f32::from(percent) / 100.0),
            Stage::Installing => (tr!("Installing. The app will close and open again.", "Instalando. La app se cerrará y se volverá a abrir.").to_owned(), 1.0),
            Stage::Offer | Stage::Manual(_) => {
                let scrolls = rows.len() > visible_rows();
                let hint = match (scrolls, buttons.len() > 1) {
                    (true, true) => tr!("Up/Down  Scroll     Left/Right  Move     OK  Choose", "Arriba/Abajo  Desplazar     Izq./Der.  Mover     OK  Elegir"),
                    (true, false) => tr!("Up/Down  Scroll", "Arriba/Abajo  Desplazar"),
                    (false, true) => tr!("Left/Right  Move     OK  Choose", "Izq./Der.  Mover     OK  Elegir"),
                    (false, false) => "",
                };
                p.text(window, hint, BOX.x + BOX.w - PAD, BUTTON_Y + 20.0, 26.0, DIM, false, Align::Right);
                return;
            }
        };
        p.text(window, &status, x, BUTTON_Y, 28.0, TEXT, true, Align::Left);
        let track = Rect::new(x, BUTTON_Y + 50.0, BOX.w - 2.0 * PAD, 12.0);
        p.round_rect(window, track, 6.0, BUTTON);
        p.round_rect(window, Rect::new(track.x, track.y, (done * track.w).max(12.0), track.h), 6.0, ACCENT);
    }

    /// Developer aid: two releases newer than this build, with the notes open when `open`.
    pub(super) fn preview_update(&mut self, open: bool) {
        self.preview_library(false);
        let notes = "### English\n\n\
                     #### Added\n\
                     - Update the app from the TV itself: choose **Update now** or **Later**\n\
                     - The notes of a new version in the app's language\n\
                     - Covers are downloaded at the size they are shown, so the library opens sooner and takes much less of the TV's storage\n\n\
                     #### Fixed\n\
                     - The keyboard no longer stays open after a search\n\n\
                     ### Español\n\n\
                     #### Novedades\n\
                     - Actualiza la app desde la propia TV: elige **Actualizar ahora** o **Más tarde**\n\
                     - Las notas de una versión nueva en el idioma de la app\n\
                     - Las carátulas se descargan al tamaño en que se ven: la biblioteca abre antes y ocupa mucho menos espacio en la TV\n\n\
                     #### Correcciones\n\
                     - El teclado ya no se queda abierto tras una búsqueda";
        let package = Package { url: String::new(), sha256: String::new(), size: 0 };
        self.releases = vec![
            Release { version: "1.2.0".into(), date: "2026-11-20".into(), notes: notes.into(), url: release::releases_page(), package: Some(package) },
            Release { version: "1.1.0".into(), date: "2026-11-02".into(), notes: String::new(), url: String::new(), package: None },
        ];
        self.installable = true;
        self.library.set_update(true);
        if open {
            self.open_notes();
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// Whether "Later" was chosen for this very version less than a day ago. A date further off than
/// that comes from a TV whose clock was wrong.
fn put_off_still(stored: &Value, version: &str, now: u64) -> bool {
    stored["version"] == version && stored["until"].as_u64().is_some_and(|until| now < until && until <= now + LATER_SECS)
}

fn visible_rows() -> usize {
    ((NOTES_BOTTOM - NOTES_TOP) / LINE_H).floor() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_lasts_a_day_and_only_for_that_version() {
        let stored = serde_json::json!({"version": "1.1.0", "until": 1_000_000});
        assert!(put_off_still(&stored, "1.1.0", 999_999));
        assert!(!put_off_still(&stored, "1.1.0", 1_000_000));
        assert!(!put_off_still(&stored, "1.2.0", 999_999));
        assert!(!put_off_still(&stored, "1.1.0", 10));
        assert!(!put_off_still(&Value::Null, "1.1.0", 10));
    }

    #[test]
    fn dates_read_as_day_month_year() {
        assert_eq!(day_text("2026-10-17").as_deref(), Some("17 Oct 2026"));
        assert_eq!(day_text("2026-01-05T10:00:00Z").as_deref(), Some("5 Jan 2026"));
        assert_eq!(day_text(""), None);
    }
}
