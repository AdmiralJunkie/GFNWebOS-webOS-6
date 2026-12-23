//! One cloud session on its own thread: core `session.create` (or taking over the account's
//! running seat), queue polling, `streamer.prepare`, then the in-process engine until the user
//! ends it. Core calls block for up to a minute and the engine's `start` blocks on RTSP, so none
//! of this may run on the UI thread.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gfn_core_client::CoreClient;
use gfn_sink::MediaRuntime;
use opennow_streamer_core::Engine;
use opennow_streamer_protocol::Command;
use serde_json::{Value, json};

use crate::lang::{self, Language, tr};
use crate::{Update, Updates};
use crate::settings::StreamSettings;

/// CloudMatch's status of a session that is over; those above it are failures.
const ENDED: i64 = 7;
const POLL_INTERVAL: Duration = Duration::from_millis(1500);
const ENGINE_PROTOCOL_VERSION: u64 = 7;
const SECOND: Duration = if cfg!(test) { Duration::from_millis(1) } else { Duration::from_secs(1) };
/// How long to wait before each time a lost seat is asked for, and so how many times: NVIDIA's service
/// should see what its own clients do, not a client that insists (OpenNOW's app asks up to 8 times).
const RESUME_AFTER: [u32; 3] = [2, 4, 8];
/// A seat asked for is given this long to be ready.
const RESUME_WITHIN: u32 = 60;
/// Without a network no request leaves the TV: how often to see whether it is back, and for how long.
const OFFLINE_RETRY: u32 = 5;
const OFFLINE_FOR: u32 = 120;
/// A stream that lasted this long starts the count of `RESUME_AFTER` again.
const STEADY: Duration = Duration::from_secs(60);
/// How long a stream stays connected with the app in the background (the Home button, another
/// app): a quick return finds it as it was. Past that the stream is let go and the seat kept, as
/// NVIDIA's own clients do when left; coming back takes the seat up again.
const BACKGROUND_GRACE: Duration = if cfg!(test) { Duration::from_millis(30) } else { Duration::from_secs(60) };
/// With the app away this long the seat is given back, so no playtime is spent on a game nobody
/// returns to.
const BACKGROUND_RELEASE: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(10 * 60) };

