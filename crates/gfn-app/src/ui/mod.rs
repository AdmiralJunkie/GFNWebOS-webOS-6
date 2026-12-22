//! The app's screens on the UI thread: what is shown, how remote, keyboard, controller and mouse
//! move through it, and when a frame needs drawing at all (the TV's graphics plane sits over the
//! video, so an idle stream must not repaint it).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use gfn_core_client::CoreClient;
use gfn_input::InputCapture;
use gfn_sdl::{InputEvent, Texture, Window};
use gfn_sink::MediaRuntime;
use serde_json::Value;

use crate::account::{self, Game, ProviderChoice, ProviderPrompt, Region, SavedAccount};
use crate::art;
use crate::bluetooth::{self, Command, Status};
use crate::install;
use crate::release::Release;
use crate::lang::{self, Language, tr, trf};
use crate::gfx::{Align, CANVAS_H, CANVAS_W, Icon, Painter, Rect, Rgba};
use crate::session::{self, Profile, Stats, Takeover};
use crate::settings::{self, StreamSettings};
use crate::{TV, Update, Updates};

mod detail;
mod diagnostics;
pub mod hints;
mod library;
mod profiles;
mod update;

use hints::{Hints, Key};

use diagnostics::Diagnostics;
use library::{Art, Library};
use profiles::Profiles;
use update::Notes;

const BACKGROUND: Rgba = [14, 15, 18, 255];
const PANEL: Rgba = [30, 32, 38, 255];
const TILE: Rgba = [38, 40, 48, 255];
const BUTTON: Rgba = [52, 55, 64, 255];
const TEXT: Rgba = [240, 241, 243, 255];
const DIM: Rgba = [150, 155, 166, 255];
const FAINT: Rgba = [98, 102, 112, 255];
const ACCENT: Rgba = [118, 185, 0, 255];
const ON_ACCENT: Rgba = [12, 14, 10, 255];
const WARN: Rgba = [255, 120, 100, 255];
const SCRIM: Rgba = [0, 0, 0, 170];
const CLEAR: Rgba = [0, 0, 0, 0];

const MARGIN: f32 = 96.0;

const HINT_FOR: Duration = Duration::from_secs(6);

/// A held controller direction moves the menus again after this, as a remote's arrows do (the TV
/// repeats those itself)...
const REPEAT_AFTER: Duration = Duration::from_millis(400);
/// ...then this often...
const REPEAT_EVERY: Duration = Duration::from_millis(150);
/// ...and this often once held this long, to cross a long library.
const REPEAT_FAST: Duration = Duration::from_millis(70);
const FAST_AFTER: Duration = Duration::from_millis(1500);

/// A direction held on a controller's pad or left stick.
#[derive(Debug, Clone, Copy)]
struct Held {
    nav: Nav,
    since: Instant,
    next: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Select,
    Back,
}

const SCANCODE_RETURN: i32 = 40;
const SCANCODE_ESCAPE: i32 = 41;
const SCANCODE_BACKSPACE: i32 = 42;
const SCANCODE_SPACE: i32 = 44;
const SCANCODE_RIGHT: i32 = 79;
const SCANCODE_LEFT: i32 = 80;
const SCANCODE_DOWN: i32 = 81;
const SCANCODE_UP: i32 = 82;
const SCANCODE_KP_ENTER: i32 = 88;
const SCANCODE_F3: i32 = 60;
const SCANCODE_TAB: i32 = 43;
const SCANCODE_DELETE: i32 = 76;
/// `SDLK_AC_BACK`, and the raw codes LG remotes send for BACK (482 on the Magic Remote, 461 on
/// others), as plx-native observed them.
const KEYCODES_REMOTE_BACK: [i32; 3] = [0x4000_010E, 482, 461];
/// The remote's colour buttons, as plx-native measured them on a webOS 4.5 set
/// (docs/remote-keys.md §9); the standard KEY_RED/KEY_BLUE codes never arrive.
const KEYCODE_RED: i32 = 486;
const KEYCODE_GREEN: i32 = 487;
const KEYCODE_BLUE: i32 = 489;

/// How long the TV gets to raise its keyboard before we say it didn't.
const KEYBOARD_APPEARS_WITHIN: Duration = Duration::from_secs(3);
const NOTICE_FOR: Duration = Duration::from_secs(5);

const STICK_THRESHOLD: i16 = 20_000;

fn is_remote_back(scancode: i32, keycode: i32) -> bool {
    KEYCODES_REMOTE_BACK.contains(&scancode) || KEYCODES_REMOTE_BACK.contains(&keycode)
}

/// Keys the on-screen keyboard sends for editing rather than as text.
fn is_editing_key(scancode: i32) -> bool {
    matches!(scancode, SCANCODE_BACKSPACE | SCANCODE_RETURN | SCANCODE_KP_ENTER | SCANCODE_TAB | SCANCODE_DELETE)
}

/// LG's SDL fork shifts the key event's fields by four bytes against the standard layout
/// (plx-native docs/remote-keys.md §1), so a remote code may land in either field.
fn is_remote_key(scancode: i32, keycode: i32, code: i32) -> bool {
    scancode == code || keycode == code
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    CloseMenu,
    ToggleStats,
    OpenKeyboard,
    ToggleMouse,
    EndSession,
    Takeover(Takeover),
    Bluetooth(Command),
    /// Ask before signing out.
    AskSignOut,
    /// The account picker, over a library that did not load.
    PickAccount,
    SignOut,
    /// Make this saved account (`userId`) the active one.
    SwitchAccount(String),
    AddAccount,
    RetryLibrary,
    /// The answer to the sign-in provider question.
    Provider(ProviderAnswer),
    /// Leave the sign-in code and choose a provider again.
    CancelSignIn,
    Exit,
}

/// [`ProviderPrompt`] as a menu choice.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ProviderAnswer {
    Pick(String),
    Saved(String),
    Retry,
    Cancel,
}

/// More menu items than this do not fit the screen.
const MENU_SHOWN: usize = 8;

struct Menu {
    title: String,
    message: String,
    items: Vec<(String, Action)>,
    focus: usize,
    /// The first item on screen; a long menu scrolls to keep the focused one in view.
    first: usize,
    /// What Back does.
    back: Action,
    /// Small print under the buttons: what Back does when no button says it, and an error's code.
    foot: (Hints, String),
}

impl Menu {
    fn new(title: impl Into<String>, message: impl Into<String>, items: Vec<(String, Action)>, back: Action) -> Self {
        Self { title: title.into(), message: message.into(), items, focus: 0, first: 0, back, foot: Default::default() }
    }

    /// An error in plain words, with its code in the corner.
    fn problem(title: &str, error: &str, items: Vec<(String, Action)>, back: Action) -> Self {
        eprintln!("{title}: {error}");
        Self { foot: (&[], lang::problem_code(error).to_owned()), ..Self::new(title, lang::problem(error), items, back) }
    }

    fn shown(&self) -> usize {
        self.items.len().min(MENU_SHOWN)
    }

    fn step(&mut self, down: bool) {
        self.focus = if down { (self.focus + 1).min(self.items.len().saturating_sub(1)) } else { self.focus.saturating_sub(1) };
        self.first = self.first.min(self.focus).max((self.focus + 1).saturating_sub(MENU_SHOWN));
    }
}

enum Screen {
    Starting(String),
    SignIn { code: String, uri: String, qr: Option<(u32, Vec<u8>)>, texture: Option<Texture> },
    Library,
    Controllers,
    Settings,
    Launching { title: String, status: String, queue: Option<i64> },
    Streaming { first_frame: bool, hint_until: Instant },
    Ending(String),
    Fatal,
}

pub struct App {
    painter: Painter,
    screen: Screen,
    menu: Option<Menu>,
    library: Library,
    core: Option<Arc<CoreClient>>,
    scope: Value,
    user: String,
    /// The signed-in provider's display name ("NVIDIA", "Digevo"); shown in Settings only.
    provider: String,
    /// The other accounts saved on this TV.
    others: Vec<SavedAccount>,
    /// Why the library did not load, until it does or another account takes over.
    library_failure: Option<String>,
    commands: Option<Sender<account::Command>>,
    /// Goes back from the sign-in code to the provider choice.
    sign_in_cancel: Option<Sender<()>>,
    /// Where the signed-in provider can stream from; empty until the core lists them.
    regions: Vec<Region>,
    /// The signed-in account's membership, once the service says.
    plan: Option<account::Plan>,
    /// The Diagnostics window, open over Settings.
    diagnostics: Option<Diagnostics>,
    /// The language the library was loaded in.
    library_language: Language,
    runtime: MediaRuntime,
    updates: Updates,
    art: Sender<art::Message>,
    session: Option<session::Handle>,
    bluetooth: bluetooth::Handle,
    controllers: bluetooth::Snapshot,
    controllers_focus: usize,
    stream_settings: StreamSettings,
    settings_path: PathBuf,
    settings_focus: usize,
    /// The Settings section shown, and whether its bar has the focus rather than a row.
    settings_tab: SettingsTab,
    settings_on_tabs: bool,
    /// The conflict question the session thread is waiting on.
    takeover: Option<Sender<Takeover>>,
    /// The provider choice the account thread is waiting on, before sign-in.
    provider_prompt: Option<Sender<ProviderPrompt>>,
    /// The stream statistics panel; kept across sessions.
    stats_visible: bool,
    profile: Option<Profile>,
    stats: Option<Stats>,
    keyboard: Option<Keyboard>,
    /// A short message over the stream, until the instant.
    notice: Option<(String, Instant)>,
    /// The stream menu asked to switch the mouse mode, which the input side owns.
    mouse_toggle: bool,
    rumble_test: bool,
    mouse_mode: bool,
    /// Where to draw the mouse mode's pointer, in canvas units.
    pointer: Option<(f32, f32)>,
    /// Published releases newer than this build, newest first.
    releases: Vec<Release>,
    /// The app can install them itself.
    installable: bool,
    /// Their notes, open over the library.
    notes: Option<Notes>,
    /// The newest one has been offered since the app started.
    offered: bool,
    /// The account picker, open over the library.
    profiles: Option<Profiles>,
    last_render: Instant,
    dirty: bool,
    quitting: bool,
    exit: bool,
    video_reset: bool,
    /// The title of the game last launched.
    playing: String,
    mouse: (f32, f32),
    stick: (i8, i8),
    held: Option<Held>,
    /// Each connected controller's buttons, by its id.
    pad_glyphs: HashMap<i32, hints::Glyphs>,
    /// Whether each connected controller's driver offers vibration.
    pad_vibrates: HashMap<i32, bool>,
    /// The buttons of what was used last.
    used_glyphs: hints::Glyphs,
    clock: Instant,
    /// Developer aid: save the frame drawn at this time to this file, then exit.
    screenshot: Option<(Instant, PathBuf)>,
}

impl App {
    pub fn new(
        painter: Painter,
        runtime: MediaRuntime,
        updates: Updates,
        art: Sender<art::Message>,
        bluetooth: bluetooth::Handle,
        (stream_settings, settings_path): (StreamSettings, PathBuf),
    ) -> Self {
        let library = Library::new(settings_path.with_file_name("library-view.json"));
        Self {
            painter,
            screen: Screen::Starting(tr!("Starting", "Iniciando").into()),
            menu: None,
            library,
            core: None,
            scope: Value::Null,
            user: String::new(),
            provider: String::new(),
            others: Vec::new(),
            library_failure: None,
            commands: None,
            sign_in_cancel: None,
            regions: Vec::new(),
            plan: None,
            diagnostics: None,
            library_language: lang::current(),
            runtime,
            updates,
            art,
            session: None,
            bluetooth,
            controllers: bluetooth::Snapshot::default(),
            controllers_focus: 0,
            stream_settings,
            settings_path,
            settings_focus: 0,
            settings_tab: SettingsTab::Picture,
            settings_on_tabs: true,
            takeover: None,
            provider_prompt: None,
            stats_visible: false,
            profile: None,
            stats: None,
            keyboard: None,
            notice: None,
            mouse_toggle: false,
            rumble_test: false,
            mouse_mode: false,
            pointer: None,
            releases: Vec::new(),
            installable: false,
            notes: None,
            offered: false,
            profiles: None,
            last_render: Instant::now(),
            dirty: true,
            quitting: false,
            exit: false,
            video_reset: false,
            playing: String::new(),
            mouse: (-1.0, -1.0),
            stick: (0, 0),
            held: None,
            pad_glyphs: HashMap::new(),
            pad_vibrates: HashMap::new(),
            used_glyphs: hints::Glyphs::Remote,
            clock: Instant::now(),
            screenshot: None,
        }
    }

