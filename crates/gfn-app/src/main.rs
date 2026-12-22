//! GeForce NOW for LG webOS.
//!
//!     gfn-app [--core PATH] [--data-dir DIR] [--codec C] [--max-bitrate MBPS] [--verbose]
//!             [--language en|es] [--buttons auto|xbox|playstation|remote]
//!             [--screenshot FILE.png [--screenshot-after SECONDS]] [--preview SCREEN]
//!             [--window WxH]
//!
//! `--screenshot` and `--preview` are developer aids: save one drawn frame and exit; show one
//! screen with sample data and no core. `--window` sizes the simulator's window (1280x720 unless
//! given); with `--screenshot` it is the screenshot's size, any size: 1920x1080 draws exactly
//! what the TV does, 3840x2160 at twice that.
//!
//! On the TV the picture goes to the Starfish video plane beneath a transparent fullscreen
//! window and the UI is drawn on that window; in the desktop simulator (`--features sim`) the
//! picture is decoded on the host and drawn into the window under the UI.
//!
//! The main thread owns SDL: it pumps events, routes them to the UI or the stream, and draws only
//! when something changed. Core calls and the engine block, so they run on worker threads that
//! report back through [`Update`]s.

mod account;
mod applog;
mod art;
mod bluetooth;
mod crash;
mod diagnostics;
mod gfx;
mod install;
mod lang;
mod qr;
mod release;
mod sandbox;
mod screensaver;
mod session;
mod settings;
mod ui;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SendError, Sender, channel};

use gfn_input::evdev::PadEvent;
use gfn_input::{InputCapture, Pointer};
use gfn_sdl::{Audio, GameController, InputEvent, SystemCursors};
use gfn_sink::{SinkBackend, create_runtime};

pub const TV: bool = cfg!(all(target_os = "linux", target_arch = "arm"));

/// The main loop's sleep during a TV stream: the controller keepalive interval.
const STREAM_WAIT_MS: u32 = 100;
/// How often the TV's main loop looks at SDL while it waits on the controllers instead. The TV's
/// SDL (2.0.4) waits in steps of 10 ms whatever it is woken by, which held each controller event
/// 5 ms on average; the controllers' own queue wakes the loop at once.
const SDL_LOOK_EVERY: std::time::Duration = std::time::Duration::from_millis(10);
/// The Magic Remote's pointer hides after this long without motion; LG's SDL defaults to five
/// minutes, which leaves it over the library while browsing with the arrow keys or a pad.
const CURSOR_SLEEP_MS: &str = "3000";

pub enum Update {
    Account(account::Progress),
    Art { url: String, pixels: Option<art::Pixels> },
    Bluetooth(bluetooth::Snapshot),
    /// Published releases newer than this build, newest first, and whether the app can install them.
    Releases { newer: Vec<release::Release>, installable: bool },
    /// The update being installed.
    Install(install::Progress),
    Session(session::Progress),
}

/// The UI thread's inbox. Each send also wakes the main loop, which can then sleep for long
/// stretches during a stream instead of polling the channel.
#[derive(Clone)]
pub struct Updates {
    tx: Sender<Update>,
    waker: Option<gfn_sdl::Waker>,
}

impl Updates {
    pub fn new(tx: Sender<Update>, waker: Option<gfn_sdl::Waker>) -> Self {
        Self { tx, waker }
    }

    pub fn send(&self, update: Update) -> Result<(), SendError<Update>> {
        self.tx.send(update)?;
        if let Some(waker) = self.waker {
            waker.wake();
        }
        Ok(())
    }
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

/// The simulator's window; the TV's is always its 1920x1080 panel.
fn window_size(args: &[String]) -> Result<Option<(u32, u32)>, String> {
    let Some(text) = flag(args, "--window") else { return Ok(None) };
    let size = text.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let size = size.filter(|&(w, h): &(u32, u32)| w > 0 && h > 0);
    size.map(Some).ok_or_else(|| format!("--window {text}: expected WIDTHxHEIGHT, e.g. 1920x1080"))
}

fn config(args: &[String]) -> Result<account::Config, String> {
    let core = match flag(args, "--core") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("opennow-core"),
    };
    if !core.is_file() {
        return Err(format!("{}: no opennow-core there (use --core)", core.display()));
    }
    let data_dir = match flag(args, "--data-dir") {
        Some(dir) => PathBuf::from(dir),
        None => default_data_dir()?,
    };
    let verbose = args.iter().any(|a| a == "--verbose");
    Ok(account::Config { core, data_dir, verbose })
}