#[derive(Debug)]
pub enum Progress {
    Status(String),
    Queue(i64),
    /// The account already holds a seat (`app_id` of what runs there); answer on `reply`.
    Conflict { app_id: String, reply: Sender<Takeover> },
    /// What the server agreed to stream and where from; sent once, just before `Started`.
    Profile(Profile),
    Started,
    FirstFrame,
    /// The engine's once-a-second measurements.
    Stats(Stats),
    /// The controller's Guide button: the user wants the stream menu.
    MenuRequested,
    /// The game vibrates the controller in `slot`: strong and weak motors, 0 to 65535.
    Rumble { slot: u8, strong: u16, weak: u16, duration: Duration },
    /// The stream stopped arriving; the seat is being taken up again. `Started` or `Ended` follows.
    Lost,
    /// The app stayed in the background and the stream was let go; the seat is kept and taken up
    /// again when the app is back. `Started` or `Ended` follows.
    Paused,
    Ended(Option<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Takeover {
    Resume,
    Replace,
    Cancel,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    pub resolution: String,
    pub fps: Option<u64>,
    pub codec: String,
    pub max_bitrate_mbps: Option<f64>,
    pub server: String,
    pub gpu: String,
    pub hdr: bool,
    pub ten_bit: bool,
}

impl Profile {
    /// From `streamer.prepare`'s context: the negotiated profile wins over the requested settings.
    fn from_context(context: &Value) -> Self {
        let session = &context["session"];
        let negotiated = &session["negotiatedStreamProfile"];
        let settings = &context["settings"];
        let pick = |key: &str| if negotiated[key].is_null() { &settings[key] } else { &negotiated[key] };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        // `zone` is a host such as eu-netherlands-north.cloudmatchbeta.nvidiagrid.net.
        let zone = session["zone"].as_str().unwrap_or_default().split('.').next().unwrap_or_default();
        let server = match &session["serverLocation"] {
            Value::String(location) if !location.is_empty() => location.clone(),
            _ => zone.to_owned(),
        };
        Self {
            resolution: text(pick("resolution")),
            fps: pick("fps").as_u64(),
            codec: text(pick("codec")).to_uppercase(),
            max_bitrate_mbps: settings["maxBitrateMbps"].as_f64(),
            server,
            gpu: text(&session["gpuType"]),
            hdr: negotiated["enableHdr"].as_bool().unwrap_or(false),
            ten_bit: negotiated["colorQuality"].as_str().is_some_and(|color| color.starts_with("10bit")),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Stats {
    pub fps: Option<f64>,
    pub bitrate_mbps: Option<f64>,
    pub ping_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub loss_percent: Option<f64>,
    pub decode_ms: Option<f64>,
    /// Frame handed to the TV's decoder until it is on screen.
    pub display_lag_ms: Option<i64>,
    /// What the TV's decoder did with the frames, where it says.
    pub picture: Option<gfn_sink::PictureStats>,
    /// From the system taking in a controller event to the app sending it, over the last second:
    /// average and longest. None without controller input in that second.
    pub input_delay_ms: Option<(f64, f64)>,
}

impl Stats {
    fn from_telemetry(event: &Value) -> Self {
        let number = |key: &str| event[key].as_f64();
        Self {
            fps: number("framesPerSecond"),
            bitrate_mbps: number("bitrateMbps"),
            ping_ms: number("pingMs"),
            jitter_ms: number("jitterMs"),
            loss_percent: number("packetLossPercent"),
            decode_ms: number("decodeTimeMs"),
            display_lag_ms: gfn_sink::display_lag_ms(),
            picture: gfn_sink::picture_stats(),
            input_delay_ms: number("inputDelayMs").zip(number("inputDelayMaxMs")),
        }
    }
}

/// The engine's `controller-rumble` event.
fn rumble(event: &Value) -> Option<Progress> {
    let motor = |key: &str| event[key].as_u64().and_then(|value| u16::try_from(value).ok());
    Some(Progress::Rumble {
        slot: u8::try_from(event["controllerId"].as_u64()?).ok()?,
        strong: motor("lowFrequency")?,
        weak: motor("highFrequency")?,
        duration: Duration::from_millis(event["durationMs"].as_u64().unwrap_or(0)),
    })
}

impl Stats {
    fn log_line(&self) -> String {
        let show = |value: Option<f64>| value.map_or_else(|| "?".to_owned(), |v| format!("{v:.1}"));
        let picture = self.picture.map_or_else(String::new, |p| format!(" shown={} dropped={} late={}", p.shown, p.dropped, p.late));
        let input = self.input_delay_ms.map_or_else(String::new, |(average, max)| format!(" input={average:.1}ms input-max={max:.1}ms"));
        format!(
            "stats: ping={}ms jitter={}ms loss={}% bitrate={}Mbps fps={} decode={}ms display-lag={}ms{picture}{input}",
            show(self.ping_ms),
            show(self.jitter_ms),
            show(self.loss_percent),
            show(self.bitrate_mbps),
            show(self.fps),
            show(self.decode_ms),
            self.display_lag_ms.map_or_else(|| "?".to_owned(), |ms| ms.to_string()),
        )
    }
}

pub struct Launch {
    pub variant: String,
    pub catalog_app_id: Value,
    pub title: String,
    pub scope: Value,
    pub settings: StreamSettings,
    /// The provider's `idpId` and the address of the region to play from, empty for automatic.
    pub region: Option<(String, String)>,
}

/// Ends the session it was handed out for; the thread then tears down and reports `Ended`.
pub struct Handle {
    quit: Arc<AtomicBool>,
    background: Arc<AtomicBool>,
}

impl Handle {
    pub fn end(&self) {
        self.quit.store(true, Ordering::Relaxed);
    }

    /// The app went to the background, or came back.
    pub fn set_background(&self, background: bool) {
        self.background.store(background, Ordering::Relaxed);
    }
}

pub fn start(core: Arc<CoreClient>, runtime: MediaRuntime, launch: Launch, updates: Updates) -> Handle {
    let quit = Arc::new(AtomicBool::new(false));
    let thread_quit = Arc::clone(&quit);
    let background = Arc::new(AtomicBool::new(false));
    let thread_background = Arc::clone(&background);
    let send = move |progress| {
        let _ = updates.send(Update::Session(progress));
    };
    let spawned = std::thread::Builder::new().name("gfn-session".into()).spawn({
        let send = send.clone();
        move || {
            let outcome = run(&core, runtime, &launch, &thread_quit, &thread_background, &send);
            send(Progress::Ended(outcome.err().filter(|error| error != CANCELLED)));
        }
    });
    if let Err(error) = spawned {
        send(Progress::Ended(Some(format!("session thread: {error}"))));
    }
    Handle { quit, background }
}

type Report<'a> = dyn Fn(Progress) + 'a;

/// The error a request returns when the user ended the session while it was in flight; not shown.
const CANCELLED: &str = "cancelled";

fn run(core: &CoreClient, runtime: MediaRuntime, launch: &Launch, quit: &AtomicBool, background: &AtomicBool, send: &Report<'_>) -> Result<(), String> {
    // Requests give up when the user ends the session, so Back never waits out a slow request;
    // releasing the seat must not, so it gets its own.
    let call = |method: &str, params: Value, secs: u64| {
        core.request_unless(method, params, Duration::from_secs(secs), quit).map_err(|e| match e {
            gfn_core_client::Error::Cancelled => CANCELLED.to_owned(),
            e => format!("{method}: {e}"),
        })
    };
    let release = |method: &str, params: Value, secs: u64| {
        core.request(method, params, Duration::from_secs(secs)).map_err(|e| format!("{method}: {e}"))
    };
    let (events_tx, engine_events) = channel();
    let mut engine = Engine::with_media_runtime(events_tx, runtime);
    let ready = engine_call(&mut engine, json!({"type": "hello", "protocolVersion": ENGINE_PROTOCOL_VERSION}))?;
    let mut capabilities = ready["capabilities"].clone();
    capabilities["nativeHdrSupported"] = json!(launch.settings.hdr);
    gfn_sink::set_ndl(launch.settings.ndl_smoothing());
    gfn_sink::set_hdr_asked(launch.settings.hdr);

    for (key, value) in launch.settings.core_settings() {
        call("settings.set", json!({"key": key, "value": value}), 10)?;
    }
    if let Some((provider, url)) = &launch.region {
        // The game can still be played from the region the service picks.
        if let Err(error) = call("settings.set", json!({"key": "region", "value": url, "providerIdpId": provider}), 10) {
            eprintln!("region: {error}");
        }
    }
    send(Progress::Status(tr!("Requesting a cloud seat", "Pidiendo un lugar en la nube").into()));
    let language = game_language(&call, &launch.variant);
    call("settings.set", json!({"key": "gameLanguage", "value": language}), 10)?;
    let request = json!({
        "appId": launch.variant, "variantId": launch.variant, "catalogAppId": launch.catalog_app_id,
        "scope": launch.scope, "title": launch.title, "accountLinked": true,
        "supportsInGameSettingsPersistence": false, "appLaunchMode": if launch.settings.big_picture { "gamepadFriendly" } else { "default" },
        "runtimeCapabilities": capabilities, "maxEntitledFps": 0,
    });
    let created = match core.request_unless("session.create", request.clone(), Duration::from_secs(60), quit) {
        Ok(created) => created,
        Err(gfn_core_client::Error::Rpc { code, .. }) if code == "session_conflict" => {
            match take_over_existing(&call, request, send)? {
                Some(created) => created,
                None => return Ok(()),
            }
        }
        // The core still holds a session locally, typically one whose stream died with the
        // network before `session.stop` could reach the service.
        Err(gfn_core_client::Error::Rpc { code, .. }) if code == "session_update_busy" => {
            match take_over_local(&call, request, send)? {
                Some(created) => created,
                None => return Ok(()),
            }
        }
        Err(error) => return Err(describe(&error)),
    };
    let mut seat = Seat { call: &call, release: &release, session: created["session"].clone(), stopped: false };

    let Some(mut ready_session) = seat.wait_until_ready(quit, send, None)? else { return seat.stop() };
    let _quiet = if crate::TV { gfn_luna::wifi::Quiet::start() } else { None };
    // The TV's picture modes for a game, given back while the stream is let go in the background.
    let game_mode = || {
        if crate::TV && launch.settings.tv_game_mode {
            crate::settings::picture_modes_file().and_then(|file| gfn_luna::picture::GameMode::start(&file))
        } else {
            None
        }
    };
    let hdr_game_mode = || {
        if crate::TV {
            crate::settings::hdr_picture_mode_file().map(|file| gfn_luna::picture::HdrGameMode::start(&file, launch.settings.tv_game_mode))
        } else {
            None
        }
    };
    let mut picture = (game_mode(), hdr_game_mode());
    // Times the seat was asked for since a stream last held.
    let mut asked = 0;
    // The service closed the session itself, as when the player quits the game from its own menu.
    let mut session_over = false;
    let outcome = loop {
        send(Progress::Status(tr!("Connecting", "Conectando").into()));
        let prepared = call("streamer.prepare", json!({"session": ready_session, "runtimeCapabilities": capabilities}), 15)?;
        send(Progress::Profile(Profile::from_context(&prepared["context"])));
        let started = engine_call(&mut engine, json!({"type": "start", "context": prepared["context"], "microphoneEnabled": false}));
        let began = Instant::now();
        let error = match started {
            Ok(_) => {
                send(Progress::Started);
                match pump_engine(&engine_events, quit, background, send, &|| seat.ended()) {
                    Stream::Over(outcome) => break outcome,
                    Stream::SessionOver(outcome) => {
                        session_over = true;
                        break outcome;
                    }
                    Stream::Lost(error) => match seat.ended() {
                        Some(outcome) => {
                            session_over = true;
                            break outcome;
                        }
                        None => error,
                    },
                    Stream::Away => {
                        eprintln!("background: the app was away {BACKGROUND_GRACE:?}, stream let go and the seat kept");
                        send(Progress::Paused);
                        let _ = engine_call(&mut engine, json!({"type": "stop", "reason": "background"}));
                        while engine_events.try_recv().is_ok() {}
                        drop(std::mem::take(&mut picture));
                        match wait_for_return(background, quit) {
                            Return::Back => {}
                            Return::Quit => break Ok(()),
                            Return::TooLong => {
                                eprintln!("background: away {BACKGROUND_RELEASE:?}, the seat is given back");
                                break Err(tr!(
                                    "The app was away from the screen too long, so your session was closed to save your playtime.",
                                    "La app estuvo mucho tiempo fuera de pantalla, así que se cerró tu sesión para no gastar tu tiempo de juego."
                                ).into());
                            }
                        }
                        eprintln!("background: the app is back, taking the seat up again");
                        picture = (game_mode(), hdr_game_mode());
                        asked = 0;
                        match seat.resume("the app came back".into(), &mut asked, quit, true, send) {
                            Ok(Some(session)) => {
                                ready_session = session;
                                continue;
                            }
                            Ok(None) => break Ok(()),
                            Err(error) => break Err(error),
                        }
                    }
                }
            }
            Err(error) if asked == 0 => return Err(error),
            Err(error) => error,
        };
        eprintln!("stream lost after {:?}: {error}", began.elapsed());
        if began.elapsed() >= STEADY {
            asked = 0;
        }
        send(Progress::Lost);
        let _ = engine_call(&mut engine, json!({"type": "stop", "reason": "lost"}));
        // What the stopped stream still had to say would end the next one.
        while engine_events.try_recv().is_ok() {}
        match seat.resume(error, &mut asked, quit, false, send) {
            Ok(Some(session)) => ready_session = session,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        }
    };
    // The TV takes an HDR mode only while an HDR picture shows, and an SDR one only when none does.
    let (sdr_mode, hdr_mode) = picture;
    drop(hdr_mode);
    let _ = engine_call(&mut engine, json!({"type": "stop", "reason": "user"}));
    let mut stopped = seat.stop();
    if session_over {
        // Asked all the same, so that the core forgets it; that nothing was left to release is no error.
        if let Err(error) = std::mem::replace(&mut stopped, Ok(())) {
            println!("the closed session: {error}");
        }
    }
    let shutdown = command(json!({"type": "shutdown"})).map(|shutdown| engine.handle(shutdown));
    drop(sdr_mode);
    shutdown?;
    outcome.and(stopped)
}

/// The service sets the game's language up from the one the session asks for, so ask only for one
/// the game is offered in.
fn game_language(call: &Call<'_>, variant: &str) -> String {
    let language = lang::current();
    if language == Language::English {
        return lang::game_language(language, &[]);
    }
    let started = std::time::Instant::now();
    let offered = match call("catalog.game.get", json!({"variantId": variant}), 4) {
        Ok(found) => lang::offered_languages(&found["game"], variant),
        Err(error) => {
            eprintln!("game languages: {error}");
            Vec::new()
        }
    };
    let chosen = lang::game_language(language, &offered);
    println!("game language: {chosen} (offered: {}; asked in {:?})", offered.join(", "), started.elapsed());
    chosen
}

fn describe(error: &gfn_core_client::Error) -> String {
    match error {
        gfn_core_client::Error::Cancelled => CANCELLED.to_owned(),
        gfn_core_client::Error::Rpc { message, .. } => message.clone(),
        other => other.to_string(),
    }
}

/// The account's seat is taken: ask the user whether to resume it or replace it with `request`.
fn take_over_existing(call: &Call<'_>, request: Value, send: &Report<'_>) -> Result<Option<Value>, String> {
    let listed = call("session.remote.list", json!({}), 30)?;
    let existing = listed["sessions"].as_array().and_then(|s| s.first()).cloned().ok_or(
        "GeForce NOW reports a running session but none was found. Wait a minute and try again.",
    )?;
    let id = existing["sessionId"].as_str().unwrap_or("?").to_owned();
    let app_id = match &existing["appId"] {
        Value::String(id) => id.clone(),
        other => other.to_string(),
    };
    let (reply, answer) = channel();
    send(Progress::Conflict { app_id, reply });
    match answer.recv().unwrap_or(Takeover::Cancel) {
        Takeover::Cancel => Ok(None),
        Takeover::Resume => {
            send(Progress::Status(tr!("Resuming your session", "Continuando tu sesión").into()));
            call("session.claim", json!({"sessionId": id}), 60).map(Some)
        }
        Takeover::Replace => {
            send(Progress::Status(tr!("Ending the running session", "Cerrando la sesión abierta").into()));
            call("session.stop", json!({"sessionId": id, "streamingBaseUrl": existing["streamingBaseUrl"]}), 35)?;
            send(Progress::Status(tr!("Requesting a cloud seat", "Pidiendo un lugar en la nube").into()));
            call("session.create", request, 60).map(Some)
        }
    }
}

fn take_over_local(call: &Call<'_>, request: Value, send: &Report<'_>) -> Result<Option<Value>, String> {
    let active = call("session.active.get", json!({}), 15)?;
    let session = &active["session"];
    if session.is_null() {
        return call("session.create", request, 60).map(Some);
    }
    let id = session["sessionId"].as_str().unwrap_or("?").to_owned();
    let base = session["streamingBaseUrl"].clone();
    let app_id = match &session["appId"] {
        Value::String(id) => id.clone(),
        other => other.to_string(),
    };
    let (reply, answer) = channel();
    send(Progress::Conflict { app_id, reply });
    match answer.recv().unwrap_or(Takeover::Cancel) {
        Takeover::Cancel => Ok(None),
        Takeover::Resume => {
            send(Progress::Status(tr!("Resuming your session", "Continuando tu sesión").into()));
            call("session.poll", json!({"sessionId": id, "streamingBaseUrl": base}), 30).map(Some)
        }
        Takeover::Replace => {
            send(Progress::Status(tr!("Ending the running session", "Cerrando la sesión abierta").into()));
            call("session.stop", json!({"sessionId": id, "streamingBaseUrl": base}), 35)?;
            send(Progress::Status(tr!("Requesting a cloud seat", "Pidiendo un lugar en la nube").into()));
            call("session.create", request, 60).map(Some)
        }
    }
}

type Call<'a> = dyn Fn(&str, Value, u64) -> Result<Value, String> + 'a;

/// A created GFN session holds a paid seat until stopped, so every exit path after
/// `session.create` must release it; `Drop` is the backstop for early returns.
struct Seat<'a> {
    call: &'a Call<'a>,
    release: &'a Call<'a>,
    session: Value,
    stopped: bool,
}

impl Seat<'_> {
    fn id(&self) -> &str {
        self.session["sessionId"].as_str().unwrap_or("?")
    }

    /// Takes the seat up again after its stream was lost to `error`; `None` when the user gave up.
    /// The game goes on in the cloud meanwhile, for some five minutes by NVIDIA's user guide.
    /// `now`: the first try goes out at once (the app is back from the background), not after
    /// the first wait.
    fn resume(&mut self, mut error: String, asked: &mut usize, quit: &AtomicBool, now: bool, send: &Report<'_>) -> Result<Option<Value>, String> {
        let offline_until = Instant::now() + SECOND * OFFLINE_FOR;
        let mut wait = now.then_some(0);
        loop {
            let Some(after) = RESUME_AFTER.get(*asked) else { return Err(error) };
            if sleep_unless_quit(SECOND * wait.take().unwrap_or(*after), quit) {
                return Ok(None);
            }
            let params = json!({"sessionId": self.id(), "streamingBaseUrl": self.session["streamingBaseUrl"]});
            let resumed = (self.call)("session.claim", params, 35).and_then(|claimed| {
                self.session = claimed["session"].clone();
                self.wait_until_ready(quit, send, Some(Instant::now() + SECOND * RESUME_WITHIN))
            });
            error = match resumed {
                Ok(session) => {
                    *asked += 1;
                    return Ok(session);
                }
                Err(_) if quit.load(Ordering::Relaxed) => return Ok(None),
                Err(error) => error,
            };
            eprintln!("resuming the session: {error}");
            if is_over(&error) {
                return Err(error);
            }
            if error.contains("network_error") && Instant::now() < offline_until {
                wait = Some(OFFLINE_RETRY);
            } else {
                *asked += 1;
            }
        }
    }

    fn wait_until_ready(&mut self, quit: &AtomicBool, send: &Report<'_>, until: Option<Instant>) -> Result<Option<Value>, String> {
        let mut last_queue = None;
        loop {
            let status = self.session["status"].as_i64().unwrap_or(0);
            let queue = self.session["queuePosition"].as_i64().unwrap_or(0);
            if queue > 0 && last_queue != Some(queue) {
                send(Progress::Queue(queue));
                last_queue = Some(queue);
            }
            // A claimed seat keeps its old status until a poll confirms the resume.
            let resuming = self.session["resumePending"] == true;
            if until.is_some() {
                eprintln!("resume: status={status} pending={resuming} server={}", self.session["serverIp"]);
            }
            match status {
                2 | 3 if queue <= 0 && !resuming => return Ok(Some(self.session.clone())),
                ENDED.. => return Err(format!("The session ended (status {status}): {}", self.session["error"])),
                _ if queue <= 0 && last_queue.is_some() => {
                    send(Progress::Status(tr!("Preparing your game", "Preparando tu juego").into()));
                    last_queue = None;
                }
                _ => {}
            }
            if until.is_some_and(|until| Instant::now() >= until) {
                return Err("Resuming the session timed out".into());
            }
            if sleep_unless_quit(POLL_INTERVAL, quit) {
                return Ok(None);
            }
            let polled = (self.call)(
                "session.poll",
                json!({"sessionId": self.id(), "streamingBaseUrl": self.session["streamingBaseUrl"]}),
                30,
            )?;
            // The service no longer knows it; the old answer is kept to release the seat with.
            if polled["session"].is_null() {
                return Err(format!("The session ended: {}", polled["termination"]));
            }
            self.session = polled["session"].clone();
        }
    }

    /// Whether the service says the session is over, and how: `Ok` when the player quit the game from
    /// its own menu, which needs no message, and the error when another device took the account.
    /// `None` while it is open, or when there is no answer or an unclear one: the game may be running.
    fn ended(&self) -> Option<Result<(), String>> {
        let params = json!({"sessionId": self.id(), "streamingBaseUrl": self.session["streamingBaseUrl"]});
        let asked = Instant::now();
        let ended = match (self.call)("session.poll", params, 5) {
            Ok(polled) => {
                let over = polled["session"].is_null() && !polled["termination"].is_null() || polled["session"]["status"].as_i64() == Some(ENDED);
                over.then_some(Ok(()))
            }
            Err(error) if error.contains("BY_ANOTHER_CLIENT") => Some(Err(error)),
            Err(error) => is_over(&error).then_some(Ok(())),
        };
        let said = match &ended {
            Some(Ok(())) => "over",
            Some(Err(_)) => "taken by another device",
            None => "open, or nothing",
        };
        eprintln!("no picture arrives; the service says the session is {said} ({:?})", asked.elapsed());
        ended
    }

    fn stop(&mut self) -> Result<(), String> {
        if std::mem::replace(&mut self.stopped, true) {
            return Ok(());
        }
        let params = json!({"sessionId": self.id(), "streamingBaseUrl": self.session["streamingBaseUrl"]});
        (self.release)("session.stop", params, 35).map(|_| ())
    }
}

impl Drop for Seat<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("releasing the seat failed: {error}");
        }
    }
}