    /// Developer aid: shows one screen with sample data, without the core.
    pub fn preview(&mut self, name: &str) -> Result<(), String> {
        match name {
            "signin" => self.account(account::Progress::SignIn {
                code: "KX7P-Q2MD".into(),
                uri: "https://static-login.nvidia.com/service/gfn/pin".into(),
                uri_complete: "https://static-login.nvidia.com/service/gfn/pin?user_code=KX7P-Q2MD".into(),
                cancel: std::sync::mpsc::channel().0,
            }),
            "provider" => {
                self.screen = Screen::Starting(tr!("Choose how to sign in", "Elige cómo iniciar sesión").into());
                let names = ["Digevo", "NVIDIA", "ABYA", "au", "bro.game", "Cloud.GG", "GAME+", "GFN Korea", "GFN.AM", "rain", "StarHub"];
                let providers = names.map(|name| ProviderChoice { idp_id: name.into(), code: name.into(), display_name: name.into() });
                self.menu = Some(provider_menu(&providers, &[], None, false));
            }
            "queue" => {
                self.screen = Screen::Launching { title: "Against the Storm".into(), status: String::new(), queue: Some(14) };
            }
            "launching" => {
                self.screen =
                    Screen::Launching { title: "Against the Storm".into(), status: tr!("Requesting a cloud seat", "Pidiendo un lugar en la nube").into(), queue: None };
            }
            "conflict" => {
                self.screen = Screen::Launching { title: "Teardown".into(), status: tr!("Requesting a cloud seat", "Pidiendo un lugar en la nube").into(), queue: None };
                self.menu = Some(conflict_menu("Diablo® IV", "Teardown"));
            }
            "mouse" => {
                self.screen = Screen::Streaming { first_frame: true, hint_until: Instant::now() };
                self.show_mouse(true, Some((1076.0, 868.0)));
            }
            "menu" => {
                self.screen = Screen::Streaming { first_frame: true, hint_until: Instant::now() };
                self.menu = Some(self.stream_menu());
            }
            "keyboard" => {
                self.screen = Screen::Streaming { first_frame: true, hint_until: Instant::now() };
                self.keyboard = Some(Keyboard { opened: Instant::now(), seen: true });
            }
            "stats" => {
                self.screen = Screen::Streaming { first_frame: true, hint_until: Instant::now() };
                self.stats_visible = true;
                self.profile = Some(Profile {
                    resolution: "2560x1440".into(),
                    fps: Some(120),
                    codec: "H265".into(),
                    max_bitrate_mbps: Some(100.0),
                    server: "eu-netherlands-north".into(),
                    gpu: "L40G".into(),
                    hdr: true,
                    ten_bit: false,
                });
                self.stats = Some(Stats {
                    fps: Some(118.6),
                    bitrate_mbps: Some(71.4),
                    ping_ms: Some(14.0),
                    jitter_ms: Some(1.2),
                    loss_percent: Some(0.0),
                    decode_ms: Some(0.4),
                    display_lag_ms: Some(31),
                    picture: Some(gfn_sink::PictureStats { shown: 119, dropped: 0, late: 1 }),
                    input_delay_ms: Some((1.4, 3.0)),
                });
            }
            "error" => self.account(account::Progress::Failed("catalog.library.list: request timed out".into())),
            "library-failed" => {
                self.account(account::Progress::LibraryFailed("catalog.library.list: network_error: Catalog query failed: error sending request".into()));
            }
            // The simulator's scripted Bluetooth service fills the list over the first seconds.
            "controllers" => self.open_controllers(),
            "settings" => {
                self.provider = "Digevo".into();
                self.plan = Some(preview_plan());
                self.screen = Screen::Settings;
                self.settings_on_tabs = false;
                self.settings_focus = 1;
            }
            "account" => {
                self.provider = "Digevo".into();
                self.user = "Player One".into();
                self.plan = Some(preview_plan());
                self.screen = Screen::Settings;
                self.settings_tab = SettingsTab::Account;
            }
            "diagnostics" => {
                self.provider = "Digevo".into();
                self.plan = Some(preview_plan());
                self.screen = Screen::Settings;
                self.settings_tab = SettingsTab::General;
                self.settings_on_tabs = false;
                self.settings_focus = 2;
                self.diagnostics = Some(Diagnostics::preview());
            }
            "accounts" => {
                self.preview_library(false);
                self.provider = "Digevo".into();
                self.user = "player.one@example.com".into();
                self.scope = serde_json::json!({"userId": "1"});
                self.others = vec![
                    SavedAccount { user_id: "2".into(), name: "player.two@example.com".into(), provider: "NVIDIA".into() },
                    SavedAccount { user_id: "3".into(), name: "ana.maria.rodriguez.lopez@example.com".into(), provider: "Digevo".into() },
                ];
                self.open_profiles();
            }
            "library" => self.preview_library(false),
            "signout" => {
                self.preview_library(false);
                self.menu = Some(sign_out_menu(&self.user, false));
            }
            "genres" => self.preview_library(true),
            "detail" => self.preview_detail(false),
            "viewer" => self.preview_detail(true),
            "update" => self.preview_update(false),
            "notes" => self.preview_update(true),
            "installing" => {
                self.preview_update(true);
                self.install_progress(install::Progress::Downloading(64));
            }
            "manual-update" => {
                self.preview_update(false);
                self.installable = false;
                self.open_notes();
            }
            "failed-update" => {
                self.preview_update(true);
                self.install_progress(install::Progress::Failed("Error: ENOSPC".into()));
            }
            other => {
                return Err(format!(
                    "--preview {other}: one of signin, provider, accounts, queue, launching, conflict, menu, stats, keyboard, error, library-failed, controllers, settings, account, diagnostics, library, genres, detail, viewer, update, notes, installing, manual-update, failed-update"
                ));
            }
        }
        Ok(())
    }

    pub fn screenshot_after(&mut self, delay: Duration, path: PathBuf) {
        self.screenshot = Some((Instant::now() + delay, path));
    }

    pub fn should_exit(&self) -> bool {
        self.exit
    }

    /// The app went off screen or came back: the session lets its stream go after a while away.
    pub fn set_backgrounded(&mut self, background: bool) {
        // Off screen the controllers' events don't come here, their releases neither.
        self.held = None;
        if let Some(handle) = &self.session {
            handle.set_background(background);
        }
    }

    pub fn is_streaming(&self) -> bool {
        matches!(self.screen, Screen::Streaming { .. })
    }

    /// Whether game input goes to the stream (no menu over it).
    pub fn stream_has_input(&self) -> bool {
        self.is_streaming() && self.menu.is_none()
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// True once after a session ends: the last picture must not linger into the next stream.
    pub fn take_video_reset(&mut self) -> bool {
        std::mem::take(&mut self.video_reset)
    }

    /// Window close or Ctrl+C: release the seat first if there is one.
    pub fn request_quit(&mut self) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        if let Some(reply) = self.takeover.take() {
            let _ = reply.send(Takeover::Cancel);
        }
        // Dropping an unanswered provider question ends the account thread's wait.
        self.provider_prompt = None;
        match &self.session {
            Some(handle) => {
                handle.end();
                self.menu = None;
                self.screen = Screen::Ending(tr!("Ending your session", "Cerrando tu sesión").into());
                self.dirty = true;
            }
            None => self.exit = true,
        }
    }

    pub fn update(&mut self, update: Update, input: &mut InputCapture) {
        if let Update::Session(session::Progress::Stats(stats)) = update {
            // Once a second: repainting the plane over the video only pays when the panel shows.
            self.stats = Some(stats);
            self.dirty |= self.stats_visible && self.is_streaming();
            return;
        }
        self.dirty = true;
        match update {
            Update::Account(progress) => self.account(progress),
            Update::Art { url, pixels } => match pixels {
                Some(pixels) => {
                    self.library.pending.insert(url, pixels);
                }
                None => {
                    if let Some(art @ Art::Requested) = self.library.art.get_mut(&url) {
                        *art = Art::Missing;
                    }
                }
            },
            Update::Session(progress) => self.session_progress(progress, input),
            Update::Bluetooth(snapshot) => self.controllers = snapshot,
            Update::Releases { newer, installable } => self.found_releases(newer, installable),
            Update::Install(progress) => self.install_progress(progress),
        }
    }

    fn account(&mut self, progress: account::Progress) {
        match progress {
            account::Progress::Starting(status) => self.screen = Screen::Starting(status),
            account::Progress::ChooseProvider { providers, saved, problem, adding, reply } => {
                self.provider_prompt = Some(reply);
                self.menu = Some(provider_menu(&providers, &saved, problem.as_deref(), adding));
                self.screen = Screen::Starting(tr!("Choose how to sign in", "Elige cómo iniciar sesión").into());
            }
            account::Progress::SignIn { code, uri, uri_complete, cancel } => {
                self.sign_in_cancel = Some(cancel);
                let qr = crate::qr::pixels(if uri_complete.is_empty() { &uri } else { &uri_complete });
                self.screen = Screen::SignIn { code, uri, qr, texture: None };
            }
            account::Progress::SignedIn { core, user, provider, scope, others, commands } => {
                println!("signed in through {provider}; {} other saved accounts", others.len());
                // A question about leaving the sign-in has been overtaken.
                self.menu = None;
                self.core = Some(core);
                self.user = user;
                self.provider = provider;
                self.scope = scope;
                self.others = others;
                self.commands = Some(commands);
                self.sign_in_cancel = None;
                // Each provider has its own.
                self.regions.clear();
                // Each account has its own; until it is known, Settings offer what the user chose.
                self.plan = None;
                self.stream_settings = self.load_settings();
                self.library_language = lang::current();
                self.screen = Screen::Starting(tr!("Loading your library", "Cargando tu biblioteca").into());
            }
            account::Progress::Library(mut games) => {
                // A little over the tile, so scaling it down keeps it sharp.
                let width = self.px(library::TILE_W * 1.25);
                for art in games.iter_mut().filter_map(|game| game.art.as_mut()) {
                    *art = art::cover(art, width);
                }
                self.library.set_games(games);
                self.library_failure = None;
                self.screen = Screen::Library;
            }
            account::Progress::LibraryFailed(message) => {
                self.screen = Screen::Starting(tr!("Your library didn't load", "Tu biblioteca no cargó").into());
                self.library_failure = Some(message);
                self.show_library_failure();
            }
            account::Progress::Regions(regions) => self.regions = regions,
            account::Progress::Plan(plan) => {
                // From what the user chose, not from what another account's plan lowered it to.
                let mut settings = self.load_settings();
                settings.plan = plan.as_ref().map(|p| p.sizes.clone()).unwrap_or_default();
                settings.fit_to_decoder();
                if settings.resolution != self.stream_settings.resolution || settings.fps != self.stream_settings.fps {
                    println!("settings: {} at {} fps for this membership", settings.resolution, settings.fps);
                }
                self.stream_settings = settings;
                self.plan = plan;
            }
            account::Progress::Notice(message) => self.menu = Some(notice_menu(tr!("Accounts", "Cuentas"), message)),
            account::Progress::Genres(names) => self.library.set_genre_names(names),
            account::Progress::Failed(message) => {
                if !self.quitting {
                    self.screen = Screen::Fatal;
                    self.menu = Some(Menu::problem(tr!("Something went wrong", "Algo salió mal"), &message, vec![(tr!("Exit", "Salir").into(), Action::Exit)], Action::Exit));
                } else {
                    self.exit = true;
                }
            }
        }
    }

    /// Two choices: signing out, adding an account and the saved ones are all in the picker.
    fn show_library_failure(&mut self) {
        let Some(error) = &self.library_failure else { return };
        let items = vec![
            (tr!("Try again", "Intentar de nuevo").to_owned(), Action::RetryLibrary),
            (tr!("Use another account", "Usar otra cuenta").to_owned(), Action::PickAccount),
        ];
        let mut menu = Menu::problem(tr!("Your library didn't load", "Tu biblioteca no cargó"), error, items, Action::Exit);
        menu.foot.0 = tr!(&[(Key::Back, "Exit")], &[(Key::Back, "Salir")]);
        self.menu = Some(menu);
        self.dirty = true;
    }

    fn session_progress(&mut self, progress: session::Progress, input: &mut InputCapture) {
        use session::Progress;
        match progress {
            Progress::Status(text) => {
                if let Screen::Launching { status, queue, .. } = &mut self.screen {
                    *status = text;
                    *queue = None;
                }
            }
            Progress::Queue(position) => {
                if let Screen::Launching { queue, .. } = &mut self.screen {
                    *queue = Some(position);
                }
            }
            Progress::Conflict { app_id, reply } => {
                if self.quitting {
                    let _ = reply.send(Takeover::Cancel);
                    return;
                }
                let running = self
                    .library
                    .games
                    .iter()
                    .find(|g| g.has_id(&app_id))
                    .map_or_else(|| tr!("Another game", "Otro juego").to_owned(), |g| g.title.clone());
                let wanted = match &self.screen {
                    Screen::Launching { title, .. } => title.clone(),
                    _ => tr!("this game", "este juego").into(),
                };
                self.takeover = Some(reply);
                self.menu = Some(conflict_menu(&running, &wanted));
            }
            Progress::Profile(profile) => {
                if let Some((width, height)) = profile.resolution.split_once('x') {
                    if let (Ok(width), Ok(height)) = (width.parse(), height.parse()) {
                        input.set_stream_size(width, height);
                    }
                }
                self.profile = Some(profile);
            }
            // update() takes stats first, so they do not repaint the screen.
            Progress::Stats(_) => {}
            Progress::Started => {
                self.bluetooth.send(Command::Streaming(true));
                input.set_mouse_mode(false);
                self.screen = Screen::Streaming { first_frame: false, hint_until: Instant::now() + HINT_FOR };
            }
            Progress::FirstFrame => {
                if let Screen::Streaming { first_frame, hint_until } = &mut self.screen {
                    *first_frame = true;
                    *hint_until = Instant::now() + HINT_FOR;
                }
            }
            // Handled by the main loop, which owns the controllers.
            Progress::Rumble { .. } => {}
            Progress::MenuRequested => {
                if self.stream_has_input() {
                    self.open_stream_menu(input);
                }
            }
            progress @ (Progress::Lost | Progress::Paused) => {
                self.stats = None;
                self.menu = None;
                self.close_keyboard();
                self.video_reset = true;
                input.release();
                let status = if matches!(progress, Progress::Paused) {
                    tr!("Your game kept running in the cloud. Returning to it", "Tu partida siguió en la nube. Volviendo a ella")
                } else {
                    tr!("The connection was lost. Returning to your game", "Se perdió la conexión. Volviendo a tu partida")
                };
                self.screen = Screen::Launching { title: self.playing.clone(), status: status.into(), queue: None };
            }
            Progress::Ended(error) => {
                self.bluetooth.send(Command::Streaming(false));
                self.session = None;
                self.takeover = None;
                self.profile = None;
                self.stats = None;
                self.close_keyboard();
                self.video_reset = true;
                input.release();
                if self.quitting {
                    self.exit = true;
                    return;
                }
                self.screen = Screen::Library;
                let error = error.map(|message| self.slow_down_if_refused().unwrap_or(message));
                self.menu = error.map(|message| {
                    Menu::problem(tr!("The session ended", "La sesión terminó"), &message, vec![("OK".into(), Action::CloseMenu)], Action::CloseMenu)
                });
            }
        }
    }

    /// After a stream this TV refused at more than 60 fps above Full HD: puts the setting back at 60,
    /// for good, and gives what to tell the user.
    fn slow_down_if_refused(&mut self) -> Option<String> {
        if !gfn_sink::fast_1440p_refused() || self.stream_settings.fps <= 60 {
            return None;
        }
        self.stream_settings.fit_to_decoder();
        if self.stream_settings.fps > 60 {
            return None; // another size, which this TV does play faster
        }
        let mut saved = self.load_settings();
        saved.resolution = self.stream_settings.resolution.clone();
        saved.fps = self.stream_settings.fps;
        if let Err(error) = saved.save(&self.account_settings_path()) {
            eprintln!("saving settings: {error}");
        }
        Some(
            tr!(
                "Your TV couldn't play 1440p at 120 fps, so Settings is now at 60 fps. Open the game again.",
                "Tu TV no pudo reproducir 1440p a 120 fps, así que Configuración quedó en 60 fps. Abre el juego de nuevo."
            )
            .into(),
        )
    }

    fn open_stream_menu(&mut self, input: &mut InputCapture) {
        self.close_keyboard();
        input.release();
        self.menu = Some(self.stream_menu());
        self.dirty = true;
    }

    /// True once after the vibration test was chosen in Settings.
    pub fn take_rumble_test(&mut self) -> bool {
        std::mem::take(&mut self.rumble_test)
    }

    pub fn take_mouse_toggle(&mut self) -> bool {
        std::mem::take(&mut self.mouse_toggle)
    }

