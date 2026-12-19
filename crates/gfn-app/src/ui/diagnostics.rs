//! The Diagnostics window: makes the report for the developer and shows a QR code that a phone on
//! the same network scans to download it ([`crate::diagnostics`]). Its web server lives only as
//! long as the window.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};

use super::*;
use crate::diagnostics::{self as report, Facts, Server};
use crate::release;

const BOX: Rect = Rect { x: 240.0, y: 150.0, w: 1440.0, h: 780.0 };
const PAD: f32 = 56.0;
const QR_SIDE: f32 = 380.0;

enum State {
    Preparing(Receiver<Result<Server, String>>),
    /// The server is `None` in previews.
    Ready { server: Option<Server>, url: String, qr: Option<(u32, Vec<u8>)>, downloads: usize },
    Failed(String),
}

pub(super) struct Diagnostics {
    opened: Instant,
    state: State,
    texture: Option<Texture>,
}

impl Diagnostics {
    pub(super) fn preview() -> Self {
        let url = "http://192.168.1.5:8080/k7m2xq9p".to_owned();
        let qr = crate::qr::pixels(&url);
        Self { opened: Instant::now(), state: State::Ready { server: None, url, qr, downloads: 0 }, texture: None }
    }
}

impl App {
    pub(super) fn open_diagnostics(&mut self) {
        let facts = Facts {
            version: format!("{} {} {}", release::VERSION, release::COMMIT, release::COMMIT_DATE),
            settings: self.stream_settings.to_json(),
            plan: self.plan.as_ref().map(|plan| {
                let sizes: Vec<String> = plan.sizes.iter().map(|s| format!("{}x{}@{}", s.width, s.height, s.fps)).collect();
                format!("{} ({})", plan.tier, sizes.join(" "))
            }),
            provider: self.provider.clone(),
        };
        let data_dir = self.settings_path.parent().map(Path::to_path_buf).unwrap_or_default();
        let (done, ready) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("gfn-report-make".into()).spawn(move || {
            let text = report::report(&facts, &data_dir);
            println!("diagnostics: report of {} KB", text.len() / 1024);
            let _ = done.send(Server::start(text, format!("gfnwebos-report-{}.txt", release::VERSION)));
        });
        let state = match spawned {
            Ok(_) => State::Preparing(ready),
            Err(error) => State::Failed(error.to_string()),
        };
        self.diagnostics = Some(Diagnostics { opened: Instant::now(), state, texture: None });
    }