/// Whether the service says there is no seat left to take up.
fn is_over(error: &str) -> bool {
    ["The session ended", "session_not_found", "no longer resumable", "410 Gone", "SESSION_TERMINATED"].iter().any(|said| error.contains(said))
}

enum Stream {
    Over(Result<(), String>),
    /// The service closed the session: see [`Seat::ended`].
    SessionOver(Result<(), String>),
    /// Nothing arrives from the server any more, though nobody ended the session.
    Lost(String),
    /// The app has been in the background [`BACKGROUND_GRACE`].
    Away,
}

enum Return {
    Back,
    Quit,
    TooLong,
}

/// Waits, with the stream let go, until the app is back on screen.
fn wait_for_return(background: &AtomicBool, quit: &AtomicBool) -> Return {
    let since = Instant::now();
    loop {
        if quit.load(Ordering::Relaxed) {
            return Return::Quit;
        }
        if !background.load(Ordering::Relaxed) {
            return Return::Back;
        }
        if since.elapsed() >= BACKGROUND_RELEASE {
            return Return::TooLong;
        }
        std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 100 }));
    }
}

/// The engine gives a silent connection 16 s to come back before it says so, which is enough for a
/// short cut to end without asking NVIDIA for anything; a connection that closed is told at once.
fn lost(event: &Value) -> Option<String> {
    let code = event["code"].as_str().unwrap_or_default();
    let lost = event["type"] == "error" && matches!(code, "nvst-recovery-exhausted" | "nvst-recovery-failed" | "nvst-transport-stopped");
    lost.then(|| event["message"].as_str().unwrap_or_default().to_owned())
}