    /// The mouse mode's state and pointer, after each round of input.
    pub fn show_mouse(&mut self, on: bool, pointer: Option<(f32, f32)>) {
        if on != self.mouse_mode {
            self.mouse_mode = on;
            let text = if on {
                tr!("Mouse on: stick or arrows move  ·  A or OK clicks  ·  B right click  ·  X keyboard  ·  Finish from the menu", "Ratón activado: palanca o flechas para mover  ·  A u OK: clic  ·  B: clic derecho  ·  X: teclado  ·  Se quita en el menú")
            } else {
                tr!("Mouse off: the controller plays the game again", "Ratón desactivado: el control vuelve a manejar el juego")
            };
            self.notice = Some((text.into(), Instant::now() + 2 * NOTICE_FOR));
            self.dirty = true;
        }
        if pointer != self.pointer {
            self.pointer = pointer;
            self.dirty = true;
        }
    }

    fn stream_menu(&self) -> Menu {
        let stats = if self.stats_visible { tr!("Hide statistics", "Ocultar estadísticas") } else { tr!("Show statistics", "Mostrar estadísticas") };
        Menu::new(
            "",
            "",
            vec![
                (tr!("Back to the game", "Volver al juego").into(), Action::CloseMenu),
                (if self.mouse_mode { tr!("Stop using the mouse", "Dejar de usar el ratón") } else { tr!("Use as a mouse", "Usar como ratón") }.into(), Action::ToggleMouse),
                (tr!("Keyboard", "Teclado").into(), Action::OpenKeyboard),
                (stats.into(), Action::ToggleStats),
                (tr!("End session", "Terminar sesión").into(), Action::EndSession),
            ],
            Action::CloseMenu,
        )
    }

    /// Everything but controller hot-plug and quit, which the main loop owns.
    pub fn event(&mut self, event: InputEvent, input: &mut InputCapture, window: &Window) {
        self.track_held(&event);
        self.track_device(&event);
        if self.stream_has_input() && self.keyboard.is_some() {
            match event {
                InputEvent::Text(text) => input.type_text(text.as_str()),
                InputEvent::Key { scancode, keycode, pressed: true, repeat, .. } => {
                    if is_remote_back(scancode, keycode) || scancode == SCANCODE_ESCAPE {
                        self.close_keyboard();
                    } else if is_editing_key(scancode) {
                        input.type_key(scancode);
                    } else if is_remote_key(scancode, keycode, KEYCODE_GREEN) && !repeat {
                        self.close_keyboard();
                    }
                }
                // Typed characters arrive as text; their key presses would type them twice.
                InputEvent::Key { .. } => {}
                _ => input.handle(event, window.size()),
            }
            return;
        }
        if self.stream_has_input() {
            if let InputEvent::ControllerButton { button: 2, pressed, .. } = event {
                if input.mouse_mode() {
                    if pressed {
                        self.act(Action::OpenKeyboard);
                    }
                    return;
                }
            }
            if let InputEvent::Key { scancode, keycode, pressed, repeat, .. } = event {
                if is_remote_key(scancode, keycode, KEYCODE_GREEN) {
                    if pressed && !repeat {
                        self.act(Action::OpenKeyboard);
                    }
                    return;
                }
                if is_remote_key(scancode, keycode, KEYCODE_BLUE) {
                    if !repeat {
                        input.handle(InputEvent::MouseButton { button: 3, pressed }, window.size());
                    }
                    return;
                }
                if is_remote_key(scancode, keycode, KEYCODE_RED) || scancode == SCANCODE_F3 {
                    if pressed && !repeat {
                        self.act(Action::ToggleStats);
                    }
                    return;
                }
            }
            let wants_menu = match event {
                InputEvent::Key { scancode, keycode, pressed: true, .. } if is_remote_back(scancode, keycode) => true,
                InputEvent::Key { scancode: SCANCODE_ESCAPE, pressed: true, .. } => !TV && !input.is_captured(),
                _ => false,
            };
            if wants_menu {
                self.open_stream_menu(input);
            } else {
                let captured = input.is_captured();
                input.handle(event, window.size());
                if input.is_captured() != captured {
                    self.dirty = true;
                }
            }
            return;
        }
        if let InputEvent::ControllerButton { button: button @ (9 | 10), pressed: true, .. } = event {
            if matches!(self.screen, Screen::Settings) && self.menu.is_none() && self.diagnostics.is_none() {
                self.settings_section(button == 10);
                return;
            }
        }
        if matches!(self.screen, Screen::Library) && self.menu.is_none() && self.notes.is_none() && self.profiles.is_none() {
            if self.keyboard.is_some() {
                self.library_typing(event);
                return;
            }
            let play = match event {
                InputEvent::Key { scancode, keycode, pressed: true, repeat: false, .. } => is_remote_key(scancode, keycode, KEYCODE_GREEN),
                InputEvent::ControllerButton { button: 2, pressed: true, .. } => true,
                _ => false,
            };
            if play {
                self.library_play();
                return;
            }
            if let InputEvent::ControllerButton { button: button @ (9 | 10), pressed: true, .. } = event {
                if self.library.detail.is_none() && self.library.page(button == 10) {
                    self.dirty = true;
                    return;
                }
            }
        }
        match event {
            InputEvent::MouseMotion { x, y, .. } => {
                self.mouse = self.painter.to_canvas(window, x, y);
                self.hover();
            }
            InputEvent::MouseButton { button: 1, pressed: true } => self.click(),
            InputEvent::MouseWheel { y, flipped, .. } if y != 0 => {
                let y = if flipped { -y } else { y };
                self.nav(if y > 0 { Nav::Up } else { Nav::Down });
            }
            InputEvent::FocusLost | InputEvent::FocusGained => self.dirty = true,
            _ => {
                if let Some(nav) = self.nav_of(event) {
                    self.nav(nav);
                }
            }
        }
    }

    /// A controller connected, with its layout in `gfn-input`: the hints show its buttons, as it
    /// is likely to be picked up next.
    pub fn controller_connected(&mut self, id: i32, layout: &str, vibrates: bool) {
        self.pad_vibrates.insert(id, vibrates);
        self.dirty = true;
        let glyphs = hints::Glyphs::of_layout(layout);
        self.pad_glyphs.insert(id, glyphs);
        self.used_glyphs = glyphs;
    }

    pub fn controller_disconnected(&mut self, id: i32) {
        self.pad_glyphs.remove(&id);
        self.pad_vibrates.remove(&id);
        self.dirty = true;
    }

    /// Notes what the user has in hand, for the button hints.
    fn track_device(&mut self, event: &InputEvent) {
        let used = match *event {
            InputEvent::ControllerButton { instance_id, pressed: true, .. } => self.pad_glyphs.get(&instance_id).copied().or(Some(hints::Glyphs::Xbox)),
            InputEvent::ControllerAxis { instance_id, value, .. } if value.unsigned_abs() > STICK_THRESHOLD.unsigned_abs() => {
                self.pad_glyphs.get(&instance_id).copied().or(Some(hints::Glyphs::Xbox))
            }
            InputEvent::Key { scancode, keycode, pressed: true, .. } => {
                if [KEYCODE_RED, KEYCODE_GREEN, KEYCODE_BLUE].iter().any(|&code| is_remote_key(scancode, keycode, code)) {
                    hints::colour_keys_seen();
                }
                Some(hints::Glyphs::Remote)
            }
            InputEvent::MouseButton { pressed: true, .. } => Some(hints::Glyphs::Remote),
            _ => None,
        };
        if let Some(used) = used {
            self.used_glyphs = used;
        }
    }

    /// Puts the hints on the buttons chosen in Settings, or of what was used last.
    fn show_glyphs(&mut self) {
        let glyphs = hints::Glyphs::chosen(&self.stream_settings.buttons, self.used_glyphs);
        if glyphs != hints::current() {
            hints::set(glyphs);
            self.dirty = true;
        }
    }