/// The saved streaming settings, with `--codec`, `--max-bitrate`, `--language` and `--buttons`
/// overriding them for this run.
fn stream_settings(args: &[String], path: &std::path::Path) -> Result<settings::StreamSettings, String> {
    let mut stream = settings::StreamSettings::load(path);
    if let Some(codec) = flag(args, "--codec") {
        stream.codec = codec.to_owned();
    }
    if let Some(value) = flag(args, "--max-bitrate") {
        stream.max_bitrate_mbps = value.parse().map_err(|_| format!("--max-bitrate {value}: not a whole number"))?;
    }
    if let Some(code) = flag(args, "--language") {
        stream.language = lang::Language::from_code(code).ok_or_else(|| format!("--language {code}: expected en or es"))?;
    }
    if let Some(buttons) = flag(args, "--buttons") {
        if !ui::hints::CHOICES.iter().any(|(value, ..)| *value == buttons) {
            return Err(format!("--buttons {buttons}: expected auto, xbox, playstation or remote"));
        }
        stream.buttons = buttons.to_owned();
    }
    lang::set(stream.language);
    Ok(stream)
}

/// The installed package's id: ACB binds the video plane to it, and it names the data directory.
/// webOS runs a native app from `.../usr/palm/applications/<id>/`.
fn app_id() -> String {
    std::env::var("APPID").ok().filter(|id| !id.is_empty()).unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.file_name()?.to_str()?.to_owned()))
            .filter(|_| TV)
            .unwrap_or_else(|| "io.github.gfnwebos".into())
    })
}

/// Sign-in and caches must outlive reinstalls, so on the TV they live beside the app install,
/// not inside it (appinstalld replaces the app directory wholesale, and `$HOME` is that directory).
/// The app jail mounts `/media/developer` read-write; the first candidate that takes a write wins.
fn default_data_dir() -> Result<PathBuf, String> {
    if TV {
        let id = app_id();
        let candidates = [
            PathBuf::from(format!("/media/developer/{id}-data")),
            PathBuf::from(format!("/media/developer/temp/{id}-data")),
            PathBuf::from(format!("/tmp/{id}-data")),
        ];
        return candidates
            .iter()
            .find(|dir| writable(dir))
            .cloned()
            .ok_or_else(|| format!("no writable data directory among {candidates:?}"));
    }
    let home = std::env::var("HOME").map_err(|_| "HOME is not set; pass --data-dir")?;
    Ok(PathBuf::from(home).join(".local/share/gfn-webos"))
}

fn writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(".write-test");
    let ok = std::fs::create_dir_all(dir).is_ok() && std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(probe);
    ok
}

/// A launched TV app's stdout and stderr go nowhere readable. They go to the app's log on the
/// TV's storage ([`applog`]), with `/tmp/<app id>.log` (the jail's `/tmp` is the host's) pointing
/// to it; if the storage takes no file, to `/tmp` alone, as before.
fn redirect_output_on_tv(args: &[String]) {
    if !TV {
        return;
    }
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn dup2(old: i32, new: i32) -> i32;
    }
    fn redirect(log: &std::fs::File) {
        unsafe {
            dup2(log.as_raw_fd(), 1);
            dup2(log.as_raw_fd(), 2);
        }
    }
    let tmp = PathBuf::from(format!("/tmp/{}.log", app_id()));
    let data_dir = flag(args, "--data-dir").map(PathBuf::from).or_else(|| default_data_dir().ok());
    let logs = data_dir.map(|dir| applog::dir(&dir));
    match logs.as_deref().and_then(applog::start) {
        Some(log) => {
            redirect(&log);
            let logs = logs.unwrap_or_default();
            let _ = std::fs::remove_file(&tmp);
            let _ = std::os::unix::fs::symlink(logs.join("run-0.log"), &tmp);
            applog::watch(logs, redirect);
        }
        None => {
            if let Ok(log) = std::fs::File::create(&tmp) {
                redirect(&log);
            }
        }
    }
    // native/starfish.c's pipeline, callback and video-plane diagnostics, into the same log.
    gfn_starfish::open_event_log(None);
}