/// How often the stream's numbers go to the log, where they outlive the stats overlay.
const STATS_EVERY: Duration = Duration::from_secs(10);

/// When the stream goes quiet, the service is asked about the session after this long, and again
/// after twice as long each time.
const QUIET: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 2500 });

/// Tells a stream gone quiet from one that never started or that the app itself keeps off screen.
/// The server sends pictures even of a still screen, so none at all means that the network is away
/// or the game was closed.
#[derive(Default)]
struct Quiet {
    since: Option<Instant>,
    seen: bool,
    asked: u32,
}

impl Quiet {
    /// Whether to ask the service now, given what the last second brought.
    fn ask(&mut self, pictures: bool, off_screen: bool, now: Instant) -> bool {
        if pictures || off_screen {
            self.seen |= pictures;
            (self.since, self.asked) = (None, 0);
            return false;
        }
        let quiet = now.duration_since(*self.since.get_or_insert(now));
        let due = self.seen && quiet >= QUIET * (1 << self.asked.min(6));
        self.asked += u32::from(due);
        due
    }
}

/// Follows a stream to its end. `ended` asks the service about the session ([`Seat::ended`]): the engine
/// can't tell a closed game from a lost network, and tries for 16 s to get either back.
fn pump_engine(events: &Receiver<Value>, quit: &AtomicBool, background: &AtomicBool, send: &Report<'_>, ended: &dyn Fn() -> Option<Result<(), String>>) -> Stream {
    let mut logged = Instant::now();
    let mut quiet = Quiet::default();
    let mut away_since: Option<Instant> = None;
    let mut shown = false;
    loop {
        if quit.load(Ordering::Relaxed) {
            return Stream::Over(Ok(()));
        }
        if background.load(Ordering::Relaxed) {
            if away_since.get_or_insert_with(Instant::now).elapsed() >= BACKGROUND_GRACE {
                return Stream::Away;
            }
        } else {
            away_since = None;
        }
        let event = match events.recv_timeout(Duration::from_millis(100)) {
            Ok(event) => event,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return Stream::Over(Err("The stream engine stopped unexpectedly".into())),
        };
        if let Some(error) = lost(&event) {
            return Stream::Lost(error);
        }
        match event["type"].as_str().unwrap_or("") {
            "status" => {
                if event["event"] == "first-frame" {
                    shown = true;
                    send(Progress::FirstFrame);
                }
                // The server says so itself, which saves waiting for the pictures to stay away. The service
                // knows why, and may lag behind. Before any picture this is a game that failed to start.
                if event["event"] == "server-closed" && shown {
                    eprintln!("the server closed the session");
                    return Stream::SessionOver(ended().unwrap_or(Ok(())));
                }
                if event["status"] == "stopped" {
                    return Stream::Over(Ok(()));
                }
            }
            "overlay-request" => send(Progress::MenuRequested),
            "controller-rumble" => {
                if let Some(rumble) = rumble(&event) {
                    send(rumble);
                }
            }
            "telemetry" => {
                let stats = Stats::from_telemetry(&event);
                let pictures = stats.fps.is_some_and(|fps| fps > 0.0);
                if quiet.ask(pictures, background.load(Ordering::Relaxed), Instant::now())
                    && let Some(outcome) = ended()
                {
                    return Stream::SessionOver(outcome);
                }
                if logged.elapsed() >= STATS_EVERY {
                    logged = Instant::now();
                    eprintln!("{}", stats.log_line());
                }
                send(Progress::Stats(stats));
            }
            "error" => return Stream::Over(Err(event["message"].as_str().unwrap_or("stream error").to_owned())),
            _ => {}
        }
    }
}