    /// Which direction a controller holds, whatever screen its events go to.
    fn track_held(&mut self, event: &InputEvent) {
        let now = Instant::now();
        let start = |nav| Some(Held { nav, since: now, next: now + REPEAT_AFTER });
        match *event {
            InputEvent::ControllerButton { button: button @ 11..=14, pressed, .. } => {
                let nav = [Nav::Up, Nav::Down, Nav::Left, Nav::Right][usize::from(button - 11)];
                if pressed {
                    self.held = start(nav);
                } else if self.held.is_some_and(|held| held.nav == nav) {
                    self.held = None;
                }
            }
            InputEvent::ControllerAxis { axis: axis @ (0 | 1), value, .. } => {
                let navs = if axis == 0 { [Nav::Left, Nav::Right] } else { [Nav::Up, Nav::Down] };
                let nav = if value > STICK_THRESHOLD {
                    Some(navs[1])
                } else if value < -STICK_THRESHOLD {
                    Some(navs[0])
                } else {
                    None
                };
                match nav {
                    Some(nav) if self.held.map(|held| held.nav) != Some(nav) => self.held = start(nav),
                    None if self.held.is_some_and(|held| navs.contains(&held.nav)) => self.held = None,
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Moves again while a controller direction is held; called on every pass of the main loop.
    pub fn repeat_held(&mut self) {
        let Some(held) = self.held else { return };
        if self.stream_has_input() || self.keyboard.is_some() {
            self.held = None;
            return;
        }
        let now = Instant::now();
        if now < held.next {
            return;
        }
        let every = if now - held.since >= FAST_AFTER { REPEAT_FAST } else { REPEAT_EVERY };
        self.held = Some(Held { next: now + every, ..held });
        self.nav(held.nav);
    }

    fn nav_of(&mut self, event: InputEvent) -> Option<Nav> {
        match event {
            InputEvent::Key { scancode, keycode, pressed: true, repeat, .. } => match scancode {
                SCANCODE_UP => Some(Nav::Up),
                SCANCODE_DOWN => Some(Nav::Down),
                SCANCODE_LEFT => Some(Nav::Left),
                SCANCODE_RIGHT => Some(Nav::Right),
                SCANCODE_RETURN | SCANCODE_KP_ENTER | SCANCODE_SPACE if !repeat => Some(Nav::Select),
                SCANCODE_ESCAPE | SCANCODE_BACKSPACE if !repeat => Some(Nav::Back),
                _ if is_remote_back(scancode, keycode) && !repeat => Some(Nav::Back),
                _ => None,
            },
            InputEvent::ControllerButton { button, pressed: true, .. } => match button {
                0 => Some(Nav::Select),
                1 => Some(Nav::Back),
                11 => Some(Nav::Up),
                12 => Some(Nav::Down),
                13 => Some(Nav::Left),
                14 => Some(Nav::Right),
                _ => None,
            },
            InputEvent::ControllerAxis { axis: axis @ (0 | 1), value, .. } => {
                let direction = if value > STICK_THRESHOLD {
                    1
                } else if value < -STICK_THRESHOLD {
                    -1
                } else {
                    0
                };
                let held = if axis == 0 { &mut self.stick.0 } else { &mut self.stick.1 };
                if *held == direction {
                    return None;
                }
                *held = direction;
                match (axis, direction) {
                    (0, 1) => Some(Nav::Right),
                    (0, -1) => Some(Nav::Left),
                    (1, 1) => Some(Nav::Down),
                    (1, -1) => Some(Nav::Up),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn nav(&mut self, nav: Nav) {
        self.dirty = true;
        if self.diagnostics.is_some() {
            if matches!(nav, Nav::Back | Nav::Select) {
                self.diagnostics = None;
            }
            return;
        }
        if self.notes.is_some() {
            self.notes_nav(nav);
            return;
        }
        if let Some(menu) = &mut self.menu {
            match nav {
                Nav::Up => menu.step(false),
                Nav::Down => menu.step(true),
                Nav::Select => {
                    let action = menu.items.get(menu.focus).map(|(_, a)| a.clone());
                    if let Some(action) = action {
                        self.act(action);
                    }
                }
                Nav::Back => {
                    let back = menu.back.clone();
                    self.act(back);
                }
                Nav::Left | Nav::Right => {}
            }
            return;
        }
        if self.profiles.is_some() {
            self.profiles_nav(nav);
            return;
        }
        match &self.screen {
            Screen::Library => self.library_nav(nav),
            Screen::Controllers => self.controllers_nav(nav),
            Screen::Settings => self.settings_nav(nav),
            Screen::Launching { .. } if nav == Nav::Back => self.act(Action::EndSession),
            Screen::SignIn { .. } if nav == Nav::Back => self.menu = Some(leave_sign_in_menu()),
            Screen::Starting(_) if nav == Nav::Back => self.menu = Some(exit_menu()),
            _ => {}
        }
    }

    fn act(&mut self, action: Action) {
        self.dirty = true;
        self.menu = None;
        match action {
            Action::CloseMenu => {}
            Action::ToggleStats => self.stats_visible = !self.stats_visible,
            Action::OpenKeyboard => self.open_keyboard(),
            Action::ToggleMouse => self.mouse_toggle = true,
            Action::EndSession => {
                if let Some(handle) = &self.session {
                    handle.end();
                    self.screen = Screen::Ending(tr!("Ending your session", "Cerrando tu sesión").into());
                }
                if let Some(reply) = self.takeover.take() {
                    let _ = reply.send(Takeover::Cancel);
                }
            }
            Action::Takeover(choice) => {
                if let Some(reply) = self.takeover.take() {
                    let _ = reply.send(choice);
                }
                if choice == Takeover::Cancel {
                    self.screen = Screen::Ending(tr!("Cancelling", "Cancelando").into());
                }
            }
            Action::Bluetooth(command) => self.bluetooth.send(command),
            Action::Provider(answer) => {
                let (prompt, status) = match answer {
                    ProviderAnswer::Pick(idp) => (ProviderPrompt::Pick(idp), tr!("Signing in", "Iniciando sesión")),
                    ProviderAnswer::Saved(user_id) => (ProviderPrompt::Saved(user_id), tr!("Signing in", "Iniciando sesión")),
                    ProviderAnswer::Retry => (ProviderPrompt::Retry, tr!("Loading sign-in options", "Cargando las opciones de inicio de sesión")),
                    ProviderAnswer::Cancel => (ProviderPrompt::Cancel, tr!("Returning to your account", "Volviendo a tu cuenta")),
                };
                if let Some(reply) = self.provider_prompt.take() {
                    let _ = reply.send(prompt);
                }
                self.screen = Screen::Starting(status.into());
            }
            Action::CancelSignIn => {
                if let Some(cancel) = self.sign_in_cancel.take() {
                    let _ = cancel.send(());
                }
                self.screen = Screen::Starting(tr!("Loading sign-in options", "Cargando las opciones de inicio de sesión").into());
            }
            Action::PickAccount => self.open_profiles(),
            Action::RetryLibrary => {
                if let Some(commands) = &self.commands {
                    let _ = commands.send(account::Command::Retry);
                }
                self.library_language = lang::current();
                self.screen = Screen::Starting(tr!("Loading your library", "Cargando tu biblioteca").into());
            }
            Action::AskSignOut => self.menu = Some(sign_out_menu(&self.user, !self.others.is_empty())),
            Action::SignOut => self.leave_account(account::Command::SignOut, tr!("Signing out", "Cerrando sesión")),
            Action::SwitchAccount(user_id) => self.leave_account(account::Command::Switch(user_id), tr!("Switching accounts", "Cambiando de cuenta")),
            Action::AddAccount => self.leave_account(account::Command::Add, tr!("Loading sign-in options", "Cargando las opciones de inicio de sesión")),
            Action::Exit => self.request_quit(),
        }
    }

    /// Hands the account over to the account thread, which reports the next one signed in.
    fn leave_account(&mut self, command: account::Command, status: &str) {
        let Some(commands) = self.commands.take() else { return };
        if commands.send(command).is_err() {
            return;
        }
        self.profiles = None;
        (self.core, self.scope) = (None, Value::Null);
        self.user.clear();
        self.provider.clear();
        self.others.clear();
        self.library_failure = None;
        self.regions.clear();
        self.library.clear();
        self.screen = Screen::Starting(status.into());
    }

    fn open_accounts(&mut self) {
        self.open_profiles();
    }

    fn launch(&mut self, game: &Game) {
        let (Some(core), Some(variant)) = (self.core.clone(), game.launch_variant()) else {
            self.menu = Some(Menu::new(
                tr!("Can't start this game", "No se puede iniciar este juego"),
                tr!("GeForce NOW lists no playable store version of it.", "GeForce NOW no ofrece ninguna versión jugable en las tiendas."),
                vec![("OK".into(), Action::CloseMenu)],
                Action::CloseMenu,
            ));
            return;
        };
        // A game without HDR gets a 10-bit SDR stream if HDR is asked for, which some TVs show as
        // garbage (found by BelkaDev on a CineBeam Q); one is asked for only if chosen in Settings.
        let mut settings = self.stream_settings.clone();
        if settings.hdr && !variant.hdr {
            settings.hdr = false;
            println!("HDR off for {}: this version of the game has none", game.title);
        }
        let launch = session::Launch {
            variant: variant.id.clone(),
            catalog_app_id: game.app_id.clone(),
            title: game.title.clone(),
            scope: self.scope.clone(),
            region: self.provider_id().map(|idp| (idp.clone(), launch_region(self.stream_settings.region(&idp), &self.regions))),
            settings,
        };
        println!("launching {} ({} variant {})", game.title, variant.store, variant.id);
        self.session = Some(session::start(core, self.runtime.clone(), launch, self.updates.clone()));
        self.playing = game.title.clone();
        self.screen = Screen::Launching { title: game.title.clone(), status: tr!("Starting", "Iniciando").into(), queue: None };
    }

    /// The signed-in provider's `idpId`.
    fn provider_id(&self) -> Option<String> {
        self.scope["providerIdpId"].as_str().filter(|idp| !idp.is_empty()).map(str::to_owned)
    }

    /// The items on screen: each one's position in the menu and where it is.
    fn menu_buttons(&self) -> Vec<(usize, Rect)> {
        let Some(menu) = &self.menu else { return Vec::new() };
        let layout = self.menu_layout(menu);
        let rect = |slot: usize| Rect::new(layout.x + 48.0, layout.buttons_y + slot as f32 * 84.0, layout.w - 96.0, 68.0);
        (0..menu.shown()).map(|slot| (menu.first + slot, rect(slot))).collect()
    }

    fn hover(&mut self) {
        if self.diagnostics.is_some() {
            return;
        }
        if self.notes.is_some() {
            self.notes_hover();
            return;
        }
        let (x, y) = self.mouse;
        if self.menu.is_some() {
            if let Some((index, _)) = self.menu_buttons().into_iter().find(|(_, r)| r.contains(x, y)) {
                let menu = self.menu.as_mut().expect("checked");
                if menu.focus != index {
                    menu.focus = index;
                    self.dirty = true;
                }
            }
            return;
        }
        if self.profiles.is_some() {
            self.profiles_hover();
            return;
        }
        if matches!(self.screen, Screen::Library) {
            self.library_hover();
        }
        if matches!(self.screen, Screen::Settings) {
            let hit = (0..self.settings_rows().len()).find(|&i| settings_row_rect(i).contains(x, y));
            if let Some(index) = hit.filter(|&i| i != self.settings_focus || self.settings_on_tabs) {
                self.settings_focus = index;
                self.settings_on_tabs = false;
                self.dirty = true;
            }
        }
        if matches!(self.screen, Screen::Controllers) {
            let hit = self.controller_rows().into_iter().position(|row| row.rect.contains(x, y));
            if let Some(index) = hit.filter(|&i| i != self.controllers_focus) {
                self.controllers_focus = index;
                self.dirty = true;
            }
        }
    }

    fn click(&mut self) {
        self.dirty = true;
        if self.diagnostics.is_some() {
            self.diagnostics = None;
            return;
        }
        if self.notes.is_some() {
            self.notes_click();
            return;
        }
        let (x, y) = self.mouse;
        if let Some(menu) = &self.menu {
            if let Some((index, _)) = self.menu_buttons().into_iter().find(|(_, r)| r.contains(x, y)) {
                let action = menu.items[index].1.clone();
                self.act(action);
            }
            return;
        }
        if self.profiles.is_some() {
            self.profiles_click();
            return;
        }
        if matches!(self.screen, Screen::Library) {
            self.library_click();
            return;
        }
        if matches!(self.screen, Screen::Settings) {
            if let Some(index) = (0..SettingsTab::ALL.len()).find(|&i| settings_tab_rect(i).contains(x, y)) {
                self.settings_tab = SettingsTab::ALL[index];
                self.settings_on_tabs = true;
                self.settings_focus = 0;
                return;
            }
            if let Some(index) = (0..self.settings_rows().len()).find(|&i| settings_row_rect(i).contains(x, y)) {
                self.settings_focus = index;
                self.settings_on_tabs = false;
                let row = self.settings_rows()[index];
                let width = self.painter.text_width(&self.setting_value(row), 32.0, true);
                let (left, right) = settings_arrow_rects(settings_row_rect(index), width);
                self.settings_nav(if left.contains(x, y) {
                    Nav::Left
                } else if right.contains(x, y) {
                    Nav::Right
                } else {
                    Nav::Select
                });
            }
            return;
        }
        if matches!(self.screen, Screen::Controllers) {
            if let Some(index) = self.controller_rows().into_iter().position(|row| row.rect.contains(x, y)) {
                self.controllers_focus = index;
                self.controllers_nav(Nav::Select);
            }
            return;
        }
    }

    /// Advances animations; true while something on screen is moving.
    fn animate(&mut self) -> bool {
        let mut moving = matches!(self.screen, Screen::Starting(_) | Screen::Launching { .. } | Screen::Ending(_));
        moving |= matches!(self.screen, Screen::Controllers) && self.controllers_busy();
        if let Screen::Streaming { hint_until, .. } = self.screen {
            // The hint and notice are static: one repaint to show them (via dirty) and one when
            // they expire, rather than recompositing the plane over the video every frame.
            let now = Instant::now();
            let expired_unseen = |until: Instant| now >= until && self.last_render < until;
            moving |= expired_unseen(hint_until);
            moving |= self.notice.as_ref().is_some_and(|(_, until)| expired_unseen(*until));
        }
        if matches!(self.screen, Screen::Library) {
            moving |= self.library_moving();
        }
        moving
    }

    /// Draws a frame when anything changed. `video` is whether the simulator has a picture to
    /// show under the UI; `captured` whether the stream currently owns keyboard and mouse.
    pub fn render(&mut self, window: &mut Window, video: bool, captured: bool) -> bool {
        self.offer_update();
        self.poll_diagnostics();
        let moving = self.animate();
        let shoot = self.screenshot.as_ref().is_some_and(|(at, _)| Instant::now() >= *at);
        if !self.dirty && !moving && !shoot {
            return false;
        }
        self.dirty = false;
        self.last_render = Instant::now();
        self.show_glyphs();
        self.painter.begin(window);
        match self.screen {
            Screen::Streaming { .. } if video => window.draw_video(),
            Screen::Streaming { .. } => window.clear(CLEAR),
            _ => window.clear(BACKGROUND),
        }
        self.draw_screen(window, captured);
        if self.stats_visible && self.is_streaming() {
            self.draw_stats(window);
        }
        self.draw_profiles(window);
        self.draw_menu(window);
        self.draw_notes(window);
        self.draw_diagnostics(window);
        if shoot {
            self.save_screenshot(window);
        }
        window.present();
        true
    }

    fn save_screenshot(&mut self, window: &mut Window) {
        let Some((_, path)) = self.screenshot.take() else { return };
        match window.read_pixels() {
            Ok((w, h, pixels)) => match image::save_buffer(&path, &pixels, w, h, image::ColorType::Rgba8) {
                Ok(()) => println!("screenshot: {}", path.display()),
                Err(error) => eprintln!("screenshot {}: {error}", path.display()),
            },
            Err(error) => eprintln!("screenshot: {error}"),
        }
        self.request_quit();
    }

    fn draw_screen(&mut self, window: &mut Window, captured: bool) {
        let p = &mut self.painter;
        let t = self.clock.elapsed().as_secs_f32();
        match &mut self.screen {
            Screen::Starting(status) | Screen::Ending(status) => {
                let status = status.clone();
                brand(p, window);
                spinner(p, window, CANVAS_W / 2.0, 500.0, t);
                p.text(window, &status, CANVAS_W / 2.0, 580.0, 34.0, DIM, false, Align::Center);
            }
            Screen::Fatal => brand(p, window),
            Screen::SignIn { code, uri, qr, texture } => {
                if texture.is_none() {
                    if let Some((side, pixels)) = qr.as_ref() {
                        *texture = window.texture(*side, *side, pixels).ok();
                    }
                }
                let (code, uri) = (code.clone(), uri.clone());
                brand(p, window);
                p.text(window, tr!("Sign in to GeForce NOW", "Inicia sesión en GeForce NOW"), 240.0, 260.0, 56.0, TEXT, true, Align::Left);
                p.text(window, tr!("1. On your phone or computer, go to", "1. En tu celular o computadora, entra a"), 240.0, 380.0, 32.0, DIM, false, Align::Left);
                p.text(window, &uri, 240.0, 430.0, 40.0, TEXT, true, Align::Left);
                p.text(window, tr!("2. Enter this code", "2. Escribe este código"), 240.0, 530.0, 32.0, DIM, false, Align::Left);
                let box_w = p.text_width(&code, 72.0, true) + 96.0;
                p.round_rect(window, Rect::new(240.0, 590.0, box_w, 130.0), 16.0, PANEL);
                p.text(window, &code, 240.0 + box_w / 2.0, 610.0, 72.0, ACCENT, true, Align::Center);
                p.text(window, tr!("Or scan the code with your phone.", "O escanea el código con tu celular."), 240.0, 790.0, 28.0, DIM, false, Align::Left);
                let qr_rect = Rect::new(1220.0, 260.0, 460.0, 460.0);
                p.round_rect(window, qr_rect.inset(-16.0), 20.0, [255, 255, 255, 255]);
                if let Some(texture) = texture.as_ref() {
                    p.image(window, texture, qr_rect, 255);
                }
                spinner(p, window, 1450.0, 830.0, t);
                p.text(window, tr!("Waiting for you to sign in", "Esperando que inicies sesión"), 1450.0, 880.0, 26.0, DIM, false, Align::Center);
            }
            Screen::Library => self.draw_library(window),
            Screen::Controllers => self.draw_controllers(window),
            Screen::Settings => self.draw_settings(window),
            Screen::Launching { title, status, queue } => {
                let (title, status, queue) = (title.clone(), status.clone(), *queue);
                brand(p, window);
                p.text(window, &p.fit(&title, 60.0, true, 1500.0), CANVAS_W / 2.0, 330.0, 60.0, TEXT, true, Align::Center);
                spinner(p, window, CANVAS_W / 2.0, 520.0, t);
                match queue {
                    Some(position) => {
                        p.text(window, &trf!("You're number {position} in the queue", "Eres el número {position} en la fila"), CANVAS_W / 2.0, 610.0, 40.0, ACCENT, true, Align::Center);
                        p.text(window, tr!("Your game starts automatically when a seat is free.", "Tu juego inicia solo cuando haya un lugar libre."), CANVAS_W / 2.0, 670.0, 28.0, DIM, false, Align::Center);
                    }
                    None => p.text(window, &status, CANVAS_W / 2.0, 610.0, 34.0, DIM, false, Align::Center),
                }
                footer(p, window, tr!(&[(Key::Back, "Cancel")], &[(Key::Back, "Cancelar")]));
            }
            Screen::Streaming { first_frame, hint_until } => {
                let (first_frame, hint) = (*first_frame, Instant::now() < *hint_until);
                if !first_frame {
                    p.text(window, tr!("Starting the stream", "Iniciando la transmisión"), CANVAS_W / 2.0, 600.0, 34.0, DIM, false, Align::Center);
                }
                let notice = self.notice.as_ref().filter(|(_, until)| Instant::now() < *until).map(|(text, _)| text.as_str());
                let keyboard = self.keyboard.is_some().then_some(if TV {
                    tr!("Typing goes to the game  ·  Back closes the keyboard", "Lo que escribas va al juego  ·  Atrás cierra el teclado")
                } else {
                    tr!("Typing goes to the game  ·  Esc to stop", "Lo que escribas va al juego  ·  Esc para terminar")
                });
                let hint = if let Some(text) = notice.or(keyboard) {
                    Some(text)
                } else if !TV && !captured && self.menu.is_none() {
                    Some(tr!("Click the picture to play  ·  Esc for the menu", "Haz clic en la imagen para jugar  ·  Esc para el menú"))
                } else if hint && self.menu.is_none() {
                    Some(if TV {
                        stream_hint()
                    } else {
                        tr!("Ctrl+Alt gives you the mouse back  ·  F3 for statistics", "Ctrl+Alt libera el ratón  ·  F3 para estadísticas")
                    })
                } else {
                    None
                };
                if let Some((x, y)) = self.pointer.filter(|_| self.menu.is_none()) {
                    let disc = |r: f32| Rect::new(x - r, y - r, 2.0 * r, 2.0 * r);
                    p.round_rect(window, disc(13.0), 13.0, [0, 0, 0, 200]);
                    p.round_rect(window, disc(10.0), 10.0, TEXT);
                    p.round_rect(window, disc(4.0), 4.0, ACCENT);
                }
                if let Some(hint) = hint {
                    let w = p.text_width(hint, 28.0, false) + 64.0;
                    p.round_rect(window, Rect::new((CANVAS_W - w) / 2.0, 40.0, w, 64.0), 32.0, [20, 22, 26, 210]);
                    p.text(window, hint, CANVAS_W / 2.0, 54.0, 28.0, TEXT, false, Align::Center);
                }
            }
        }
    }

    fn draw_stats(&mut self, window: &mut Window) {
        let rows = stats_rows(self.profile.as_ref(), self.stats.as_ref());
        // Below the start hint, which is centred along the top.
        let (x, y, w) = (40.0, 130.0, 720.0);
        let (line, size) = (40.0, 26.0);
        let p = &mut self.painter;
        p.round_rect(window, Rect::new(x, y, w, 32.0 + rows.len() as f32 * line), 16.0, [20, 22, 26, 210]);
        for (i, (label, value, warn)) in rows.iter().enumerate() {
            let row_y = y + 16.0 + i as f32 * line;
            p.text(window, label, x + 24.0, row_y, size, DIM, false, Align::Left);
            let value = p.fit(value, size, true, w - 220.0);
            p.text(window, &value, x + w - 24.0, row_y, size, if *warn { WARN } else { TEXT }, true, Align::Right);
        }
    }

    fn menu_layout(&self, menu: &Menu) -> MenuLayout {
        let w = 820.0;
        let mut h = 48.0;
        if !menu.title.is_empty() {
            h += 70.0;
        }
        if !menu.message.is_empty() {
            h += self.painter.paragraph_height(&menu.message, 30.0, w - 96.0) + 24.0;
        }
        let buttons_rel = h;
        h += menu.shown() as f32 * 84.0 + 32.0;
        if menu.foot != Default::default() {
            h += 34.0;
        }
        let (x, y) = ((CANVAS_W - w) / 2.0, (CANVAS_H - h) / 2.0);
        MenuLayout { x, y, w, h, buttons_y: y + buttons_rel }
    }

    fn draw_menu(&mut self, window: &mut Window) {
        let Some(menu) = &self.menu else { return };
        let layout = self.menu_layout(menu);
        let buttons = self.menu_buttons();
        let p = &mut self.painter;
        p.fill(window, Rect::new(-CANVAS_W, -CANVAS_H, CANVAS_W * 3.0, CANVAS_H * 3.0), SCRIM);
        p.round_rect(window, Rect::new(layout.x, layout.y, layout.w, layout.h), 24.0, PANEL);
        let mut y = layout.y + 48.0;
        if !menu.title.is_empty() {
            p.text(window, &menu.title, layout.x + 48.0, y, 40.0, TEXT, true, Align::Left);
            y += 70.0;
        }
        if !menu.message.is_empty() {
            p.paragraph(window, &menu.message, Rect::new(layout.x + 48.0, y, layout.w - 96.0, 400.0), 30.0, DIM, Align::Left);
        }
        if menu.shown() < menu.items.len() {
            let track = Rect::new(layout.x + layout.w - 30.0, layout.buttons_y, 8.0, menu.shown() as f32 * 84.0 - 16.0);
            let part = track.h / menu.items.len() as f32;
            p.round_rect(window, track, 4.0, BUTTON);
            p.round_rect(window, Rect::new(track.x, track.y + menu.first as f32 * part, track.w, menu.shown() as f32 * part), 4.0, DIM);
        }
        for (i, rect) in buttons {
            let label = &menu.items[i].0;
            let focused = i == menu.focus;
            p.round_rect(window, rect, 14.0, if focused { ACCENT } else { BUTTON });
            let label = p.fit(label, 30.0, true, rect.w - 48.0);
            p.text(window, &label, rect.x + rect.w / 2.0, rect.y + 15.0, 30.0, if focused { ON_ACCENT } else { TEXT }, true, Align::Center);
        }
        let (hint, code) = &menu.foot;
        let y = layout.y + layout.h - 56.0;
        p.text(window, &p.fit(code, 20.0, false, (layout.w - 96.0) * 0.6), layout.x + 48.0, y + 3.0, 20.0, FAINT, false, Align::Left);
        hints::draw(p, window, *hint, layout.x + layout.w - 48.0, y, 24.0, DIM);
    }
}

/// The TV's on-screen keyboard, while we have it up.
struct Keyboard {
    opened: Instant,
    /// The TV has reported the panel on screen at least once.
    seen: bool,
}

impl App {
    /// For the game during a stream, or for the library's search field.
    fn open_keyboard(&mut self) {
        if self.keyboard.is_some() || !(self.is_streaming() || matches!(self.screen, Screen::Library)) {
            return;
        }
        println!("keyboard: open (screen keyboard support={})", gfn_sdl::has_screen_keyboard());
        gfn_sdl::start_text_input();
        self.keyboard = Some(Keyboard { opened: Instant::now(), seen: false });
        self.dirty = true;
    }

    fn close_keyboard(&mut self) {
        if self.keyboard.take().is_some() {
            gfn_sdl::stop_text_input();
            self.dirty = true;
        }
    }

    /// Notices when the TV takes its keyboard down by itself, or never puts it up. Once per
    /// main-loop iteration.
    pub fn poll_keyboard(&mut self, window: &Window) {
        if !TV {
            return;
        }
        let Some(keyboard) = &mut self.keyboard else { return };
        let shown = window.screen_keyboard_shown();
        if shown && !keyboard.seen {
            keyboard.seen = true;
            println!("keyboard: shown");
        } else if !shown && keyboard.seen {
            println!("keyboard: closed by the TV");
            self.close_keyboard();
        } else if !shown && keyboard.opened.elapsed() > KEYBOARD_APPEARS_WITHIN {
            println!("keyboard: did not appear (window focus={})", window.has_input_focus());
            self.close_keyboard();
            self.notice = Some((tr!("The TV's keyboard didn't open", "El teclado de la TV no se abrió").into(), Instant::now() + NOTICE_FOR));
        }
    }
}

const LIST_X: f32 = 800.0;
const LIST_W: f32 = CANVAS_W - MARGIN - LIST_X;
const LIST_TOP: f32 = 180.0;
const LIST_BOTTOM: f32 = 990.0;
const ROW_STEP: f32 = 100.0;
const ROW_INNER: f32 = 84.0;

#[derive(Debug, Clone)]
enum Item {
    Device(bluetooth::Device),
    Search,
}

struct Row {
    rect: Rect,
    item: Item,
}

/// Section headings and placeholders between the rows.
struct Label {
    text: &'static str,
    y: f32,
    heading: bool,
}

impl App {
    fn open_controllers(&mut self) {
        self.bluetooth.send(Command::Open);
        self.controllers_focus = 0;
        self.screen = Screen::Controllers;
        self.dirty = true;
    }

    fn controllers_nav(&mut self, nav: Nav) {
        let rows = self.controller_rows();
        let last = rows.len().saturating_sub(1);
        match nav {
            Nav::Up => self.controllers_focus = self.controllers_focus.saturating_sub(1),
            Nav::Down => self.controllers_focus = (self.controllers_focus + 1).min(last),
            Nav::Back => {
                self.bluetooth.send(Command::Close);
                self.screen = Screen::Library;
            }
            Nav::Select => match rows.into_iter().nth(self.controllers_focus).map(|row| row.item) {
                Some(Item::Search) => self.bluetooth.send(Command::Search),
                Some(Item::Device(device)) => self.select_device(device),
                None => {}
            },
            Nav::Left | Nav::Right => {}
        }
    }

    fn select_device(&mut self, device: bluetooth::Device) {
        let address = device.address.clone();
        let paired = self.controllers.paired.iter().any(|d| d.address == address);
        if !paired {
            if matches!(device.status, Status::Nearby | Status::Failed(_)) {
                self.bluetooth.send(Command::Pair(address));
            }
            return;
        }
        let first = match device.status {
            Status::Connected => (tr!("Disconnect", "Desconectar").to_owned(), Action::Bluetooth(Command::Disconnect(address.clone()))),
            Status::Paired | Status::Failed(_) => (tr!("Connect", "Conectar").to_owned(), Action::Bluetooth(Command::Connect(address.clone()))),
            _ => return,
        };
        self.menu = Some(Menu::new(
            device.name,
            "",
            vec![first, (tr!("Forget", "Olvidar").into(), Action::Bluetooth(Command::Forget(address))), (tr!("Cancel", "Cancelar").into(), Action::CloseMenu)],
            Action::CloseMenu,
        ));
    }

    fn controller_layout(&self) -> (Vec<Row>, Vec<Label>) {
        let snapshot = &self.controllers;
        let mut rows = Vec::new();
        let mut labels = Vec::new();
        let mut y = LIST_TOP;
        let section = |rows: &mut Vec<Row>, labels: &mut Vec<Label>, y: &mut f32, title, devices: &[bluetooth::Device], empty| {
            labels.push(Label { text: title, y: *y, heading: true });
            *y += 56.0;
            if devices.is_empty() {
                labels.push(Label { text: empty, y: *y, heading: false });
                *y += 64.0;
            }
            for device in devices {
                rows.push(Row { rect: Rect::new(LIST_X, *y, LIST_W, ROW_INNER), item: Item::Device(device.clone()) });
                *y += ROW_STEP;
            }
            *y += 24.0;
        };
        section(&mut rows, &mut labels, &mut y, tr!("Your controllers", "Tus controles"), &snapshot.paired, tr!("None paired yet", "Ninguno emparejado todavía"));
        let empty = if snapshot.searching { tr!("Looking for devices in pairing mode…", "Buscando dispositivos en modo de emparejamiento…") } else { tr!("Nothing found", "No se encontró nada") };
        section(&mut rows, &mut labels, &mut y, tr!("Nearby", "Cercanos"), &snapshot.nearby, empty);
        if !snapshot.searching && snapshot.unavailable.is_none() {
            rows.push(Row { rect: Rect::new(LIST_X, y, 360.0, 68.0), item: Item::Search });
        }
        // Keep the focused row on screen.
        let focus = self.controllers_focus.min(rows.len().saturating_sub(1));
        let scroll = rows.get(focus).map_or(0.0, |row| (row.rect.y + row.rect.h - LIST_BOTTOM).max(0.0));
        for row in &mut rows {
            row.rect.y -= scroll;
        }
        for label in &mut labels {
            label.y -= scroll;
        }
        (rows, labels)
    }

    fn controller_rows(&self) -> Vec<Row> {
        self.controller_layout().0
    }

    fn draw_controllers(&mut self, window: &mut Window) {
        let t = self.clock.elapsed().as_secs_f32();
        let (rows, labels) = self.controller_layout();
        let focus = self.controllers_focus.min(rows.len().saturating_sub(1));
        let snapshot = self.controllers.clone();
        let p = &mut self.painter;
        p.text(window, tr!("Controllers", "Controles"), MARGIN, 64.0, 48.0, TEXT, true, Align::Left);
        footer(p, window, tr!(&[(Key::Ok, "Select"), (Key::Back, "Exit")], &[(Key::Ok, "Elegir"), (Key::Back, "Salir")]));

        let mut y = LIST_TOP;
        p.text(window, tr!("Pair a controller", "Emparejar un control"), MARGIN, y, 36.0, TEXT, true, Align::Left);
        y += 70.0;
        for step in [
            tr!("1. Put the controller in pairing mode.", "1. Pon el control en modo de emparejamiento."),
            tr!("Xbox: hold the pair button on top until the logo flashes fast.", "Xbox: mantén el botón de emparejar, arriba, hasta que el logo parpadee rápido."),
            tr!("PlayStation: hold Share (Create) and PS until the light flashes.", "PlayStation: mantén Share (Create) y PS hasta que la luz parpadee."),
            tr!("8BitDo, Switch Pro: hold the pair button.", "8BitDo, Switch Pro: mantén el botón de emparejar."),
            tr!("2. Pick it under Nearby when it shows up.", "2. Elígelo en Cercanos cuando aparezca."),
        ] {
            let indent = if step.as_bytes().get(1) == Some(&b'.') { 0.0 } else { 32.0 };
            let color = if indent == 0.0 { TEXT } else { DIM };
            y += p.paragraph(window, step, Rect::new(MARGIN + indent, y, 600.0 - indent, 200.0), 28.0, color, Align::Left) + 14.0;
        }
        if let Some(reason) = &snapshot.unavailable {
            y += 30.0;
            p.paragraph(window, &trf!("Bluetooth isn't available: {reason}", "Bluetooth no está disponible: {reason}"), Rect::new(MARGIN, y, 600.0, 300.0), 28.0, WARN, Align::Left);
        } else if snapshot.searching {
            y += 40.0;
            spinner(p, window, MARGIN + 30.0, y + 16.0, t);
            p.text(window, tr!("Searching", "Buscando"), MARGIN + 80.0, y, 30.0, DIM, false, Align::Left);
        }

        let clip = p.area(Rect::new(LIST_X - 16.0, LIST_TOP - 16.0, LIST_W + 32.0, LIST_BOTTOM - LIST_TOP + 32.0));
        window.clip(Some(clip));
        for label in &labels {
            let (size, color) = if label.heading { (30.0, TEXT) } else { (28.0, DIM) };
            p.text(window, label.text, LIST_X, label.y, size, color, label.heading, Align::Left);
        }
        for (index, row) in rows.iter().enumerate() {
            let focused = index == focus;
            if focused {
                p.halo(window, row.rect, 14.0, 4.0, ACCENT);
            }
            match &row.item {
                Item::Search => {
                    p.round_rect(window, row.rect, 14.0, if focused { ACCENT } else { BUTTON });
                    let color = if focused { ON_ACCENT } else { TEXT };
                    p.text(window, tr!("Search again", "Buscar de nuevo"), row.rect.x + row.rect.w / 2.0, row.rect.y + 15.0, 30.0, color, true, Align::Center);
                }
                Item::Device(device) => {
                    p.round_rect(window, row.rect, 14.0, if focused { BUTTON } else { PANEL });
                    let name = p.fit(&device.name, 30.0, true, row.rect.w - 64.0);
                    let name_color = if device.controller { TEXT } else { DIM };
                    p.text(window, &name, row.rect.x + 32.0, row.rect.y + 10.0, 30.0, name_color, true, Align::Left);
                    let (status, color) = match &device.status {
                        Status::Connected => (tr!("Connected", "Conectado").to_owned(), ACCENT),
                        Status::Paired => (tr!("Not connected. Turn it on, or select to connect.", "Desconectado. Enciéndelo, o elígelo para conectar.").to_owned(), DIM),
                        Status::Nearby => (tr!("Select to pair", "Elígelo para emparejar").to_owned(), DIM),
                        Status::Pairing => (tr!("Pairing…", "Emparejando…").to_owned(), TEXT),
                        Status::Connecting => (tr!("Connecting…", "Conectando…").to_owned(), TEXT),
                        Status::Disconnecting => (tr!("Disconnecting…", "Desconectando…").to_owned(), TEXT),
                        Status::Failed(message) => (message.clone(), WARN),
                    };
                    let status = p.fit(&status, 24.0, false, row.rect.w - 64.0);
                    p.text(window, &status, row.rect.x + 32.0, row.rect.y + 50.0, 24.0, color, false, Align::Left);
                }
            }
        }
        window.clip(None);
    }

    /// The controllers screen animates while it searches or something is in progress.
    fn controllers_busy(&self) -> bool {
        self.controllers.searching
            || self.controllers.paired.iter().chain(&self.controllers.nearby).any(|d| {
                matches!(d.status, Status::Pairing | Status::Connecting | Status::Disconnecting)
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingRow {
    Language,
    Resolution,
    FrameRate,
    Bitrate,
    Codec,
    Hdr,
    Player,
    Region,
    Launcher,
    TvGameMode,
    Vibration,
    VibrationTest,
    Buttons,
    Diagnostics,
}

impl SettingRow {
    /// Opens a window rather than changing a value.
    fn opens(self) -> bool {
        matches!(self, Self::Diagnostics | Self::VibrationTest)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Diagnostics => tr!("Diagnostics", "Diagnóstico"),
            // In both, for someone who landed in the one they cannot read.
            Self::Language => tr!("Language  ·  Idioma", "Idioma  ·  Language"),
            Self::Resolution => tr!("Resolution", "Resolución"),
            Self::FrameRate => tr!("Frame rate", "Cuadros por segundo"),
            Self::Bitrate => tr!("Maximum bitrate", "Bitrate máximo"),
            Self::Codec => tr!("Video codec", "Códec de video"),
            Self::Hdr => "HDR",
            Self::Player => tr!("Video player", "Reproductor de video"),
            Self::Region => tr!("Server region", "Región del servidor"),
            Self::Launcher => tr!("Steam opens in", "Steam se abre en"),
            Self::TvGameMode => tr!("TV Game mode while playing", "Modo Juego de la TV al jugar"),
            Self::Vibration => tr!("Controller vibration", "Vibración del mando"),
            Self::VibrationTest => tr!("Try the vibration", "Probar la vibración"),
            Self::Buttons => tr!("Buttons shown", "Botones en pantalla"),
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Diagnostics => tr!("Makes a report of the app's last runs, your TV and your settings, to send to the developer if something goes wrong. Your phone downloads it with a QR code.", "Crea un informe de las últimas ejecuciones de la app, tu TV y tus ajustes, para enviarlo al desarrollador si algo falla. Tu celular lo descarga con un código QR."),
            Self::Language => tr!("Language of the app and your games.", "Idioma de la app y de tus juegos."),
            Self::Resolution => tr!("The picture size the server streams. 1440p and 4K need a membership that includes them; otherwise the server picks the closest size it allows. 4K also needs H.265 or AV1.", "El tamaño de imagen que envía el servidor. 1440p y 4K requieren una membresía que los incluya; si no, el servidor usa el más cercano que permita. 4K necesita además H.265 o AV1."),
            Self::FrameRate => tr!("Frames per second. 120 fps shows the picture sooner, even on a 60 Hz TV. Only what your TV can play at this resolution is offered; the membership and the game can lower it.", "La fluidez de la imagen. 120 fps muestra la imagen antes, incluso en una TV de 60 Hz. Solo se ofrece lo que tu TV puede reproducir en esta resolución; la membresía y el juego pueden bajarlo."),
            Self::Bitrate => tr!("The most data the stream may use. Higher is sharper but needs a steadier network: above 50 Mbps needs strong 5 GHz Wi-Fi or a cable, and on weak Wi-Fi 20 Mbps or less avoids stutter.", "El máximo de datos que puede usar la transmisión. Más alto se ve más nítido, pero necesita una red más estable: por encima de 50 Mbps hace falta Wi-Fi de 5 GHz fuerte o un cable, y con Wi-Fi débil 20 Mbps o menos evita tirones."),
            Self::Codec => tr!("H.265 responds fastest on LG TVs and is the only one with HDR. With H.264 or AV1 the TV shows each picture later, about 120 ms instead of 50; AV1 is sharper at the same bitrate, which helps on a slow connection. 4K needs H.265 or AV1. If a stream does not start, choose another.", "H.265 responde más rápido en las TV LG y es el único con HDR. Con H.264 o AV1 la TV muestra cada imagen más tarde, unos 120 ms en lugar de 50; AV1 se ve más nítido con el mismo bitrate, lo que ayuda con una conexión lenta. 4K necesita H.265 o AV1. Si un juego no inicia, prueba con otro."),
            Self::Hdr => tr!("Streams HDR10 when the game and your membership support it. 10-bit colour smooths skies and dark scenes in games without HDR, but some TVs show a broken picture with it. Both need H.265.", "Transmite en HDR10 cuando el juego y tu membresía lo admiten. El color de 10 bits suaviza cielos y escenas oscuras en juegos sin HDR, pero algunas TV muestran mal la imagen. Ambos necesitan H.265."),
            // Per choice: see player_help.
            Self::Player => "",
            Self::Region => tr!("The data centre to play from, kept for each provider. Automatic lets the service choose. Each region shows its ping from this TV.", "El centro de datos desde donde juegas, guardado por proveedor. En Automática elige el servicio. Cada región muestra su ping desde esta TV."),
            Self::Launcher => tr!("Big Picture can be used with a controller. Desktop is the normal Steam window, for a mouse and keyboard.", "Big Picture se maneja con un control. Escritorio es la ventana normal de Steam, para ratón y teclado."),
            Self::Vibration => tr!("Lets games vibrate your controller. Works with Xbox-type controllers on a USB cable and, on webOS 26, PlayStation-type ones over Bluetooth.", "Deja que los juegos hagan vibrar tu mando. Funciona con mandos tipo Xbox por cable USB y, en webOS 26, con los tipo PlayStation por Bluetooth."),
            Self::VibrationTest => tr!("Both motors of each connected controller run for half a second.", "Los dos motores de cada mando conectado vibran medio segundo."),
            Self::Buttons => tr!("Which buttons the hints at the bottom of the screen show. Automatic follows the controller or remote you used last; choose one if your controller presents itself as another kind.", "Qué botones muestran las ayudas al pie de la pantalla. Automático sigue al mando o control que usaste por última vez; elige uno si tu mando se presenta como de otro tipo."),
            Self::TvGameMode => tr!("Less delay: the TV skips its picture processing while you play, in SDR and HDR. Your picture modes come back when the game ends.", "Menos retardo: la TV se salta su procesado de imagen mientras juegas, en SDR y en HDR. Tus modos de imagen vuelven al terminar el juego."),
        }
    }
}

/// How a value of [`settings::PLAYERS`] reads in Settings.
fn player_label(player: &str) -> &'static str {
    match player {
        "ndl" => tr!("NDL – Direct", "NDL – Directo"),
        "ndl-smooth1" => tr!("NDL – Smoothed ×1", "NDL – Suavizado ×1"),
        "ndl-smooth2" => tr!("NDL – Smoothed ×2", "NDL – Suavizado ×2"),
        _ => "Starfish",
    }
}

fn player_help(player: &str) -> &'static str {
    match player {
        "ndl" => tr!(
            "NDL sends each frame straight to the TV's decoder: the fastest choice. A frame that arrives late over Wi-Fi shows as a brief stutter. If NDL will not start, the stream uses Starfish.",
            "NDL envía cada cuadro directo al decodificador de la TV: la opción más rápida. Un cuadro que llega tarde por Wi-Fi se ve como un breve tirón. Si NDL no inicia, la transmisión usa Starfish."
        ),
        "ndl-smooth1" => tr!(
            "NDL with one frame kept in hand, so a frame that arrives late over Wi-Fi does not stutter. Adds about 17 ms at 60 fps, or 8 ms at 120 fps.",
            "NDL con un cuadro de reserva, para que un cuadro que llega tarde por Wi-Fi no dé tirones. Añade unos 17 ms a 60 fps, u 8 ms a 120 fps."
        ),
        "ndl-smooth2" => tr!(
            "NDL with two frames kept in hand, for weaker Wi-Fi. Adds about 33 ms at 60 fps, or 17 ms at 120 fps, and still responds faster than Starfish.",
            "NDL con dos cuadros de reserva, para un Wi-Fi más débil. Añade unos 33 ms a 60 fps, o 17 ms a 120 fps, y aun así responde más rápido que Starfish."
        ),
        _ => tr!(
            "Starfish is the TV's media player. It keeps several frames in hand, which hides Wi-Fi hiccups but shows each picture about 50 ms later than NDL.",
            "Starfish es el reproductor de la TV. Guarda varios cuadros de reserva, lo que oculta los tropiezos del Wi-Fi, pero muestra cada imagen unos 50 ms más tarde que NDL."
        ),
    }
}

/// The sections of Settings, picked in the bar at the top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Picture,
    Play,
    General,
    Account,
}

impl SettingsTab {
    const ALL: [Self; 4] = [Self::Picture, Self::Play, Self::General, Self::Account];

    fn label(self) -> &'static str {
        match self {
            Self::Picture => tr!("Picture", "Imagen"),
            Self::Play => tr!("Play", "Juego"),
            Self::General => "General",
            Self::Account => tr!("My account", "Mi cuenta"),
        }
    }

    fn rows(self) -> &'static [SettingRow] {
        match self {
            Self::Picture => &[SettingRow::Resolution, SettingRow::FrameRate, SettingRow::Bitrate, SettingRow::Codec, SettingRow::Hdr, SettingRow::Player],
            Self::Play => &[SettingRow::Region, SettingRow::Launcher, SettingRow::TvGameMode, SettingRow::Vibration, SettingRow::VibrationTest],
            Self::General => &[SettingRow::Language, SettingRow::Buttons, SettingRow::Diagnostics],
            Self::Account => &[],
        }
    }
}

const TABS_Y: f32 = 178.0;
const TAB_W: f32 = 300.0;
const TAB_H: f32 = 70.0;
/// Room for the help below even the longest section.
const SETTINGS_TOP: f32 = 306.0;
const SETTINGS_STEP: f32 = 86.0;
const SETTINGS_ROW_H: f32 = 74.0;
const SETTINGS_W: f32 = CANVAS_W - 2.0 * MARGIN;
/// From the centre of a value to its arrows; region names need the room.
const SETTINGS_ARROW: f32 = 230.0;
/// The room a row's label keeps on its left, which a long value never reaches.
const SETTINGS_LABEL_W: f32 = 560.0;

fn settings_tab_rect(index: usize) -> Rect {
    let all = SettingsTab::ALL.len() as f32;
    let x = (CANVAS_W - all * TAB_W) / 2.0 + index as f32 * TAB_W;
    Rect::new(x, TABS_Y, TAB_W, TAB_H)
}

/// The row in slot `slot` of the section shown.
fn settings_row_rect(slot: usize) -> Rect {
    Rect::new(MARGIN, SETTINGS_TOP + slot as f32 * SETTINGS_STEP, SETTINGS_W, SETTINGS_ROW_H)
}

/// Why the vibration test would do nothing, when no connected controller offers vibration.
fn vibration_note(vibrates: impl Iterator<Item = bool>) -> Option<&'static str> {
    let (mut connected, mut able) = (0, 0);
    for vibrates in vibrates {
        connected += 1;
        able += usize::from(vibrates);
    }
    match (connected, able) {
        (_, 1..) => None,
        (0, _) => Some(tr!("No controller is connected.", "No hay ningún mando conectado.")),
        _ => Some(tr!("This TV can't make the connected controller vibrate.", "Esta TV no puede hacer vibrar el mando conectado.")),
    }
}

/// Where a row's value is centred and how far its ‹ and › stand from that centre, for a value this
/// wide. A short value sits where every row has it; a long one (a region with its ping) pushes the
/// arrows apart and moves left, keeping › where it always is, so it is never cut short. It stops
/// short of the row's label.
fn settings_value_span(row: Rect, value_width: f32) -> (f32, f32) {
    let right_arrow = row.x + row.w - 100.0;
    let widest = (row.w - 100.0 - SETTINGS_LABEL_W) / 2.0;
    let half = (value_width / 2.0 + 50.0).clamp(SETTINGS_ARROW, widest);
    (right_arrow - half, half)
}

/// Click targets for the ‹ and › drawn either side of the value, wider than the glyphs.
fn settings_arrow_rects(row: Rect, value_width: f32) -> (Rect, Rect) {
    let (value_x, half) = settings_value_span(row, value_width);
    let target = |centre: f32| Rect::new(centre - 50.0, row.y, 100.0, row.h);
    (target(value_x - half), target(value_x + half))
}

/// The region a game starts in: a saved region the service no longer lists becomes Automatic
/// (empty), since it may no longer take this account. With no list (it failed to arrive) the saved
/// one is kept.
fn launch_region(saved: &str, regions: &[Region]) -> String {
    if regions.is_empty() || regions.iter().any(|r| r.url == saved) { saved.to_owned() } else { String::new() }
}

/// A membership for previews and screenshots.
fn preview_plan() -> account::Plan {
    let size = |width, height, fps| settings::PlanSize { width, height, fps };
    account::Plan {
        tier: "ULTIMATE".into(),
        unlimited: false,
        hours: Some((86.5, 100.0)),
        period_ends: Some("2027-01-12".into()),
        sizes: vec![size(3840, 2160, 60), size(2560, 1440, 120), size(1920, 1080, 120), size(1280, 720, 120)],
        storage: None,
    }
}

/// The best the plan gives at each size people know, leaving out a size that gives no more frames
/// than a bigger one: "4K at 60 fps · 1080p at 120 fps".
fn best_pictures(sizes: &[settings::PlanSize]) -> String {
    let mut best = Vec::new();
    let mut most = 0;
    for (resolution, label) in settings::RESOLUTIONS.iter().rev() {
        let Some((width, height)) = resolution.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?))) else { continue };
        let fps = sizes.iter().filter(|s| s.width >= width && s.height >= height).map(|s| s.fps).max().unwrap_or(0);
        if fps > most {
            best.push(trf!("{label} at {fps} fps", "{label} a {fps} fps"));
            most = fps;
        }
    }
    best.join("  ·  ")
}

impl App {
    /// Each account keeps its own settings; before signing in, the TV's.
    fn account_settings_path(&self) -> PathBuf {
        let id: String = self.scope["userId"].as_str().unwrap_or("").chars().filter(char::is_ascii_alphanumeric).collect();
        if id.is_empty() { self.settings_path.clone() } else { self.settings_path.with_file_name(format!("stream-settings-{id}.json")) }
    }

    /// The signed-in account's settings as the user chose them, in the TV's language. An account
    /// seen for the first time starts from the TV's.
    fn load_settings(&self) -> StreamSettings {
        let own = self.account_settings_path();
        let mut settings = StreamSettings::load(if own.exists() { &own } else { &self.settings_path });
        settings.language = self.stream_settings.language;
        settings.buttons = self.stream_settings.buttons.clone();
        settings
    }

    /// My account: what the membership is, its time and what it includes, as label and value.
    /// With Automatic chosen, which region has the lowest ping now, so the user knows where that
    /// leaves them. The service makes the choice; this is the region the TV reaches fastest.
    fn lowest_ping_note(&self) -> Option<String> {
        let provider = self.provider_id()?;
        if !self.stream_settings.region(&provider).is_empty() {
            return None;
        }
        let region = account::lowest_ping(&self.regions)?;
        let ms = region.ping_ms?;
        Some(trf!("Lowest ping now: {} · {} ms.", "Menor ping ahora: {} · {} ms.", region.name, ms))
    }

    fn account_lines(&self) -> Vec<(&'static str, String)> {
        let mut lines = Vec::new();
        if !self.user.is_empty() {
            lines.push((tr!("Account", "Cuenta"), self.user.clone()));
        }
        if !self.provider.is_empty() {
            lines.push((tr!("Signed in through", "Sesión iniciada con"), self.provider.clone()));
        }
        let Some(plan) = &self.plan else {
            lines.push((tr!("Membership", "Membresía"), tr!("Not known yet", "Aún no se conoce").to_owned()));
            return lines;
        };
        lines.push((tr!("Membership", "Membresía"), plan.tier_name()));
        match (plan.unlimited, plan.hours) {
            (true, _) => lines.push((tr!("Play time", "Tiempo de juego"), tr!("Unlimited", "Ilimitado").to_owned())),
            (false, Some((left, total))) => lines.push((
                tr!("Play time left", "Tiempo de juego restante"),
                trf!("{left:.0} of {total:.0} hours", "{left:.0} de {total:.0} horas"),
            )),
            (false, None) => {}
        }
        if let Some(ends) = &plan.period_ends {
            lines.push((tr!("This period ends", "Este periodo termina"), ends.clone()));
        }
        let best = best_pictures(&plan.sizes);
        if !best.is_empty() {
            lines.push((tr!("Best picture", "Mejor imagen"), best));
        }
        if let Some((used, size)) = plan.storage {
            lines.push((tr!("Game storage", "Almacenamiento de juegos"), trf!("{used:.0} of {size:.0} GB used", "{used:.0} de {size:.0} GB usados")));
        }
        lines
    }

    /// Whether games may vibrate the controller.
    pub fn vibration(&self) -> bool {
        self.stream_settings.vibration
    }

    fn setting_value(&self, row: SettingRow) -> String {
        let s = &self.stream_settings;
        match row {
            SettingRow::Diagnostics => tr!("Create a report", "Crear un informe").to_owned(),
            SettingRow::VibrationTest => tr!("Vibrate now", "Vibrar ahora").to_owned(),
            SettingRow::Language => s.language.name().to_owned(),
            SettingRow::Buttons => {
                let (_, english, spanish) = hints::CHOICES.iter().find(|(value, ..)| *value == s.buttons).unwrap_or(&hints::CHOICES[0]);
                tr!(*english, *spanish).to_owned()
            }
            SettingRow::Resolution => settings::RESOLUTIONS
                .iter()
                .find(|(value, _)| *value == s.resolution)
                .map_or_else(|| s.resolution.clone(), |(_, label)| (*label).to_owned()),
            SettingRow::FrameRate => format!("{} fps", s.fps),
            SettingRow::Bitrate => format!("{} Mbps", s.max_bitrate_mbps),
            SettingRow::Codec => settings::CODECS
                .iter()
                .find(|(value, _)| *value == s.codec)
                .map_or_else(|| s.codec.clone(), |(_, label)| (*label).to_owned()),
            SettingRow::Hdr => match (s.hdr, s.ten_bit) {
                (false, false) => tr!("Off", "Desactivado"),
                (false, true) => tr!("Off, 10-bit colour", "Desactivado, 10 bits"),
                (true, false) => tr!("On", "Activado"),
                (true, true) => tr!("On, 10-bit always", "Activado, siempre 10 bits"),
            }
            .to_owned(),
            SettingRow::Player => player_label(&s.player).to_owned(),
            SettingRow::Region => {
                let chosen = self.provider_id().map(|idp| s.region(&idp).to_owned()).unwrap_or_default();
                let ping = |r: &Region| r.ping_ms.map_or_else(String::new, |ms| format!(" · {ms} ms"));
                self.regions.iter().find(|r| r.url == chosen).map_or_else(|| tr!("Automatic", "Automática").to_owned(), |r| format!("{}{}", r.name, ping(r)))
            }
            SettingRow::Launcher => if s.big_picture { "Big Picture" } else { tr!("Desktop", "Escritorio") }.to_owned(),
            SettingRow::TvGameMode => (if s.tv_game_mode { tr!("On", "Activado") } else { tr!("Off", "Desactivado") }).to_owned(),
            SettingRow::Vibration => (if s.vibration { tr!("On", "Activado") } else { tr!("Off", "Desactivado") }).to_owned(),
        }
    }

    /// Steps the row's value; `wrap` lets OK and clicks cycle past the last choice.
    fn change_setting(&mut self, row: SettingRow, forward: bool, wrap: bool) {
        fn next<T: PartialEq + Copy>(choices: &[T], current: T, forward: bool, wrap: bool) -> T {
            let stepped = settings::step(choices, current, forward);
            if wrap && stepped == current { choices[0] } else { stepped }
        }
        let provider = self.provider_id();
        let before = self.stream_settings.clone();
        let s = &mut self.stream_settings;
        match row {
            SettingRow::Diagnostics | SettingRow::VibrationTest => return,
            SettingRow::Language => {
                s.language = next(&Language::ALL, s.language, forward, wrap);
                lang::set(s.language);
            }
            SettingRow::Resolution => {
                let values = s.resolutions();
                s.resolution = next(&values, s.resolution.as_str(), forward, wrap).to_owned();
            }
            SettingRow::FrameRate => s.fps = next(&s.frame_rates(), s.fps, forward, wrap),
            SettingRow::Bitrate => s.max_bitrate_mbps = next(&s.bitrates(), s.max_bitrate_mbps, forward, wrap),
            SettingRow::Codec => {
                let values = settings::codecs();
                s.codec = next(&values, s.codec.as_str(), forward, wrap).to_owned();
                s.hdr &= s.codec == "h265";
                s.ten_bit &= s.codec == "h265";
            }
            SettingRow::Hdr => {
                let choices = [(false, false), (false, true), (true, false), (true, true)];
                (s.hdr, s.ten_bit) = next(&choices, (s.hdr, s.ten_bit), forward, wrap);
                if s.hdr || s.ten_bit {
                    s.codec = "h265".into();
                }
            }
            SettingRow::Player => {
                s.player = next(&settings::PLAYERS, s.player.as_str(), forward, wrap).to_owned();
            }
            SettingRow::Region => {
                let Some(provider) = provider else { return };
                let urls: Vec<&str> = std::iter::once("").chain(self.regions.iter().map(|r| r.url.as_str())).collect();
                let chosen = next(&urls, s.region(&provider), forward, wrap).to_owned();
                s.regions.insert(provider, chosen);
            }
            SettingRow::Launcher => s.big_picture = !s.big_picture,
            SettingRow::TvGameMode => s.tv_game_mode = next(&[false, true], s.tv_game_mode, forward, wrap),
            SettingRow::Vibration => s.vibration = next(&[false, true], s.vibration, forward, wrap),
            SettingRow::Buttons => {
                let values: Vec<&str> = hints::CHOICES.iter().map(|(value, ..)| *value).collect();
                s.buttons = next(&values, s.buttons.as_str(), forward, wrap).to_owned();
            }
        }
        self.stream_settings.fit_to_decoder();
        // At either end of its choices nothing changed, and nothing is saved.
        if self.stream_settings == before {
            return;
        }
        // What a membership lowered stays as the user chose it, for an account that includes it:
        // only the row changed here is saved as shown.
        let mut saved = self.stream_settings.clone();
        let chosen = self.load_settings();
        if !matches!(row, SettingRow::Resolution | SettingRow::FrameRate) {
            saved.resolution = chosen.resolution;
            saved.fps = chosen.fps;
        }
        if let Err(error) = saved.save(&self.account_settings_path()) {
            eprintln!("saving settings: {error}");
        }
        // The language and the buttons are the TV's, for every account and before signing in.
        if matches!(row, SettingRow::Language | SettingRow::Buttons) {
            let mut shared = StreamSettings::load(&self.settings_path);
            shared.language = self.stream_settings.language;
            shared.buttons = self.stream_settings.buttons.clone();
            if let Err(error) = shared.save(&self.settings_path) {
                eprintln!("saving settings: {error}");
            }
        }
    }

    /// The rows of the section shown.
    fn settings_rows(&self) -> &'static [SettingRow] {
        self.settings_tab.rows()
    }

    /// LB or RB in Settings: the next or the previous section, from its tabs or any row.
    fn settings_section(&mut self, forward: bool) {
        let tab = settings::step(&SettingsTab::ALL, self.settings_tab, forward);
        if tab != self.settings_tab {
            self.settings_tab = tab;
            self.settings_focus = 0;
            self.settings_on_tabs |= tab.rows().is_empty();
            self.dirty = true;
        }
    }

    fn settings_nav(&mut self, nav: Nav) {
        let rows = self.settings_rows();
        if nav == Nav::Back {
            self.screen = Screen::Library;
            // Descriptions and genres come from the service in the language asked for.
            if self.commands.is_some() && self.library_language != lang::current() {
                self.act(Action::RetryLibrary);
            }
            return;
        }
        if self.settings_on_tabs {
            let tabs = SettingsTab::ALL;
            match nav {
                Nav::Left | Nav::Right => {
                    self.settings_tab = settings::step(&tabs, self.settings_tab, nav == Nav::Right);
                    self.settings_focus = 0;
                }
                Nav::Down | Nav::Select if !rows.is_empty() => {
                    self.settings_on_tabs = false;
                    self.settings_focus = 0;
                }
                _ => {}
            }
            return;
        }
        let focus = self.settings_focus.min(rows.len().saturating_sub(1));
        let Some(&row) = rows.get(focus) else {
            self.settings_on_tabs = true;
            return;
        };
        match (row, nav) {
            (SettingRow::Diagnostics, Nav::Select | Nav::Right) => return self.open_diagnostics(),
            (SettingRow::VibrationTest, Nav::Select) => {
                self.rumble_test = true;
                return;
            }
            (row, Nav::Left | Nav::Right) if row.opens() => return,
            _ => {}
        }
        match nav {
            Nav::Up if focus == 0 => self.settings_on_tabs = true,
            Nav::Up => self.settings_focus = focus - 1,
            Nav::Down => self.settings_focus = (focus + 1).min(rows.len() - 1),
            Nav::Left => self.change_setting(row, false, false),
            Nav::Right => self.change_setting(row, true, false),
            Nav::Select => self.change_setting(row, true, true),
            Nav::Back => {}
        }
    }

    fn draw_settings(&mut self, window: &mut Window) {
        let tab = self.settings_tab;
        let rows = tab.rows();
        let on_tabs = self.settings_on_tabs || rows.is_empty();
        let focus = self.settings_focus.min(rows.len().saturating_sub(1));
        let values: Vec<String> = rows.iter().map(|&row| self.setting_value(row)).collect();
        let account = if tab == SettingsTab::Account { self.account_lines() } else { Vec::new() };
        // Which sign-in provider the session uses (a service name such as "NVIDIA" or "Digevo"),
        // so the user can confirm on the TV they are on their alliance partner. No account data.
        // Kept out of the launch scope, which the core matches by exact equality.
        let provider = self.provider.clone();
        let player = self.stream_settings.player.clone();
        let lowest_ping_note = self.lowest_ping_note();
        let vibration_note = vibration_note(self.pad_vibrates.values().copied());
        let p = &mut self.painter;
        p.text(window, tr!("Settings", "Configuración"), MARGIN, 64.0, 48.0, TEXT, true, Align::Left);
        if !provider.is_empty() {
            p.text(window, &trf!("Signed in through {provider}", "Sesión iniciada con {provider}"), CANVAS_W - MARGIN, 72.0, 28.0, DIM, false, Align::Right);
        }
        let hint: Hints = if on_tabs {
            tr!(
                &[(Key::LeftRight, "Section"), (Key::Down, "Choose"), (Key::Back, "Exit")],
                &[(Key::LeftRight, "Sección"), (Key::Down, "Elegir"), (Key::Back, "Salir")]
            )
        } else {
            tr!(
                &[(Key::LeftRight, "Change"), (Key::Pages, "Section"), (Key::Up, "Sections"), (Key::Back, "Exit")],
                &[(Key::LeftRight, "Cambiar"), (Key::Pages, "Sección"), (Key::Up, "Secciones"), (Key::Back, "Salir")]
            )
        };
        footer(p, window, hint);

        // The section bar: one pill, the chosen section lit; green while the bar has the focus.
        let all = Rect::new(settings_tab_rect(0).x - 8.0, TABS_Y - 8.0, TAB_W * SettingsTab::ALL.len() as f32 + 16.0, TAB_H + 16.0);
        p.round_rect(window, all, (TAB_H + 16.0) / 2.0, PANEL);
        for (index, each) in SettingsTab::ALL.iter().enumerate() {
            let rect = settings_tab_rect(index);
            let chosen = *each == tab;
            if chosen {
                p.round_rect(window, rect, TAB_H / 2.0, if on_tabs { ACCENT } else { BUTTON });
            }
            let color = match (chosen, on_tabs) {
                (true, true) => ON_ACCENT,
                (true, false) => TEXT,
                _ => DIM,
            };
            p.text(window, each.label(), rect.x + rect.w / 2.0, rect.y + 17.0, 30.0, color, true, Align::Center);
        }

        let mut below = SETTINGS_TOP;
        for (slot, (row, value)) in rows.iter().zip(&values).enumerate() {
            let rect = settings_row_rect(slot);
            let focused = !on_tabs && slot == focus;
            if focused {
                p.halo(window, rect, 16.0, 4.0, ACCENT);
            }
            p.round_rect(window, rect, 16.0, if focused { BUTTON } else { PANEL });
            p.text(window, row.label(), rect.x + 40.0, rect.y + 19.0, 32.0, TEXT, true, Align::Left);
            let (value_x, half) = settings_value_span(rect, p.text_width(value, 32.0, true));
            if focused && !row.opens() {
                p.text(window, "‹", value_x - half, rect.y + 14.0, 36.0, ACCENT, true, Align::Center);
                p.text(window, "›", value_x + half, rect.y + 14.0, 36.0, ACCENT, true, Align::Center);
            }
            let value = p.fit(value, 32.0, true, 2.0 * half - 60.0);
            let shown = if row.opens() && focused { format!("{value}  ›") } else { value };
            p.text(window, &shown, value_x, rect.y + 19.0, 32.0, if focused { TEXT } else { DIM }, true, Align::Center);
            below = rect.y + rect.h;
        }
        for (slot, (label, value)) in account.iter().enumerate() {
            let rect = settings_row_rect(slot);
            p.round_rect(window, rect, 16.0, PANEL);
            p.text(window, label, rect.x + 40.0, rect.y + 19.0, 32.0, DIM, false, Align::Left);
            let color = if *label == tr!("Membership", "Membresía") { ACCENT } else { TEXT };
            let value = p.fit(value, 32.0, true, rect.w * 0.6);
            p.text(window, &value, rect.x + rect.w - 40.0, rect.y + 19.0, 32.0, color, true, Align::Right);
            below = rect.y + rect.h;
        }

        let help_y = below + 36.0;
        if tab == SettingsTab::Account {
            p.paragraph(window, tr!("Settings only offer the picture sizes and frame rates your membership includes.", "Configuración solo ofrece los tamaños de imagen y cuadros por segundo que incluye tu membresía."), Rect::new(MARGIN, help_y, SETTINGS_W, 120.0), 28.0, DIM, Align::Left);
        } else if !on_tabs {
            let row = rows[focus];
            let help = if row == SettingRow::Player { player_help(&player) } else { row.help() };
            let used = p.paragraph(window, help, Rect::new(MARGIN, help_y, SETTINGS_W, 160.0), 28.0, DIM, Align::Left);
            if row == SettingRow::VibrationTest && let Some(note) = vibration_note {
                p.text(window, note, MARGIN, help_y + used + 24.0, 28.0, WARN, false, Align::Left);
            }
            if !row.opens() && row != SettingRow::Language {
                let mut note = tr!("Changes apply to the next game you start.", "Los cambios se aplican al próximo juego que inicies.").to_owned();
                if row == SettingRow::Region && let Some(lowest) = &lowest_ping_note {
                    note = format!("{lowest} {note}");
                }
                p.text(window, &note, MARGIN, help_y + used + 24.0, 28.0, TEXT, false, Align::Left);
            }
        }
        let version = update::version_text();
        p.text(window, &version, MARGIN, 1020.0, 26.0, DIM, false, Align::Left);
        if let Some(newest) = self.releases.first() {
            let x = MARGIN + p.text_width(&version, 26.0, false);
            p.text(window, &trf!("  ·  {} is available", "  ·  {} está disponible", newest.version), x, 1020.0, 26.0, ACCENT, false, Align::Left);
        }
    }
}

struct MenuLayout {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    buttons_y: f32,
}

/// NVIDIA and any alliance partners (regional operators such as Digevo) the core discovered, after
/// the accounts already saved on this TV. `problem` says what went wrong and offers a retry.
fn provider_menu(
    providers: &[ProviderChoice],
    saved: &[SavedAccount],
    problem: Option<&str>,
    adding: bool,
) -> Menu {
    let pick = |idp: &str| Action::Provider(ProviderAnswer::Pick(idp.to_owned()));
    let message = match problem {
        Some(reason) => trf!("{reason} Choose how to continue.", "{reason} Elige cómo continuar."),
        None => tr!("Sign in with NVIDIA, or with the regional operator you subscribe through.", "Inicia sesión con NVIDIA o con el operador regional de tu suscripción.").to_owned(),
    };
    let mut items: Vec<(String, Action)> = saved
        .iter()
        .map(|account| (trf!("Continue as {}", "Continuar como {}", account.label()), Action::Provider(ProviderAnswer::Saved(account.user_id.clone()))))
        .collect();
    items.extend(providers.iter().map(|provider| (provider.display_name.clone(), pick(&provider.idp_id))));
    if problem.is_some() {
        items.push((tr!("Reload the list", "Recargar la lista").into(), Action::Provider(ProviderAnswer::Retry)));
    }
    let back = if adding {
        items.push((tr!("Cancel", "Cancelar").into(), Action::Provider(ProviderAnswer::Cancel)));
        Action::Provider(ProviderAnswer::Cancel)
    } else {
        Action::Exit
    };
    Menu::new(tr!("Choose how to sign in", "Elige cómo iniciar sesión"), message, items, back)
}

fn leave_sign_in_menu() -> Menu {
    Menu::new(
        tr!("Stop signing in?", "¿Dejar de iniciar sesión?"),
        "",
        vec![
            (tr!("Keep waiting", "Seguir esperando").into(), Action::CloseMenu),
            (tr!("Back to the sign-in options", "Volver a las opciones").into(), Action::CancelSignIn),
            (tr!("Exit", "Salir").into(), Action::Exit),
        ],
        Action::CloseMenu,
    )
}

fn notice_menu(title: &str, message: String) -> Menu {
    Menu::new(title, message, vec![("OK".into(), Action::CloseMenu)], Action::CloseMenu)
}

fn conflict_menu(running: &str, wanted: &str) -> Menu {
    Menu::new(
        tr!("A session is already running", "Ya hay una sesión abierta"),
        trf!("{running} is still running on your account. Pick up where you left off, or end it and play {wanted}.", "{running} sigue abierto en tu cuenta. Continúa donde lo dejaste, o ciérralo y juega {wanted}."),
        vec![
            (trf!("Resume {running}", "Continuar {running}"), Action::Takeover(Takeover::Resume)),
            (trf!("End it and play {wanted}", "Cerrarlo y jugar {wanted}"), Action::Takeover(Takeover::Replace)),
            (tr!("Cancel", "Cancelar").into(), Action::Takeover(Takeover::Cancel)),
        ],
        Action::Takeover(Takeover::Cancel),
    )
}

fn sign_out_menu(user: &str, others: bool) -> Menu {
    let who = if user.is_empty() { String::new() } else { trf!("You're signed in as {user}. ", "Iniciaste sesión como {user}. ") };
    let then = if others {
        tr!("Your other saved account takes over. To use this one again, you'll sign in with a code on your phone.", "Se usará tu otra cuenta guardada. Para volver a esta, iniciarás sesión con un código en tu celular.")
    } else {
        tr!("To play again, you'll sign in with a code on your phone, with this or another account.", "Para volver a jugar, iniciarás sesión con un código en tu celular, con esta u otra cuenta.")
    };
    Menu::new(
        tr!("Sign out?", "¿Cerrar sesión?"),
        format!("{who}{then}"),
        vec![(tr!("Sign out", "Cerrar sesión").into(), Action::SignOut), (tr!("Cancel", "Cancelar").into(), Action::CloseMenu)],
        Action::CloseMenu,
    )
}

fn exit_menu() -> Menu {
    Menu::new(
        tr!("Exit GeForce NOW?", "¿Salir de GeForce NOW?"),
        "",
        vec![(tr!("Exit", "Salir").into(), Action::Exit), (tr!("Cancel", "Cancelar").into(), Action::CloseMenu)],
        Action::CloseMenu,
    )
}

/// The statistics panel's rows: label, value, and whether the value is worth a warning colour.
fn stats_rows(profile: Option<&Profile>, stats: Option<&Stats>) -> Vec<(&'static str, String, bool)> {
    fn number(value: Option<f64>, decimals: usize, unit: &str) -> String {
        value.map_or_else(|| "–".to_owned(), |v| format!("{v:.decimals$} {unit}"))
    }
    let stats = stats.copied().unwrap_or_default();
    let mut rows = Vec::new();
    if let Some(profile) = profile {
        let mut stream = profile.resolution.replace('x', "×");
        if let Some(fps) = profile.fps {
            stream.push_str(&format!(" · {fps} fps"));
        }
        if !profile.codec.is_empty() {
            stream.push_str(&format!(" · {}", profile.codec));
        }
        if profile.hdr {
            stream.push_str(" · HDR");
        } else if profile.ten_bit {
            stream.push_str(" · 10-bit");
        }
        rows.push((tr!("Stream", "Video"), stream, false));
        let server = [profile.server.as_str(), profile.gpu.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>();
        if !server.is_empty() {
            rows.push((tr!("Server", "Servidor"), server.join(" · "), false));
        }
    }
    match stats.picture {
        // The TV's own counts: what arrives is not always what it shows.
        Some(picture) => {
            rows.push((tr!("Frames arriving", "Cuadros que llegan"), number(stats.fps, 0, "fps"), false));
            let short = stats.fps.is_some_and(|fps| f64::from(picture.shown) + 2.0 < fps);
            rows.push((tr!("Frames the TV shows", "Cuadros que muestra la TV"), format!("{} fps", picture.shown), short));
            rows.push((tr!("Late frames", "Cuadros tarde"), format!("{} /s", picture.late + picture.dropped), picture.late + picture.dropped > 2));
        }
        None => rows.push((tr!("Frame rate", "Cuadros por segundo"), number(stats.fps, 1, "fps"), false)),
    }
    let mut bitrate = number(stats.bitrate_mbps, 1, "Mbps");
    if let (Some(_), Some(max)) = (stats.bitrate_mbps, profile.and_then(|p| p.max_bitrate_mbps)) {
        bitrate = format!("{} / {max:.0} Mbps", number(stats.bitrate_mbps, 1, "").trim_end());
    }
    rows.push(("Bitrate", bitrate, false));
    rows.push(("Ping", number(stats.ping_ms, 0, "ms"), stats.ping_ms.is_some_and(|ms| ms > 50.0)));
    // Shown once a controller is used: how long the app held each press before sending it.
    if let Some((average, max)) = stats.input_delay_ms {
        let value = trf!("{average:.1} ms · max {max:.0} ms", "{average:.1} ms · máx. {max:.0} ms");
        rows.push((tr!("Controller delay", "Retraso del mando"), value, average > 20.0));
    }
    rows.push((tr!("Jitter", "Variación"), number(stats.jitter_ms, 1, "ms"), stats.jitter_ms.is_some_and(|ms| ms > 10.0)));
    rows.push((tr!("Packet loss", "Paquetes perdidos"), number(stats.loss_percent, 1, "%"), stats.loss_percent.is_some_and(|p| p >= 1.0)));
    // On the TV this only times handing the frame over; the decoding is part of the display lag.
    if stats.display_lag_ms.is_none() {
        rows.push((tr!("Decode", "Decodificación"), number(stats.decode_ms, 1, "ms"), false));
    }
    if TV || stats.display_lag_ms.is_some() {
        let lag = stats.display_lag_ms.map(|ms| ms as f64);
        rows.push((tr!("Display lag", "Retraso de pantalla"), number(lag, 0, "ms"), lag.is_some_and(|ms| ms > 100.0)));
    }
    rows
}

fn brand(p: &mut Painter, window: &mut Window) {
    p.text(window, "GeForce NOW", MARGIN, 64.0, 48.0, TEXT, true, Align::Left);
}

/// How to reach the menu during a stream, for the device in hand. Statistics and the keyboard are
/// in the menu; a remote with colour keys has them on Red and Green too.
fn stream_hint() -> &'static str {
    match hints::current() {
        hints::Glyphs::Xbox => tr!("Xbox button: menu, with statistics and the keyboard", "Botón Xbox: menú, con estadísticas y teclado"),
        hints::Glyphs::PlayStation => tr!("PS button: menu, with statistics and the keyboard", "Botón PS: menú, con estadísticas y teclado"),
        hints::Glyphs::Remote if hints::colour_keys() => {
            tr!("Back: menu  ·  Red: statistics  ·  Green: keyboard", "Atrás: menú  ·  Rojo: estadísticas  ·  Verde: teclado")
        }
        hints::Glyphs::Remote => tr!("Back: menu, with statistics and the keyboard", "Atrás: menú, con estadísticas y teclado"),
    }
}

fn footer(p: &mut Painter, window: &mut Window, hints: Hints) {
    hints::draw(p, window, hints, CANVAS_W - MARGIN, 1020.0, 26.0, DIM);
}

/// Eight dots chasing round a circle.
fn spinner(p: &mut Painter, window: &mut Window, cx: f32, cy: f32, t: f32) {
    let head = (t * 10.0) as usize;
    for i in 0..8usize {
        let angle = i as f32 / 8.0 * std::f32::consts::TAU;
        let age = (head + 8 - i % 8) % 8;
        let alpha = (255 - age * 28) as u8;
        let (x, y) = (cx + 30.0 * angle.cos(), cy + 30.0 * angle.sin());
        p.round_rect(window, Rect::new(x - 6.0, y - 6.0, 12.0, 12.0), 6.0, [ACCENT[0], ACCENT[1], ACCENT[2], alpha]);
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_vibration_test_says_when_nothing_can_vibrate() {
        assert!(vibration_note([].into_iter()).is_some());
        assert!(vibration_note([false].into_iter()).is_some());
        assert_ne!(vibration_note([].into_iter()), vibration_note([false].into_iter()));
        assert_eq!(vibration_note([false, true].into_iter()), None);
    }

    #[test]
    fn a_long_value_pushes_the_arrows_apart_instead_of_being_cut() {
        let row = Rect::new(80.0, 300.0, 1760.0, 74.0);
        let right = row.x + row.w;
        // Short values keep the place every row has.
        assert_eq!(settings_value_span(row, 200.0), (right - 330.0, SETTINGS_ARROW));
        // A long one: › stays put, the centre moves left, the room grows with it.
        let (centre, half) = settings_value_span(row, 600.0);
        assert_eq!(centre + half, right - 100.0);
        assert_eq!(half, 350.0);
        assert!(2.0 * half - 60.0 >= 600.0);
        // Never into the label's room.
        let (centre, half) = settings_value_span(row, 5000.0);
        assert!(centre - half >= row.x + SETTINGS_LABEL_W);
    }

    #[test]
    fn a_game_starts_in_a_listed_region_or_with_automatic() {
        let region = |name: &str, url: &str, ping: Option<u32>| Region { name: name.into(), url: url.into(), ping_ms: ping };
        let listed = [region("North", "https://north/", Some(18)), region("West", "https://west/", Some(85))];
        assert_eq!(launch_region("https://west/", &listed), "https://west/");
        assert_eq!(launch_region("", &listed), "");
        // No longer listed: the service chooses.
        assert_eq!(launch_region("https://gone/", &listed), "");
        // Anything else saved that is no listed address: the service chooses.
        assert_eq!(launch_region("nearest", &listed), "");
        // The list did not arrive: the saved region stands.
        assert_eq!(launch_region("https://west/", &[]), "https://west/");
    }
    use super::*;

    #[test]
    fn a_long_menu_scrolls_with_the_focus() {
        let items = (0..14).map(|i| (i.to_string(), Action::CloseMenu)).collect();
        let mut menu = Menu::new("", "", items, Action::CloseMenu);
        let state = |menu: &Menu| (menu.first, menu.focus);
        (0..7).for_each(|_| menu.step(true));
        assert_eq!(state(&menu), (0, 7));
        menu.step(true);
        assert_eq!(state(&menu), (1, 8));
        (0..20).for_each(|_| menu.step(true));
        assert_eq!(state(&menu), (6, 13));
        (0..7).for_each(|_| menu.step(false));
        assert_eq!(state(&menu), (6, 6));
        menu.step(false);
        assert_eq!(state(&menu), (5, 5));
    }
}