fn main() {
    if TV {
        // Without it webOS keeps BACK for itself and shows the launcher bar. Read when SDL starts.
        // SAFETY: no other thread exists yet.
        unsafe { std::env::set_var("SDL_WEBOS_ACCESS_POLICY_KEYS_BACK", "true") };
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    redirect_output_on_tv(&args);
    crash::install();
    if let Err(error) = run(&args) {
        eprintln!("gfn-app: {error}");
        std::process::exit(1);
    }
}

/// Reads the TV's `sdkVersion` (4.10.0 on webOS 4.10, 8.x on webOS 23) and passes its major
/// number to the video pipeline, and to `file` for the next runs. Without it the pipeline goes by
/// the video plane it finds.
fn tell_the_webos_version(file: &std::path::Path) {
    let keys = serde_json::json!({"keys": ["sdkVersion"]});
    match gfn_luna::request("luna://com.webos.service.tv.systemproperty/getSystemInfo", &keys, std::time::Duration::from_secs(5)) {
        Ok(info) => {
            let version = info["sdkVersion"].as_str().unwrap_or_default();
            match webos_major(version) {
                Some(major) => {
                    println!("webOS: sdk {version}, callbacks in webOS {} numbering", if major >= 5 { 5 } else { 4 });
                    gfn_starfish::set_webos_major(major);
                    gfn_sink::set_fast_1440p(settings::plays_1440p_as_4k(major));
                    let known = std::fs::read_to_string(file).unwrap_or_default();
                    if known != major.to_string()
                        && let Err(error) = std::fs::write(file, major.to_string())
                    {
                        eprintln!("{}: {error}", file.display());
                    }
                }
                None => eprintln!("webOS: no version in sdkVersion {version:?}"),
            }
        }
        Err(error) => eprintln!("webOS: system info: {error}"),
    }
}

/// The major number of an `sdkVersion` such as "4.10.0".
fn webos_major(version: &str) -> Option<u32> {
    version.split('.').next()?.trim().parse().ok().filter(|&major| major > 0)
}

fn run(args: &[String]) -> Result<(), String> {
    let config = config(args)?;
    println!("gfn-webos {} {} {}", release::VERSION, release::COMMIT, release::COMMIT_DATE);
    println!("data directory: {}", config.data_dir.display());
    // Whether an earlier run saw this TV report the pictures it shows (gfn_sink::reports_shown).
    let reports_shown = config.data_dir.join("reports-shown-pictures");
    gfn_sink::set_reports_shown(reports_shown.exists());
    // The webOS an earlier run found: the settings are read before the TV says it.
    let webos_file = config.data_dir.join("webos-major");
    if let Some(major) = std::fs::read_to_string(&webos_file).ok().and_then(|text| text.trim().parse().ok()) {
        gfn_sink::set_fast_1440p(settings::plays_1440p_as_4k(major));
    }
    settings::remember_data_dir(&config.data_dir);
    if TV && let Some(file) = settings::picture_modes_file() {
        gfn_luna::picture::restore_left_over(&file);
    }
    if TV {
        gfn_sink::set_hdr_listener(Some(gfn_luna::picture::hdr_on_screen));
    }
    if TV {
        // Which webOS, for how the video pipeline numbers its callbacks; long before a stream.
        std::thread::spawn(move || tell_the_webos_version(&webos_file));
    }
    if TV {
        println!("decodes AV1: {}", settings::tv_decodes_av1());
        // Before SDL, which crashes on these TVs without the device.
        sandbox::repair_if_needed();
    }
    let settings_path = settings::StreamSettings::path(&config.data_dir);
    let stream_settings = stream_settings(args, &settings_path)?;
    let sdl = gfn_sdl::Sdl::init(gfn_sdl::INIT_VIDEO | gfn_sdl::INIT_AUDIO | gfn_sdl::INIT_GAMECONTROLLER)?;
    let mut window = if TV {
        gfn_sdl::Window::open(&sdl, "GeForce NOW", 1920, 1080, true, true)?
    } else {
        let size = window_size(args)?;
        let (w, h) = size.unwrap_or((1280, 720));
        let mut window = gfn_sdl::Window::open(&sdl, "GeForce NOW (simulator)", w, h, false, true)?;
        // The desktop shrinks a window to fit the screen; a screenshot's frame need not fit.
        if let Some((w, h)) = size.filter(|_| flag(args, "--screenshot").is_some()) {
            window.draw_offscreen(w, h)?;
        }
        window
    };
    if TV && !gfn_sdl::set_hint("SDL_WEBOS_CURSOR_SLEEP_TIME", CURSOR_SLEEP_MS) {
        eprintln!("cursor sleep time not taken: {}", gfn_sdl::error());
    }
    let controller_use = screensaver::start(TV, app_id());
    let (backend, frames) = backend(sdl.audio());
    let runtime = create_runtime(Arc::new(backend));
    let mut input = InputCapture::new(runtime.captured_input(), runtime.remote_cursor(), TV);
    let mut controllers: Vec<GameController> = Vec::new();
    // The TV's SDL does not see Bluetooth controllers; there they are read from evdev instead,
    // and SDL's controller events are ignored so a pad it does see is not counted twice.
    let pads = TV.then(|| {
        let waker = gfn_sdl::Waker::new(&sdl);
        gfn_input::evdev::Pads::spawn(move || waker.wake())
    });
    let mut cursors = SystemCursors::new(&sdl);
    let mut pointer = Pointer::Free;

    let quit = Arc::new(AtomicBool::new(false));
    let interrupted = Arc::clone(&quit);
    // Ctrl+C must still release the cloud seat; a second one gives up on that.
    ctrlc::set_handler(move || {
        if interrupted.swap(true, Ordering::Relaxed) {
            std::process::exit(130);
        }
        println!("interrupted; ending the session (Ctrl+C again to exit at once)");
    })
    .map_err(|e| format!("installing the Ctrl+C handler: {e}"))?;

    let (updates_tx, updates) = channel();
    let updates_tx = Updates::new(updates_tx, Some(gfn_sdl::Waker::new(&sdl)));
    let (art_tx, art_rx) = channel();
    let preview = flag(args, "--preview");
    match preview {
        None => {
            account::start(config, art_rx, art_tx.clone(), updates_tx.clone(), Arc::clone(&quit));
            release::start(updates_tx.clone());
        }
        Some(_) => art::spawn_files(art_rx, updates_tx.clone()),
    }
    let bluetooth = bluetooth::start(updates_tx.clone());
    let mut app = ui::App::new(
        gfx::Painter::new(gfx::Fonts::load()?),
        runtime,
        updates_tx,
        art_tx,
        bluetooth,
        (stream_settings, settings_path),
    );
    if let Some(screen) = preview {
        app.preview(screen)?;
    }
    if let Some(path) = flag(args, "--screenshot") {
        let delay = flag(args, "--screenshot-after").and_then(|s| s.parse().ok()).unwrap_or(10.0);
        app.screenshot_after(std::time::Duration::from_secs_f64(delay), PathBuf::from(path));
    }
    let mut video = false;
    // Whether the app is off screen (the Home button, another app in front).
    let mut backgrounded = false;
    // Whether the controllers may vibrate now, as last told to them.
    let mut rumble_allowed = false;
    let mut was_streaming = false;
    // Whether a game was streamed in this run, which gave the window a video plane.
    let mut played = false;

    while !app.should_exit() {
        if quit.load(Ordering::Relaxed) {
            app.request_quit();
        }
        // Idle screens sleep in SDL until input arrives; a live simulator stream wakes for each
        // decoded picture instead (below), so it only peeks at the queue here. A TV stream draws
        // nothing per frame and every other thread wakes this one, so it sleeps until the next
        // controller keepalive, leaving the CPU to the video, audio and network threads.
        let idle_wait = match (app.is_streaming(), frames.is_some()) {
            (true, true) => 0,
            (true, false) if TV && !input.mouse_moving() => STREAM_WAIT_MS,
            _ => 8,
        };
        let mut held = None;
        let mut next = match (&pads, idle_wait) {
            (_, 0) => gfn_sdl::poll_event(),
            (Some(pads), _) if TV => {
                held = pads.wait(SDL_LOOK_EVERY.min(std::time::Duration::from_millis(idle_wait.into())));
                gfn_sdl::poll_event()
            }
            _ => gfn_sdl::wait_event(idle_wait),
        };
        while let Some(event) = next {
            match event {
                Some(InputEvent::Quit) => {
                    // The TV closes apps too, one in the background when memory runs short.
                    println!("quit: the app was asked to close{}", if backgrounded { " while off screen" } else { "" });
                    quit.store(true, Ordering::Relaxed);
                    app.request_quit();
                }
                Some(InputEvent::Background) => {
                    backgrounded = true;
                    gfn_sink::set_backgrounded(true);
                    app.set_backgrounded(true);
                    // Off screen the game gets nothing from the controllers, and the TV gets them
                    // back to work its own menus.
                    input.release();
                    if let Some(pads) = &pads {
                        pads.set_grab(false);
                    }
                    app.event(InputEvent::FocusLost, &mut input, &window);
                }
                Some(InputEvent::Foreground) => {
                    backgrounded = false;
                    gfn_sink::set_backgrounded(false);
                    app.set_backgrounded(false);
                    if let Some(pads) = &pads {
                        pads.set_grab(true);
                    }
                    app.event(InputEvent::FocusGained, &mut input, &window);
                    // The compositor may have dropped the pointer mode and our last frame.
                    apply_pointer(&mut window, &mut cursors, &mut input, pointer);
                    app.mark_dirty();
                }
                Some(InputEvent::ControllerAdded { .. }) if TV => {}
                Some(InputEvent::ControllerAdded { device_index }) => {
                    if let Some(controller) = GameController::open(&sdl, device_index) {
                        input.controller_connected(controller.instance_id());
                        controllers.push(controller);
                    }
                }
                Some(InputEvent::ControllerRemoved { instance_id }) => {
                    input.controller_disconnected(instance_id);
                    controllers.retain(|c| c.instance_id() != instance_id);
                }
                Some(event) => {
                    match event {
                        InputEvent::ControllerButton { pressed, .. } => controller_use.button(pressed),
                        InputEvent::ControllerAxis { value, .. } => controller_use.axis(value),
                        _ => {}
                    }
                    app.event(event, &mut input, &window);
                }
                None => {}
            }
            next = gfn_sdl::poll_event();
        }
        while let Some(event) = held.take().or_else(|| pads.as_ref().and_then(|pads| pads.try_recv())) {
            match event {
                PadEvent::Added { id, name, layout, vibrates } => {
                    println!("controller connected: {name}");
                    input.controller_connected(id);
                    app.controller_connected(id, layout, vibrates);
                }
                PadEvent::Removed { id } => {
                    input.controller_disconnected(id);
                    app.controller_disconnected(id);
                }
                // The controllers work the TV's own menus meanwhile.
                PadEvent::Button { .. } | PadEvent::Axis { .. } if backgrounded => {}
                PadEvent::Button { id, button, pressed, at } => {
                    input.controller_event_at(at);
                    controller_use.button(pressed);
                    app.event(InputEvent::ControllerButton { instance_id: id, button, pressed }, &mut input, &window);
                }
                PadEvent::Axis { id, axis, value, at } => {
                    input.controller_event_at(at);
                    controller_use.axis(value);
                    app.event(InputEvent::ControllerAxis { instance_id: id, axis, value }, &mut input, &window);
                }
            }
        }
        while let Ok(update) = updates.try_recv() {
            if let Update::Session(session::Progress::Rumble { slot, strong, weak, duration }) = update {
                if let (true, Some(pads), Some(id)) = (app.vibration(), pads.as_ref(), input.controller_in_slot(slot)) {
                    pads.rumble(id, strong, weak, duration);
                }
                continue;
            }
            app.update(update, &mut input);
        }
        if let Some(pads) = &pads {
            // Only a stream on screen vibrates: not under its menu, not from the background, not
            // after it ended.
            let allowed = app.stream_has_input() && !backgrounded;
            if allowed != rumble_allowed {
                rumble_allowed = allowed;
                pads.hold_rumble(!allowed);
            }
            if was_streaming && !app.is_streaming() {
                pads.report_rumble();
            }
        }
        if was_streaming && !app.is_streaming() && gfn_sink::reports_shown() && !reports_shown.exists() {
            if let Err(error) = std::fs::write(&reports_shown, "") {
                eprintln!("{}: {error}", reports_shown.display());
            }
        }
        was_streaming = app.is_streaming();
        played |= was_streaming;
        controller_use.streaming(app.is_streaming());
        if app.take_rumble_test() {
            if let Some(pads) = &pads {
                pads.test_rumble();
            }
        }
        if app.take_mouse_toggle() {
            input.set_mouse_mode(!input.mouse_mode());
        }
        if app.stream_has_input() {
            input.tick();
        }
        if app.is_streaming() && preview.is_none() {
            app.show_mouse(input.mouse_mode(), input.mouse_position(1920, 1080));
        }
        app.repeat_held();
        app.poll_keyboard(&window);
        // Off screen the window, its pointer and its video plane are left alone: on a webOS 23 TV
        // the app died touching them there. Back on screen it draws again (Foreground above).
        if backgrounded {
            continue;
        }
        let wanted = if app.stream_has_input() { input.pointer() } else { Pointer::Free };
        if wanted != pointer {
            apply_pointer(&mut window, &mut cursors, &mut input, wanted);
            pointer = wanted;
        }
        if app.take_video_reset() {
            window.drop_video();
            video = false;
        }
        if app.is_streaming() && frames.as_ref().is_some_and(|slot| upload_next_frame(slot, &mut window)) {
            video = true;
            app.mark_dirty();
        }
        app.render(&mut window, video, input.is_captured());
    }
    if TV && (backgrounded || played) {
        // The seat is given back and the picture mode restored by now. Taking the window down
        // crashed inside the TV's own libraries: on webOS 23 when closed off screen, on webOS 26
        // when closed over a game. So neither the window nor what they run at exit is touched: the
        // kernel closes the rest, and the core ends when its input does.
        println!("quit: closing without taking the window down");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        // SAFETY: ends the process at once; nothing runs after it.
        unsafe { libc::_exit(0) };
    }
    Ok(())
}

fn apply_pointer(window: &mut gfn_sdl::Window, cursors: &mut SystemCursors, input: &mut InputCapture, pointer: Pointer) {
    let mut relative = pointer == Pointer::Relative && input.relative_available();
    if let Err(error) = window.set_relative_mouse(relative) {
        eprintln!("{error}");
        if relative {
            input.set_relative_unavailable();
            let _ = window.set_relative_mouse(false);
            relative = false;
        }
    }
    if !relative {
        gfn_sdl::show_cursor(true);
        cursors.set(match pointer {
            Pointer::Absolute { shape } => shape,
            _ => SystemCursors::ARROW,
        });
    }
}

#[cfg(feature = "sim")]
type Frames = Arc<gfn_sink::sim::FrameSlot>;
#[cfg(not(feature = "sim"))]
type Frames = ();

/// Waits briefly for the next decoded picture and uploads it; short enough that input stays
/// responsive between pictures.
#[cfg(feature = "sim")]
fn upload_next_frame(slot: &Frames, window: &mut gfn_sdl::Window) -> bool {
    let Some(frame) = slot.wait_take(std::time::Duration::from_millis(4)) else { return false };
    window.upload_video(&frame.as_frame()).map_err(|error| eprintln!("video: {error}")).is_ok()
}

/// The TV's picture is on its own hardware plane; nothing to upload.
#[cfg(not(feature = "sim"))]
fn upload_next_frame(_: &Frames, _: &mut gfn_sdl::Window) -> bool {
    false
}

#[cfg(all(feature = "sim", target_os = "macos"))]
fn backend(audio: Audio) -> (SinkBackend, Option<Frames>) {
    let slot = Arc::new(gfn_sink::sim::FrameSlot::default());
    let decoder = gfn_sink::vt::decoder_factory(Arc::clone(&slot));
    (SinkBackend::new("sim-videotoolbox", "macos", gfn_sink::vt::hardware_codecs(), decoder, audio), Some(slot))
}

#[cfg(all(feature = "sim", not(target_os = "macos")))]
fn backend(audio: Audio) -> (SinkBackend, Option<Frames>) {
    let slot = Arc::new(gfn_sink::sim::FrameSlot::default());
    let decoder = gfn_sink::sim::decoder_factory(Arc::clone(&slot));
    (SinkBackend::new("sim-openh264", "desktop", vec![gfn_sink::MediaVideoCodec::H264], decoder, audio), Some(slot))
}

#[cfg(all(not(feature = "sim"), target_os = "linux", target_arch = "arm"))]
fn backend(audio: Audio) -> (SinkBackend, Option<Frames>) {
    let starfish = gfn_sink::starfish::decoder_factory(app_id(), gfn_starfish::Rect::FULL_HD);
    let app = app_id();
    // If NDL will not open, the stream still plays through Starfish.
    let decoder: Arc<gfn_sink::DecoderFactory> = Arc::new(move |config: &gfn_sink::MediaStreamConfig| {
        if let Some(smoothing) = gfn_sink::ndl() {
            match gfn_sink::ndl::NdlDecoder::open(&app, config, smoothing) {
                Ok(decoder) => return Ok(Box::new(decoder) as Box<dyn gfn_sink::VideoDecoder>),
                Err(error) => eprintln!("ndl: {error}; using Starfish"),
            }
        }
        starfish(config)
    });
    let mut codecs = vec![gfn_sink::MediaVideoCodec::H264, gfn_sink::MediaVideoCodec::H265];
    if settings::tv_decodes_av1() {
        codecs.push(gfn_sink::MediaVideoCodec::Av1);
    }
    // The C9 panel is HDR10; the player takes HDR from the stream's own VUI and SEI.
    let backend = SinkBackend::new("starfish", "webos", codecs, decoder, audio).with_hdr(vec![gfn_sink::MediaVideoCodec::H265]);
    (backend, None)
}

#[cfg(all(not(feature = "sim"), not(all(target_os = "linux", target_arch = "arm"))))]
fn backend(_: Audio) -> (SinkBackend, Option<Frames>) {
    compile_error!("off the TV, build gfn-app with --features sim");
}

#[cfg(test)]
mod tests {
    use super::webos_major;

    #[test]
    fn the_webos_major_comes_from_the_sdk_version() {
        assert_eq!(webos_major("4.10.0"), Some(4));
        assert_eq!(webos_major("8.4.9"), Some(8));
        assert_eq!(webos_major("10"), Some(10));
        assert_eq!(webos_major(""), None);
        assert_eq!(webos_major("x.1"), None);
        assert_eq!(webos_major("0.0.1"), None);
    }
}
