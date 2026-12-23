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

const POLL_INTERVAL: Duration = Duration::from_millis(1500);
/// The status of a session that has finished; those above it are failures.
const FINISHED: i64 = 7;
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
}

impl Handle {
    pub fn end(&self) {
        self.quit.store(true, Ordering::Relaxed);
    }
}

pub fn start(core: Arc<CoreClient>, runtime: MediaRuntime, launch: Launch, updates: Updates) -> Handle {
    let quit = Arc::new(AtomicBool::new(false));
    let thread_quit = Arc::clone(&quit);
    let send = move |progress| {
        let _ = updates.send(Update::Session(progress));
    };
    let spawned = std::thread::Builder::new().name("gfn-session".into()).spawn({
        let send = send.clone();
        move || {
            let outcome = run(&core, runtime, &launch, &thread_quit, &send);
            send(Progress::Ended(outcome.err().filter(|error| error != CANCELLED)));
        }
    });
    if let Err(error) = spawned {
        send(Progress::Ended(Some(format!("session thread: {error}"))));
    }
    Handle { quit }
}

type Report<'a> = dyn Fn(Progress) + 'a;

/// The error a request returns when the user ended the session while it was in flight; not shown.
const CANCELLED: &str = "cancelled";

fn run(core: &CoreClient, runtime: MediaRuntime, launch: &Launch, quit: &AtomicBool, send: &Report<'_>) -> Result<(), String> {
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
    let _game_mode = if crate::TV && launch.settings.tv_game_mode {
        crate::settings::picture_modes_file().and_then(|file| gfn_luna::picture::GameMode::start(&file))
    } else {
        None
    };
    let hdr_game_mode = if crate::TV {
        crate::settings::hdr_picture_mode_file().map(|file| gfn_luna::picture::HdrGameMode::start(&file, launch.settings.tv_game_mode))
    } else {
        None
    };
    // Times the seat was asked for since a stream last held.
    let mut asked = 0;
    let mut server_closed = false;
    let outcome = loop {
        send(Progress::Status(tr!("Connecting", "Conectando").into()));
        let prepared = call("streamer.prepare", json!({"session": ready_session, "runtimeCapabilities": capabilities}), 15)?;
        send(Progress::Profile(Profile::from_context(&prepared["context"])));
        let started = engine_call(&mut engine, json!({"type": "start", "context": prepared["context"], "microphoneEnabled": false}));
        let began = Instant::now();
        let error = match started {
            Ok(_) => {
                send(Progress::Started);
                match pump_engine(&engine_events, quit, send, &mut || seat.closed()) {
                    Stream::Over(outcome) => break outcome,
                    Stream::Closed => {
                        server_closed = true;
                        break Ok(());
                    }
                    Stream::Lost(error) => error,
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
        match seat.resume(error, &mut asked, quit, send) {
            Ok(Some(session)) => ready_session = session,
            Ok(None) => break Ok(()),
            Err(error) => break Err(error),
        }
    };
    // While the picture is still on screen: the TV takes an HDR mode only then.
    drop(hdr_game_mode);
    let _ = engine_call(&mut engine, json!({"type": "stop", "reason": "user"}));
    let mut stopped = seat.stop();
    if server_closed && let Err(error) = std::mem::replace(&mut stopped, Ok(())) {
        // Asked all the same, so that the core forgets the session and nothing is left running; the
        // service having released it already is no error.
        eprintln!("releasing the closed session: {error}");
    }
    let _ = engine.handle(command(json!({"type": "shutdown"}))?);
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
    fn resume(&mut self, mut error: String, asked: &mut usize, quit: &AtomicBool, send: &Report<'_>) -> Result<Option<Value>, String> {
        let offline_until = Instant::now() + SECOND * OFFLINE_FOR;
        let mut wait = None;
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
                FINISHED.. => return Err(format!("The session ended (status {status}): {}", self.session["error"])),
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

    /// Whether the service has closed the session, as it does when the player quits the game. Only
    /// its own word counts: a network that is away, or an answer that says anything else, is no
    /// reason to give up a game that may still be running.
    fn closed(&mut self) -> bool {
        let params = json!({"sessionId": self.id(), "streamingBaseUrl": self.session["streamingBaseUrl"]});
        let closed = match (self.call)("session.poll", params, 5) {
            Ok(polled) if polled["session"].is_null() => {
                eprintln!("no video: the service has closed the session: {}", polled["termination"]);
                true
            }
            Ok(polled) => {
                let status = polled["session"]["status"].as_i64().unwrap_or(0);
                eprintln!("no video: session status={status}");
                status >= FINISHED
            }
            Err(error) => {
                eprintln!("no video: {error}");
                is_over(&error)
            }
        };
        // The service may have nothing left to release, but the core still forgets the session, which
        // it would otherwise offer to resume at the next game. A refusal is no news to the player.
        if closed && let Err(error) = self.stop() {
            eprintln!("releasing the closed session: {error}");
        }
        closed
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
    /// The server said that it closed the session, as it does when the player quits the game.
    Closed,
    /// Nothing arrives from the server any more, though nobody ended the session.
    Lost(String),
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

/// NVIDIA sends some 60 frames a second even of a still screen, so none at all for this long means
/// the network is away or the player quit the game. Also how often to ask which.
const SILENT: Duration = Duration::from_millis(if cfg!(test) { 100 } else { 2_000 });

/// Follows a stream until it ends. `closed` asks the service whether it has closed the session; the
/// engine alone can't tell that from a lost connection, and spends 16 s trying to get it back.
fn pump_engine(events: &Receiver<Value>, quit: &AtomicBool, send: &Report<'_>, closed: &mut dyn FnMut() -> bool) -> Stream {
    let mut logged = Instant::now();
    // When the last frame came or the service was last asked; None until the first frame.
    let mut heard: Option<Instant> = None;
    let mut shown = false;
    loop {
        if quit.load(Ordering::Relaxed) {
            return Stream::Over(Ok(()));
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
                // Before any picture this is a game that failed to start, which has its own message.
                if event["event"] == "server-closed" && shown {
                    eprintln!("the server closed the session");
                    return Stream::Closed;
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
                // An app in the background discards the frames, so they don't count as arriving.
                if stats.fps.is_some_and(|fps| fps > 0.0) || (heard.is_some() && gfn_sink::backgrounded()) {
                    heard = Some(Instant::now());
                } else if heard.is_some_and(|at| at.elapsed() >= SILENT) {
                    if closed() {
                        return Stream::Over(Ok(()));
                    }
                    heard = Some(Instant::now());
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
        let outcome = seat.resume("lost".into(), &mut asked, &AtomicBool::new(false), &|_| {});
        (outcome, claims.get(), asked)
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

    /// Whether a seat whose polls get `answer` counts as closed, and whether it is still to be released.
    fn closed(answer: Result<Value, String>) -> (bool, bool) {
        let call = |method: &str, _: Value, _: u64| {
            assert_eq!(method, "session.poll");
            answer.clone()
        };
        let mut seat = Seat { call: &call, release: &|_, _, _| Err("refused".into()), session: json!({"sessionId": "seat"}), stopped: false };
        (seat.closed(), !seat.stopped)
    }

    #[test]
    fn a_session_is_closed_only_when_the_service_says_so() {
        for over in [
            Ok(json!({"session": null, "termination": {"httpStatus": 404}})),
            Ok(json!({"session": {"sessionId": "seat", "status": 7}})),
            Err("session.poll: upstream_error: Session polling failed (410 Gone)".to_owned()),
        ] {
            assert_eq!(closed(over), (true, false));
        }
        for running in [
            Ok(json!({"session": {"sessionId": "seat", "status": 3}})),
            Ok(json!({"session": {"sessionId": "seat", "status": 5}})),
            Ok(json!({"session": {"sessionId": "seat"}})),
            Err("session.poll: network_error: unreachable".to_owned()),
            Err("session.poll: upstream_error: 500".to_owned()),
        ] {
            assert_eq!(closed(running), (false, true));
        }
    }

    #[test]
    fn a_stream_that_goes_silent_ends_once_the_service_has_closed_it() {
        let (events, received) = channel();
        let feed = std::thread::spawn(move || {
            // Before the first frame, frames, then silence.
            for fps in [0.0, 60.0, 60.0].into_iter().chain([0.0; 60]) {
                if events.send(json!({"type": "telemetry", "framesPerSecond": fps})).is_err() {
                    return;
                }
                std::thread::sleep(SILENT / 10);
            }
        });
        let mut asked = 0;
        let outcome = pump_engine(&received, &AtomicBool::new(false), &|_| {}, &mut || {
            asked += 1;
            asked == 2
        });
        drop(received);
        feed.join().unwrap();
        assert!(matches!(outcome, Stream::Over(Ok(()))));
        assert_eq!(asked, 2, "asked again after a no");
    }

    #[test]
    fn a_stream_ends_at_once_when_the_server_closes_it_after_a_picture() {
        let notice = json!({"type": "status", "event": "server-closed"});
        let picture = json!({"type": "status", "event": "first-frame"});
        for (events, closed) in [(vec![picture, notice.clone()], true), (vec![notice], false)] {
            let (sender, received) = channel();
            for event in events {
                sender.send(event).unwrap();
            }
            drop(sender);
            let outcome = pump_engine(&received, &AtomicBool::new(false), &|_| {}, &mut || panic!("nothing to ask"));
            assert_eq!(matches!(outcome, Stream::Closed), closed);
        }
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