    /// Takes up the report once it is made, and counts downloads; closes the window when its
    /// server has stopped by itself.
    pub(super) fn poll_diagnostics(&mut self) {
        let Some(diagnostics) = self.diagnostics.as_mut() else { return };
        if diagnostics.opened.elapsed() >= report::OPEN_FOR {
            self.diagnostics = None;
            self.dirty = true;
            return;
        }
        match &mut diagnostics.state {
            State::Preparing(ready) => match ready.try_recv() {
                Ok(Ok(server)) => {
                    let url = server.url.clone();
                    let qr = crate::qr::pixels(&url);
                    diagnostics.state = State::Ready { server: Some(server), url, qr, downloads: 0 };
                    self.dirty = true;
                }
                Ok(Err(error)) => {
                    eprintln!("diagnostics: {error}");
                    diagnostics.state = State::Failed(error);
                    self.dirty = true;
                }
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    diagnostics.state = State::Failed(tr!("The report couldn't be made.", "No se pudo crear el informe.").into());
                    self.dirty = true;
                }
            },
            State::Ready { server: Some(server), downloads, .. } => {
                let now = server.downloads();
                if now != *downloads {
                    *downloads = now;
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    pub(super) fn draw_diagnostics(&mut self, window: &mut Window) {
        let Some(diagnostics) = self.diagnostics.as_mut() else { return };
        if let (None, State::Ready { qr: Some((side, pixels)), .. }) = (&diagnostics.texture, &diagnostics.state) {
            diagnostics.texture = window.texture(*side, *side, pixels).ok();
        }
        let p = &mut self.painter;
        p.fill(window, Rect::new(-CANVAS_W, -CANVAS_H, CANVAS_W * 3.0, CANVAS_H * 3.0), SCRIM);
        p.round_rect(window, BOX, 24.0, PANEL);
        let (x, y) = (BOX.x + PAD, BOX.y + PAD);
        p.text(window, tr!("Diagnostics", "Diagnóstico"), x, y, 44.0, TEXT, true, Align::Left);
        let column = BOX.w - 3.0 * PAD - QR_SIDE;
        let mut at = y + 90.0;
        macro_rules! say {
            ($text:expr, $size:expr, $color:expr) => {
                at += p.paragraph(window, $text, Rect::new(x, at, column, 400.0), $size, $color, Align::Left) + 22.0
            };
        }
        match &diagnostics.state {
            State::Preparing(_) => say!(tr!("Preparing the report…", "Preparando el informe…"), 30.0, TEXT),
            State::Failed(error) => {
                say!(&trf!("The report couldn't be shared. {error}", "No se pudo compartir el informe. {error}"), 30.0, WARN);
            }
            State::Ready { url, downloads, .. } => {
                // Laid out as the sign-in screen is: numbered steps, the address in a box.
                say!(tr!("1. Connect your phone to the same Wi-Fi as the TV.", "1. Conecta tu celular al mismo Wi-Fi que la TV."), 30.0, DIM);
                let fits = p.text_width(url, 38.0, true) + 64.0 <= column;
                if fits {
                    say!(tr!("2. Scan the code, or open:", "2. Escanea el código, o abre:"), 30.0, DIM);
                    let box_w = p.text_width(url, 38.0, true) + 64.0;
                    p.round_rect(window, Rect::new(x, at - 6.0, box_w, 76.0), 14.0, BACKGROUND);
                    p.text(window, url, x + box_w / 2.0, at + 10.0, 38.0, ACCENT, true, Align::Center);
                    at += 76.0 + 26.0;
                } else {
                    say!(tr!("2. Scan the code.", "2. Escanea el código."), 30.0, DIM);
                }
                say!(tr!("3. Send the file it downloads to the developer.", "3. Envía el archivo que se descarga al desarrollador."), 30.0, DIM);
                at += 8.0;
                say!(
                    tr!(
                        "It holds the app's last three runs, your TV, its network and your settings. No e-mail addresses, passwords or Wi-Fi name.",
                        "Incluye las tres últimas ejecuciones de la app, tu TV, su red y tus ajustes. Sin correos, contraseñas ni el nombre del Wi-Fi."
                    ),
                    26.0,
                    DIM
                );
                let status = match downloads {
                    0 => tr!("Waiting for your phone", "Esperando a tu celular").to_owned(),
                    1 => tr!("Downloaded once", "Descargado una vez").to_owned(),
                    n => trf!("Downloaded {n} times", "Descargado {n} veces"),
                };
                let qr_bottom = y + 90.0 + QR_SIDE + 12.0;
                p.text(window, &status, BOX.x + BOX.w - PAD - QR_SIDE / 2.0, qr_bottom + 30.0, 28.0, if *downloads > 0 { ACCENT } else { DIM }, *downloads > 0, Align::Center);
                p.text(window, tr!("The link works only while this window is open.", "El enlace solo funciona mientras esta ventana esté abierta."), x, BOX.y + BOX.h - PAD - 10.0, 26.0, DIM, false, Align::Left);
            }
        }
        let _ = at; // each step moves it, the last one included
        let qr = Rect::new(BOX.x + BOX.w - PAD - QR_SIDE, y + 90.0, QR_SIDE, QR_SIDE);
        if matches!(diagnostics.state, State::Ready { .. }) {
            p.round_rect(window, qr.inset(-12.0), 16.0, [255, 255, 255, 255]);
            if let Some(texture) = diagnostics.texture.as_ref() {
                p.image(window, texture, qr, 255);
            }
        }
        p.text(window, tr!("OK or Back  Close", "OK o Atrás  Cerrar"), BOX.x + BOX.w - PAD, BOX.y + BOX.h - PAD - 10.0, 26.0, DIM, false, Align::Right);
    }
}