fn command(mut value: Value) -> Result<Command, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    value["id"] = json!(format!("app-{}", NEXT.fetch_add(1, Ordering::Relaxed)));
    serde_json::from_value(value).map_err(|e| format!("engine command: {e}"))
}

/// Runs one engine command and returns its response (the reply that carries the command's id).
fn engine_call(engine: &mut Engine, value: Value) -> Result<Value, String> {
    let kind = value["type"].as_str().unwrap_or("?").to_owned();
    let command = command(value)?;
    let id = command.id.clone();
    let (replies, _) = engine.handle(command);
    let reply = replies.into_iter().find(|r| r["id"] == id.as_str()).ok_or(format!("engine {kind}: no reply"))?;
    if reply["type"] == "error" {
        return Err(format!("engine {kind}: {} {}", reply["code"], reply["message"]));
    }
    Ok(reply)
}

/// Returns true when quit was requested during the wait.
pub fn sleep_unless_quit(duration: Duration, quit: &AtomicBool) -> bool {
    let until = Instant::now() + duration;
    while Instant::now() < until {
        if quit.load(Ordering::Relaxed) {
            return true;
        }
        std::thread::sleep(until.saturating_duration_since(Instant::now()).min(Duration::from_millis(100)));
    }
    quit.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_prefers_what_the_server_negotiated() {
        let context = json!({
            "session": {
                "zone": "eu-netherlands-north.cloudmatchbeta.nvidiagrid.net",
                "serverLocation": null,
                "gpuType": "L40G",
                "negotiatedStreamProfile": {"resolution": "1920x1080", "fps": 60, "codec": "h265"},
            },
            "settings": {"resolution": "3840x2160", "fps": 120, "codec": "auto", "maxBitrateMbps": 20.0},
        });
        let profile = Profile::from_context(&context);
        assert_eq!(
            profile,
            Profile {
                resolution: "1920x1080".into(),
                fps: Some(60),
                codec: "H265".into(),
                max_bitrate_mbps: Some(20.0),
                server: "eu-netherlands-north".into(),
                gpu: "L40G".into(),
                hdr: false,
                ten_bit: false,
            }
        );
    }

    #[test]
    fn a_closed_game_is_told_from_a_quiet_network_by_the_service_alone() {
        let ended = |answer: Result<Value, String>| {
            let call = |method: &str, _: Value, _: u64| {
                assert_eq!(method, "session.poll");
                answer.clone()
            };
            Seat { call: &call, release: &call, session: json!({"sessionId": "seat"}), stopped: true }.ended()
        };
        assert_eq!(ended(Ok(json!({"session": null, "termination": {"status": 7}}))), Some(Ok(())));
        assert_eq!(ended(Ok(json!({"session": {"sessionId": "seat", "status": 7}}))), Some(Ok(())));
        assert_eq!(ended(Err("upstream_error (410 Gone)".into())), Some(Ok(())));
        // The player is told this one.
        let taken = "upstream_error (410 Gone): SESSION_TERMINATED_BY_ANOTHER_CLIENT".to_owned();
        assert_eq!(ended(Err(taken.clone())), Some(Err(taken)));
        assert_eq!(ended(Ok(json!({"session": {"sessionId": "seat", "status": 3}}))), None);
        assert_eq!(ended(Ok(json!({"session": {"sessionId": "seat", "status": 9}}))), None);
        assert_eq!(ended(Ok(Value::Null)), None);
        assert_eq!(ended(Err("network_error: unreachable".into())), None);
    }

    #[test]
    fn a_quiet_stream_is_asked_about_less_and_less() {
        let start = Instant::now();
        let at = |quiets: u32| start + QUIET * quiets;
        let mut quiet = Quiet::default();
        assert!(!quiet.ask(false, false, at(0)));
        assert!(!quiet.ask(false, false, at(5)), "no picture yet: the game is still loading");
        assert!(!quiet.ask(true, false, at(6)));
        assert!(!quiet.ask(false, false, at(7)));
        assert!(quiet.ask(false, false, at(8)));
        assert!(!quiet.ask(false, false, at(8)));
        assert!(quiet.ask(false, false, at(9)));
        assert!(!quiet.ask(false, false, at(10)));
        assert!(quiet.ask(false, false, at(11)));
        assert!(!quiet.ask(false, true, at(40)), "off screen the pictures are left out on purpose");
        assert!(!quiet.ask(false, false, at(41)));
    }

    #[test]
    fn a_stream_that_goes_quiet_ends_when_the_game_was_closed() {
        let (events_tx, events) = channel();
        let feeder = std::thread::spawn(move || {
            for fps in std::iter::once(60.0).chain([0.0; 200]) {
                if events_tx.send(json!({"type": "telemetry", "framesPerSecond": fps})).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let asked = std::cell::Cell::new(0);
        let answer = || {
            asked.set(asked.get() + 1);
            (asked.get() == 2).then_some(Ok(()))
        };
        let outcome = pump_engine(&events, &AtomicBool::new(false), &AtomicBool::new(false), &|_| {}, &answer);
        drop(events);
        feeder.join().unwrap();
        assert!(matches!(outcome, Stream::SessionOver(Ok(()))));
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn only_a_connection_the_engine_gave_up_on_is_a_lost_stream() {
        let event = |kind: &str, code: &str| json!({"type": kind, "code": code, "message": "m"});
        assert_eq!(lost(&event("error", "nvst-recovery-exhausted")).as_deref(), Some("m"));
        assert!(lost(&event("error", "media-consumer-closed")).is_none());
        assert!(lost(&event("log", "nvst-recovery-exhausted")).is_none());
    }

    /// Resumes a seat against a service that answers the nth claim with `claim(n)`, and returns the
    /// outcome, the number of claims and the count of those that reached the service.
    fn resumed(claim: impl Fn(usize) -> Result<Value, String>) -> (Result<Option<Value>, String>, usize, usize) {
        let claims = std::cell::Cell::new(0);
        let call = |method: &str, params: Value, _: u64| {
            assert_eq!(params["sessionId"], "seat");
            match method {
                "session.claim" => {
                    claims.set(claims.get() + 1);
                    claim(claims.get())
                }
                _ => Ok(json!({"session": {"sessionId": "seat", "status": 2, "resumePending": false, "fresh": true}})),
            }
        };
        let mut seat = Seat { call: &call, release: &call, session: json!({"sessionId": "seat"}), stopped: true };
        let mut asked = 0;
        let outcome = seat.resume("lost".into(), &mut asked, &AtomicBool::new(false), false, &|_| {});
        (outcome, claims.get(), asked)
    }

    #[test]
    fn a_stream_left_in_the_background_is_let_go_after_the_grace() {
        let (events_tx, events) = channel();
        let background = AtomicBool::new(true);
        let started = Instant::now();
        assert!(matches!(pump_engine(&events, &AtomicBool::new(false), &background, &|_| {}, &|| Some(Ok(()))), Stream::Away));
        assert!(started.elapsed() >= BACKGROUND_GRACE);
        // Back on screen in time: the stream goes on.
        background.store(false, Ordering::Relaxed);
        events_tx.send(json!({"type": "status", "status": "stopped"})).unwrap();
        assert!(matches!(pump_engine(&events, &AtomicBool::new(false), &background, &|_| {}, &|| Some(Ok(()))), Stream::Over(Ok(()))));
    }

    #[test]
    fn a_seat_left_waits_for_the_app_and_is_given_back_if_it_never_returns() {
        let quit = AtomicBool::new(false);
        assert!(matches!(wait_for_return(&AtomicBool::new(false), &quit), Return::Back));
        let started = Instant::now();
        assert!(matches!(wait_for_return(&AtomicBool::new(true), &quit), Return::TooLong));
        assert!(started.elapsed() >= BACKGROUND_RELEASE);
        quit.store(true, Ordering::Relaxed);
        assert!(matches!(wait_for_return(&AtomicBool::new(true), &quit), Return::Quit));
    }

    #[test]
    fn coming_back_claims_the_seat_at_once() {
        let claims = std::cell::Cell::new(0);
        let call = |method: &str, _: Value, _: u64| {
            if method == "session.claim" {
                claims.set(claims.get() + 1);
            }
            Ok(json!({"session": {"sessionId": "seat", "status": 2, "resumePending": false}}))
        };
        let mut seat = Seat { call: &call, release: &call, session: json!({"sessionId": "seat"}), stopped: true };
        let mut asked = 0;
        let outcome = seat.resume("back".into(), &mut asked, &AtomicBool::new(false), true, &|_| {});
        assert!(outcome.unwrap().is_some());
        assert_eq!((claims.get(), asked), (1, 1));
    }

    #[test]
    fn a_lost_seat_is_claimed_once_the_network_is_back() {
        let (outcome, claims, asked) = resumed(|n| match n {
            1..=4 => Err("session.claim: network_error: unreachable".to_owned()),
            _ => Ok(json!({"session": {"sessionId": "seat", "status": 3, "resumePending": true}})),
        });
        assert_eq!(outcome.unwrap().unwrap()["fresh"], true, "the old status is not taken for readiness");
        assert_eq!((claims, asked), (5, 1), "what never left the TV doesn't count");
    }

    #[test]
    fn a_service_that_refuses_is_not_insisted_on() {
        let (outcome, claims, _) = resumed(|_| Err("session.claim: upstream_error: 500".to_owned()));
        assert!(outcome.unwrap_err().contains("500"));
        assert_eq!(claims, RESUME_AFTER.len());
        for over in [
            Ok(json!({"session": {"sessionId": "seat", "status": 7, "error": null}})),
            Err("session.claim: session_not_found: gone".to_owned()),
            Err("session.claim: upstream_error: Session polling failed (410 Gone): SESSION_TERMINATED_BY_ANOTHER_CLIENT CA8C0028".to_owned()),
        ] {
            let (outcome, claims, _) = resumed(|_| over.clone());
            assert!(outcome.is_err());
            assert_eq!(claims, 1);
        }
    }

    #[test]
    fn a_stream_ends_at_once_when_the_server_closes_it_after_a_picture() {
        let notice = json!({"type": "status", "event": "server-closed"});
        let picture = json!({"type": "status", "event": "first-frame"});
        let follow = |events: &[&Value], service: Option<Result<(), String>>| {
            let (sender, received) = channel();
            for event in events {
                sender.send((*event).clone()).unwrap();
            }
            drop(sender);
            pump_engine(&received, &AtomicBool::new(false), &AtomicBool::new(false), &|_| {}, &|| service.clone())
        };
        // Whether or not the service has caught up, and with its reason if it has one.
        assert!(matches!(follow(&[&picture, &notice], None), Stream::SessionOver(Ok(()))));
        assert!(matches!(follow(&[&picture, &notice], Some(Ok(()))), Stream::SessionOver(Ok(()))));
        assert!(matches!(follow(&[&picture, &notice], Some(Err("taken".into()))), Stream::SessionOver(Err(_))));
        assert!(!matches!(follow(&[&notice], None), Stream::SessionOver(_)));
    }

    #[test]
    fn telemetry_keeps_missing_measurements_missing() {
        let stats = Stats::from_telemetry(&json!({"type": "telemetry", "framesPerSecond": 59.5, "pingMs": null}));
        assert_eq!(stats.fps, Some(59.5));
        assert_eq!(stats.ping_ms, None);
    }

    #[test]
    fn rumble_events_name_the_slot_and_both_motors() {
        let event = json!({"type": "controller-rumble", "controllerId": 1, "lowFrequency": 65535, "highFrequency": 300, "durationMs": 120});
        match rumble(&event) {
            Some(Progress::Rumble { slot, strong, weak, duration }) => {
                assert_eq!((slot, strong, weak, duration), (1, 65535, 300, Duration::from_millis(120)));
            }
            other => panic!("{other:?}"),
        }
        assert!(rumble(&json!({"controllerId": 1})).is_none());
    }

    #[test]
    fn stats_log_line_shows_what_is_known() {
        let stats = Stats { ping_ms: Some(14.0), loss_percent: Some(0.3), display_lag_ms: Some(52), ..Stats::default() };
        let line = stats.log_line();
        assert!(line.starts_with("stats: ping=14.0ms jitter=?ms loss=0.3% "), "{line}");
        assert!(line.ends_with("display-lag=52ms"), "{line}");
    }
}
