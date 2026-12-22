//! Start-up on a worker thread: spawn the core, sign in (device code) and fetch the library.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Duration;

use gfn_core_client::{CoreClient, CoreEvent, SpawnOptions};
use serde_json::{Value, json};

use crate::lang::{self, tr, trf};
use crate::{Update, Updates, art, session::sleep_unless_quit};

#[derive(Debug, Clone, Default)]
pub struct Game {
    pub app_id: Value,
    pub title: String,
    pub art: Option<String>,
    /// NVIDIA's genre codes; [`Progress::Genres`] names them.
    pub genres: Vec<String>,
    /// Lower-case title, publisher, developer, stores and genres, for search.
    pub search_text: String,
    pub description: Option<String>,
    /// Such as "PEGI 18".
    pub rating: Option<String>,
    /// ISO 8601, as NVIDIA sends them.
    pub released: Option<String>,
    pub last_played: Option<String>,
    pub publisher: Option<String>,
    pub developer: Option<String>,
    pub hero: Option<String>,
    pub screenshots: Vec<String>,
    pub variants: Vec<Variant>,
}

#[derive(Debug, Clone, Default)]
pub struct Variant {
    pub id: String,
    pub store: String,
    pub selected: bool,
    pub in_library: bool,
    pub hdr: bool,
    pub rtx: bool,
    pub reflex: bool,
}

impl Game {
    /// The core requires `appId == variantId`: launch the store the user picked in GFN.
    pub fn launch_variant(&self) -> Option<&Variant> {
        self.launch_index().map(|index| &self.variants[index])
    }

    pub fn launch_index(&self) -> Option<usize> {
        self.variants
            .iter()
            .position(|v| v.selected)
            .or_else(|| self.variants.iter().position(|v| v.in_library))
            .or((!self.variants.is_empty()).then_some(0))
    }

    /// Whether the store version that would launch streams in HDR.
    pub fn hdr(&self) -> bool {
        self.launch_variant().is_some_and(|v| v.hdr)
    }

    /// The store versions the user can pick from: those they own, or every one if GFN marks none
    /// as owned.
    pub fn owned_variants(&self) -> Vec<usize> {
        let owned: Vec<usize> = (0..self.variants.len()).filter(|&i| self.variants[i].in_library).collect();
        if owned.is_empty() { (0..self.variants.len()).collect() } else { owned }
    }

    /// Launches from this store version from now on; only for this run of the app, GFN's own
    /// choice is not changed.
    pub fn select_variant(&mut self, index: usize) {
        for (i, variant) in self.variants.iter_mut().enumerate() {
            variant.selected = i == index;
        }
    }

    pub fn has_id(&self, id: &str) -> bool {
        self.variants.iter().any(|v| v.id == id) || self.app_id.as_str() == Some(id) || self.app_id.to_string() == id
    }
}

/// One sign-in provider offered on the provider-choice screen: NVIDIA, or a GeForce NOW alliance
/// partner (a regional operator such as Digevo).
#[derive(Debug, Clone)]
pub struct ProviderChoice {
    pub idp_id: String,
    pub code: String,
    pub display_name: String,
}

/// An account the core keeps signed in. Several can be saved, with the same provider or different
/// ones; one at a time is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedAccount {
    pub user_id: String,
    /// What the provider calls the account, often its e-mail address.
    pub name: String,
    /// The provider's name ("Digevo"), or empty when it is not known.
    pub provider: String,
}

impl SavedAccount {
    /// "Someone (NVIDIA)".
    pub fn label(&self) -> String {
        if self.provider.is_empty() { self.name.clone() } else { format!("{} ({})", self.name, self.provider) }
    }
}

/// The account's membership, as the service reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// FREE, PERFORMANCE, ULTIMATE and so on, as the service names it.
    pub tier: String,
    pub unlimited: bool,
    /// Hours of play left in this period, and its total, where the plan counts them.
    pub hours: Option<(f64, f64)>,
    /// When this period ends: YYYY-MM-DD.
    pub period_ends: Option<String>,
    /// The picture sizes and frame rates the plan includes, biggest first.
    pub sizes: Vec<crate::settings::PlanSize>,
    /// Permanent game storage, used and total, in GB.
    pub storage: Option<(f64, f64)>,
}

impl Plan {
    /// The tier as people know it: "Ultimate", not "ULTIMATE".
    pub fn tier_name(&self) -> String {
        let mut words = Vec::new();
        for word in self.tier.split(['_', ' ']).filter(|w| !w.is_empty()) {
            let mut chars = word.chars();
            let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
            words.push(first + &chars.as_str().to_lowercase());
        }
        words.join(" ")
    }
}

/// Reads `account.subscription.get`'s answer; `None` when it carries no tier.
fn plan(answer: &Value) -> Option<Plan> {
    let s = &answer["subscription"];
    let tier = s["membershipTier"].as_str().filter(|t| !t.is_empty())?.to_owned();
    let unlimited = s["isUnlimited"].as_bool().unwrap_or(false);
    let hours = match (s["remainingHours"].as_f64(), s["totalHours"].as_f64()) {
        (Some(left), Some(total)) if !unlimited && total > 0.0 => Some((left, total)),
        _ => None,
    };
    let period_ends = s["currentSpanEndDateTime"].as_str().and_then(|t| t.get(..10)).map(str::to_owned);
    let size = |v: &Value| Some(crate::settings::PlanSize {
        width: u32::try_from(v["width"].as_u64()?).ok()?,
        height: u32::try_from(v["height"].as_u64()?).ok()?,
        fps: u32::try_from(v["fps"].as_u64()?).ok()?,
    });
    let sizes = s["entitledResolutions"].as_array().into_iter().flatten().filter_map(size).collect();
    let storage = s["storageAddon"].as_object().and_then(|_| Some((s["storageAddon"]["usedGb"].as_f64()?, s["storageAddon"]["sizeGb"].as_f64()?)));
    Some(Plan { tier, unlimited, hours, period_ends, sizes, storage })
}

/// A data centre the signed-in provider streams from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub name: String,
    pub url: String,
    /// The time to open a connection to it from the TV, when it was measured.
    pub ping_ms: Option<u32>,
}

/// The region with the lowest measured ping, if any was measured.
pub fn lowest_ping(regions: &[Region]) -> Option<&Region> {
    regions.iter().filter(|r| r.ping_ms.is_some()).min_by_key(|r| r.ping_ms)
}

/// The UI's answer to [`Progress::ChooseProvider`].
#[derive(Debug, Clone)]
pub enum ProviderPrompt {
    /// Sign in with this provider's `idpId`.
    Pick(String),
    /// Use this saved account (`userId`) instead of signing in again.
    Saved(String),
    /// Load the provider list again.
    Retry,
    /// Keep the account that is signed in; only offered when adding another one.
    Cancel,
}

/// What the UI asks of the account thread once someone is signed in.
#[derive(Debug, Clone)]
pub enum Command {
    /// Load the library again after it failed.
    Retry,
    /// Make this saved account (`userId`) the active one.
    Switch(String),
    /// Sign in with another account and keep the current one saved.
    Add,
    /// Sign this account out; another saved one, if any, takes over.
    SignOut,
}

pub enum Progress {
    Starting(String),
    /// Discovery offered more than one sign-in provider (NVIDIA and one or more alliance
    /// partners), or something went wrong, or another account is being added. The UI lets the user
    /// pick one and answers on `reply`.
    ChooseProvider {
        providers: Vec<ProviderChoice>,
        /// Accounts that can be used without signing in again.
        saved: Vec<SavedAccount>,
        /// Why the list is incomplete, or why the last sign-in attempt ended.
        problem: Option<String>,
        /// Another account stays signed in if the user backs out.
        adding: bool,
        reply: Sender<ProviderPrompt>,
    },
    /// A message on `cancel` goes back to the provider choice.
    SignIn { code: String, uri: String, uri_complete: String, cancel: Sender<()> },
    SignedIn {
        core: Arc<CoreClient>,
        user: String,
        provider: String,
        scope: Value,
        /// The other saved accounts.
        others: Vec<SavedAccount>,
        commands: Sender<Command>,
    },
    /// The account is signed in but its library did not load; it can be retried or switched away from.
    LibraryFailed(String),
    /// The data centres to choose from, once known.
    Regions(Vec<Region>),
    /// Something the user asked for did not work; the app carries on.
    Notice(String),
    Library(Vec<Game>),
    /// Genre code to display name, once known.
    Genres(HashMap<String, String>),
    /// The account's membership, once known; `None` when the service did not say.
    Plan(Option<Plan>),
    Failed(String),
}

pub struct Config {
    pub core: PathBuf,
    pub data_dir: PathBuf,
    pub verbose: bool,
}

pub fn start(config: Config, art: Receiver<art::Message>, art_tx: Sender<art::Message>, updates: Updates, quit: Arc<AtomicBool>) {
    let spawned = std::thread::Builder::new().name("gfn-account".into()).spawn({
        let updates = updates.clone();
        move || {
            let send = |progress| {
                let _ = updates.send(Update::Account(progress));
            };
            if let Err(error) = run(&config, art, art_tx, &updates, &quit, &send) {
                send(Progress::Failed(error));
            }
        }
    });
    if let Err(error) = spawned {
        let _ = updates.send(Update::Account(Progress::Failed(format!("start-up thread: {error}"))));
    }
}

fn run(
    config: &Config,
    art: Receiver<art::Message>,
    art_tx: Sender<art::Message>,
    updates: &Updates,
    quit: &AtomicBool,
    send: &dyn Fn(Progress),
) -> Result<(), String> {
    send(Progress::Starting(tr!("Starting", "Iniciando").into()));
    std::fs::create_dir_all(&config.data_dir).map_err(|e| format!("{}: {e}", config.data_dir.display()))?;
    let (core, events) = CoreClient::spawn(SpawnOptions {
        executable: &config.core,
        data_dir: Some(&config.data_dir),
        shell_version: env!("CARGO_PKG_VERSION"),
        diagnostics: Some(core_log(&config.data_dir, config.verbose)?),
    })
    .map_err(|e| format!("Could not start the GeForce NOW core: {e}"))?;
    let core = Arc::new(core);
    forward_events(events, art_tx);
    art::spawn(Arc::clone(&core), art, updates.clone());

    let call = |method: &str, params: Value, secs: u64| {
        core.request(method, params, Duration::from_secs(secs)).map_err(|e| format!("{method}: {e}"))
    };
    let mut notice = None;
    loop {
        let session = signed_in_session(&call, quit, send)?;
        // The core compares this scope by exact equality against its own canonical
        // {generation, providerIdpId, userId} when a game is launched, so it must carry those
        // three fields and nothing else. The provider's display name is passed separately.
        let scope = session_scope(&session);
        let user_id = scope["userId"].as_str().unwrap_or("").to_owned();
        let (commands, received) = std::sync::mpsc::channel();
        send(Progress::SignedIn {
            core: Arc::clone(&core),
            user: session["session"]["user"]["displayName"].as_str().unwrap_or("").to_owned(),
            // Shown so the user can tell which provider the session uses. A service name (for
            // example "NVIDIA" or "Digevo"), not account data, and never sent to the core.
            provider: session_provider_name(&session),
            scope,
            others: saved_accounts(&call, Some(&user_id)),
            commands,
        });
        show_library(&call, send);
        if let Some(message) = notice.take() {
            send(Progress::Notice(message));
        }
        // The UI holds the only sender, so this ends when the app does.
        loop {
            match received.recv() {
                Err(_) => return Ok(()),
                Ok(Command::Retry) => {
                    send(Progress::Starting(tr!("Loading your library", "Cargando tu biblioteca").into()));
                    show_library(&call, send);
                    continue;
                }
                Ok(Command::Switch(user_id)) => {
                    send(Progress::Starting(tr!("Switching accounts", "Cambiando de cuenta").into()));
                    if let Err(error) = switch_account(&call, &user_id) {
                        eprintln!("switching accounts: {error}");
                        notice = Some(trf!("Could not switch accounts. {}", "No se pudo cambiar de cuenta. {}", lang::problem(&error)));
                    }
                }
                // Backing out leaves the current account active.
                Ok(Command::Add) => {
                    sign_in(&call, quit, send, true)?;
                }
                Ok(Command::SignOut) => {
                    send(Progress::Starting(tr!("Signing out", "Cerrando sesión").into()));
                    call("auth.logout", json!({}), 30)?;
                }
            }
            break;
        }
    }
}

/// A network that drops for a few seconds is common on Wi-Fi: how long to wait before asking again.
const RETRY_AFTER: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];

/// [`Call`]s again when the network, rather than the service, is what failed.
fn persistent(call: &Call<'_>, waits: &[Duration], retrying: &dyn Fn(), method: &str, params: Value, secs: u64) -> Result<Value, String> {
    let mut waits = waits.iter();
    loop {
        let error = match call(method, params.clone(), secs) {
            Ok(answer) => return Ok(answer),
            Err(error) => error,
        };
        let passing = ["network_error", "timed out"].iter().any(|word| error.contains(word));
        let Some(wait) = waits.next().filter(|_| passing) else { return Err(error) };
        eprintln!("{error}; trying again in {wait:?}");
        retrying();
        std::thread::sleep(*wait);
    }
}

/// Loads the library, then what only refines it. A library that does not load is not fatal: the
/// user may have another account, or a provider their network cannot reach right now.
fn show_library(call: &Call<'_>, send: &dyn Fn(Progress)) {
    // The catalog answers in this language.
    if let Err(error) = call("settings.set", json!({"key": "appLanguage", "value": lang::current().code()}), 10) {
        eprintln!("catalog language: {error}");
    }
    let retrying = || send(Progress::Starting(tr!("The connection is slow. Trying again", "La conexión está lenta. Intentando de nuevo").into()));
    let patient = |method: &str, params: Value, secs: u64| persistent(call, &RETRY_AFTER, &retrying, method, params, secs);
    match library(&patient) {
        Ok(games) => send(Progress::Library(games)),
        Err(error) => {
            eprintln!("library: {error}");
            send(Progress::LibraryFailed(error));
            return;
        }
    }
    // Codes stand in for names until (or unless) these arrive.
    match call("catalog.definitions.get", json!({}), 30) {
        Ok(definitions) => send(Progress::Genres(genre_names(&definitions))),
        Err(error) => eprintln!("genre names: {error}"),
    }
    match call("network.regions.list", json!({}), 30) {
        Ok(listed) => {
            let mut regions = regions(&listed);
            println!("regions: {}", regions.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join(", "));
            if let Some(local) = listed["localRegion"].as_str() {
                println!("regions: the service calls {local} local");
            }
            for skipped in listed["skipped"].as_array().into_iter().flatten() {
                let host = skipped["host"].as_str().map_or_else(String::new, |host| format!(" ({host})"));
                println!("regions: left out {}: {}{host}", skipped["name"].as_str().unwrap_or("?"), skipped["reason"].as_str().unwrap_or("?"));
            }
            send(Progress::Regions(regions.clone()));
            // How far each one is: shown beside it, and with Automatic which one is closest now.
            // With one region too, so its ping shows.
            if !regions.is_empty() {
                let asked: Vec<Value> = regions.iter().map(|r| json!({"url": r.url})).collect();
                match call("network.regions.ping", json!({"regions": asked}), 15) {
                    Ok(measured) => {
                        set_pings(&mut regions, &measured);
                        // Each region's server too: the ping is to it, which may not stand where the
                        // game PCs do.
                        let server = |url: &str| measured["results"].as_array().into_iter().flatten().find(|m| m["url"] == url).and_then(|m| m["host"].as_str()).unwrap_or("?").to_owned();
                        let shown = regions.iter().map(|r| format!("{} {} ({})", r.name, r.ping_ms.map_or_else(|| "-".to_owned(), |ms| format!("{ms}ms")), server(&r.url)));
                        println!("region ping: {}", shown.collect::<Vec<_>>().join(", "));
                        send(Progress::Regions(regions));
                    }
                    Err(error) => eprintln!("region ping: {error}"),
                }
            }
        }
        Err(error) => eprintln!("regions: {error}"),
    }
    // What the membership includes: shown under My account, and the most Settings offer.
    match call("account.subscription.get", json!({}), 30) {
        Ok(answer) => {
            let plan = plan(&answer);
            match &plan {
                Some(plan) => {
                    let biggest = plan.sizes.iter().max_by_key(|s| (s.width * s.height, s.fps));
                    let fastest = plan.sizes.iter().max_by_key(|s| (s.fps, s.width * s.height));
                    let show = |s: Option<&crate::settings::PlanSize>| s.map_or_else(|| "-".to_owned(), |s| format!("{}x{}@{}", s.width, s.height, s.fps));
                    println!("plan: {}, {} sizes, biggest {}, fastest {}", plan.tier, plan.sizes.len(), show(biggest), show(fastest));
                }
                None => println!("plan: not given"),
            }
            send(Progress::Plan(plan));
        }
        Err(error) => eprintln!("plan: {error}"),
    }
}

fn regions(listed: &Value) -> Vec<Region> {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    listed["regions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|region| Some(Region { name: text(&region["name"])?, url: text(&region["url"])?, ping_ms: None }))
        .collect()
}

/// Puts the core's `network.regions.ping` results, matched by address, on the regions.
fn set_pings(regions: &mut [Region], measured: &Value) {
    for result in measured["results"].as_array().into_iter().flatten() {
        let ping = result["pingMs"].as_u64().and_then(|ms| u32::try_from(ms).ok());
        if let Some(region) = regions.iter_mut().find(|r| Some(r.url.as_str()) == result["url"].as_str()) {
            region.ping_ms = ping;
        }
    }
}

/// The accounts saved on this TV, without `except`.
fn saved_accounts(call: &Call<'_>, except: Option<&str>) -> Vec<SavedAccount> {
    let listed = match call("auth.accounts.list", json!({}), 10) {
        Ok(listed) => listed,
        Err(error) => {
            eprintln!("saved accounts: {error}");
            return Vec::new();
        }
    };
    let accounts: Vec<&Value> =
        listed["accounts"].as_array().into_iter().flatten().filter(|account| account["userId"].as_str() != except).collect();
    if accounts.is_empty() {
        return Vec::new();
    }
    // The core saves only the provider's code ("DIG"); its name is in the provider list.
    let providers = discover_providers(call).map(|(providers, _)| providers).unwrap_or_default();
    accounts
        .into_iter()
        .filter_map(|account| {
            let user_id = account["userId"].as_str()?.to_owned();
            let name = account["displayName"].as_str().filter(|name| !name.is_empty()).unwrap_or(tr!("Account", "Cuenta")).to_owned();
            let code = account["providerCode"].as_str().unwrap_or_default();
            let provider = providers.iter().find(|p| p.code == code).map_or(code, |p| p.display_name.as_str()).to_owned();
            Some(SavedAccount { user_id, name, provider })
        })
        .collect()
}

/// Makes a saved account active. The core answers with a null session when the saved sign-in has
/// run out; the account thread then asks for a new one.
fn switch_account(call: &Call<'_>, user_id: &str) -> Result<Value, String> {
    call("auth.accounts.switch", json!({"userId": user_id}), 30)
}

fn forward_events(events: Receiver<CoreEvent>, art: Sender<art::Message>) {
    let forward = move || {
        for event in events {
            if event.name == "artwork.ready" {
                let url = event.payload["sourceUrl"].as_str().unwrap_or("").to_owned();
                let path = event.payload["filePath"].as_str().map(str::to_owned);
                if art.send(art::Message::Ready { url, path }).is_err() {
                    return;
                }
            }
        }
    };
    if let Err(error) = std::thread::Builder::new().name("gfn-core-events".into()).spawn(forward) {
        eprintln!("core event thread: {error}");
    }
}

/// Core diagnostics go to a file: they can carry account identifiers that should not end up in
/// terminal scrollback.
fn core_log(data_dir: &Path, echo: bool) -> Result<Box<dyn FnMut(&str) + Send>, String> {
    use std::io::Write;
    let path = data_dir.join("core.log");
    // The run before keeps its diagnostics beside the app's own log of it ([`crate::applog`]).
    let _ = std::fs::rename(&path, data_dir.join("core.previous.log"));
    let mut file = std::fs::File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    println!("core diagnostics: {}", path.display());
    Ok(Box::new(move |line| {
        let _ = writeln!(file, "{line}");
        if echo {
            eprintln!("core: {line}");
        }
    }))
}

fn sign_in_problem(error: &str) -> String {
    eprintln!("sign-in: {error}");
    lang::problem(error).to_owned()
}

type Call<'a> = dyn Fn(&str, Value, u64) -> Result<Value, String> + 'a;

fn signed_in_session(call: &Call<'_>, quit: &AtomicBool, send: &dyn Fn(Progress)) -> Result<Value, String> {
    loop {
        let current = call("auth.session.get", json!({}), 10)?;
        if !current["session"].is_null() {
            return Ok(current);
        }
        if let Some(session) = sign_in(call, quit, send, false)? {
            return Ok(session);
        }
    }
}

/// Signs in with a provider the user picks, or a saved account, until one of them works. `None`
/// when the user backed out, which only `adding` another account allows.
fn sign_in(call: &Call<'_>, quit: &AtomicBool, send: &dyn Fn(Progress), adding: bool) -> Result<Option<Value>, String> {
    // A lone provider needs no question, unless the answer may be to go back.
    let mut ask = adding;
    let mut problem = None;
    loop {
        let provider = match choose_provider(call, quit, send, (ask, adding), problem.take())? {
            ProviderPrompt::Pick(provider) => provider,
            ProviderPrompt::Saved(user_id) => {
                match switch_account(call, &user_id) {
                    Ok(session) if !session["session"].is_null() => return Ok(Some(session)),
                    Ok(_) => problem = Some(tr!("That account's sign-in has expired. Sign in again.", "El inicio de sesión de esa cuenta venció. Inicia sesión otra vez.").to_owned()),
                    Err(error) => problem = Some(sign_in_problem(&error)),
                }
                ask = true;
                continue;
            }
            ProviderPrompt::Retry | ProviderPrompt::Cancel => return Ok(None),
        };
        match device_sign_in(call, quit, send, &provider) {
            Ok(Some(session)) => return Ok(Some(session)),
            Ok(None) => {}
            Err(error) if quit.load(Ordering::Relaxed) => return Err(error),
            Err(error) => problem = Some(sign_in_problem(&error)),
        }
        ask = true;
    }
}

/// The device-code flow with one provider; `None` when the user went back.
fn device_sign_in(call: &Call<'_>, quit: &AtomicBool, send: &dyn Fn(Progress), provider: &str) -> Result<Option<Value>, String> {
    // An empty id leaves the choice to the core.
    let params = if provider.is_empty() { json!({}) } else { json!({ "providerIdpId": provider }) };
    let attempt = call("auth.device.start", params, 30)?;
    let attempt_id = attempt["attemptId"].clone();
    let text = |key: &str| attempt[key].as_str().unwrap_or("").to_owned();
    let (cancel, cancelled) = std::sync::mpsc::channel();
    send(Progress::SignIn {
        code: text("userCode"),
        uri: text("verificationUri"),
        uri_complete: text("verificationUriComplete"),
        cancel,
    });
    let mut wait = Duration::from_secs(attempt["intervalSeconds"].as_u64().unwrap_or(5));
    loop {
        let until = std::time::Instant::now() + wait;
        while std::time::Instant::now() < until {
            let back = cancelled.try_recv().is_ok();
            let quitting = sleep_unless_quit(Duration::from_millis(100), quit);
            if back || quitting {
                let _ = call("auth.device.cancel", json!({"attemptId": attempt_id}), 10);
                return if quitting { Err("Sign-in was cancelled".into()) } else { Ok(None) };
            }
        }
        let poll = call("auth.device.poll", json!({"attemptId": attempt_id}), 30)?;
        match poll["status"].as_str() {
            Some("authorized") => break,
            Some("pending" | "slow_down") => {
                wait = Duration::from_millis(poll["retryAfterMs"].as_u64().unwrap_or(5000).max(1000));
            }
            other => {
                return Err(format!("Sign-in ended ({}): {}", other.unwrap_or("?"), poll["message"].as_str().unwrap_or("")));
            }
        }
    }
    send(Progress::Starting(tr!("Signing in", "Iniciando sesión").into()));
    call("auth.device.complete", json!({"attemptId": attempt_id, "staySignedIn": true}), 30).map(Some)
}

/// Picks the sign-in provider before the device-code flow. With a single provider, healthy
/// discovery and nothing else to offer it answers by itself; otherwise it asks the UI and waits.
/// Never returns [`ProviderPrompt::Retry`].
fn choose_provider(
    call: &Call<'_>,
    quit: &AtomicBool,
    send: &dyn Fn(Progress),
    (ask, adding): (bool, bool),
    mut problem: Option<String>,
) -> Result<ProviderPrompt, String> {
    // While adding, the current account is one of these too, and Cancel already keeps it.
    let saved = if adding { Vec::new() } else { saved_accounts(call, None) };
    loop {
        if quit.load(Ordering::Relaxed) {
            return Err("Sign-in was cancelled".into());
        }
        let (providers, degraded) = discover_providers(call)?;
        let problem = problem.take().or(degraded);
        if providers.len() <= 1 && saved.is_empty() && !ask && problem.is_none() {
            return Ok(ProviderPrompt::Pick(providers.into_iter().next().map(|p| p.idp_id).unwrap_or_default()));
        }
        let (reply, answer) = std::sync::mpsc::channel();
        send(Progress::ChooseProvider { providers, saved: saved.clone(), problem, adding, reply });
        match answer.recv() {
            Ok(ProviderPrompt::Retry) => continue,
            Ok(prompt) => return Ok(prompt),
            Err(_) => return Err("Sign-in was cancelled".into()),
        }
    }
}

/// The services this build is mostly used with, by the core's provider code; they lead the list.
const FIRST_PROVIDERS: [&str; 2] = ["DIG", "NVIDIA"];

/// The providers `auth.providers.list` reports (all of them worldwide), [`FIRST_PROVIDERS`] first
/// and the rest by name, and a message when the list came back degraded (discovery failed and only
/// cached or fallback entries remain). A degraded list is surfaced to the user rather than used to
/// sign in silently.
fn discover_providers(call: &Call<'_>) -> Result<(Vec<ProviderChoice>, Option<String>), String> {
    let discovery = call("auth.providers.list", json!({}), 30)?;
    let mut providers = discovery["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|provider| {
            let idp_id = provider["idpId"].as_str()?.to_owned();
            let code = provider["code"].as_str().unwrap_or_default().to_owned();
            let display_name = provider["displayName"]
                .as_str()
                .filter(|name| !name.is_empty())
                .map_or_else(|| code.clone(), str::to_owned);
            Some(ProviderChoice { idp_id, code, display_name })
        })
        .collect::<Vec<_>>();
    providers.sort_by_key(|provider| {
        let first = FIRST_PROVIDERS.iter().position(|code| provider.code.eq_ignore_ascii_case(code));
        (first.unwrap_or(FIRST_PROVIDERS.len()), provider.display_name.to_lowercase())
    });
    let degraded = (discovery["discovery"]["state"] == "degraded").then(|| {
        discovery["discovery"]["message"]
            .as_str()
            .filter(|message| !message.is_empty())
            .unwrap_or(tr!("The sign-in provider list couldn't be loaded.", "No se pudo cargar la lista de proveedores."))
            .to_owned()
    });
    Ok((providers, degraded))
}

/// The launch/account scope the shell sends with each request. The core matches it by exact
/// equality against its own `{generation, providerIdpId, userId}`, so this must carry exactly
/// those three fields: any extra key makes `session.create` fail with "different account context".
fn session_scope(session: &Value) -> Value {
    json!({
        "generation": session["generation"],
        "userId": session["session"]["user"]["userId"],
        "providerIdpId": session["session"]["provider"]["idpId"],
    })
}

/// The provider's display name for the Settings line ("NVIDIA", "Digevo"), falling back to its
/// code. Kept out of the scope so it never reaches the core.
fn session_provider_name(session: &Value) -> String {
    let provider = &session["session"]["provider"];
    provider["displayName"]
        .as_str()
        .filter(|name| !name.is_empty())
        .or_else(|| provider["code"].as_str())
        .unwrap_or("")
        .to_owned()
}

const PAGE: u64 = 100;
const MAX_GAMES: usize = 1000;

fn library(call: &Call<'_>) -> Result<Vec<Game>, String> {
    // The shell names the traversal; the core binds every continuation page to it.
    let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let traversal = format!("{}:{}", started.as_millis(), std::process::id());
    let mut games = Vec::new();
    let mut params = json!({"limit": PAGE, "cursor": "", "traversalId": traversal, "catalogRevision": null, "catalogContext": ""});
    loop {
        let page = call("catalog.library.list", params.clone(), 60)?;
        games.extend(page["games"].as_array().into_iter().flatten().map(game));
        if page["hasNextPage"] != true || games.len() >= MAX_GAMES {
            return Ok(games);
        }
        params = json!({
            "limit": PAGE,
            "cursor": page["nextCursor"],
            "traversalId": traversal,
            "catalogRevision": page["catalogRevision"],
            "catalogContext": page["catalogContext"],
        });
    }
}

fn genre_names(definitions: &Value) -> HashMap<String, String> {
    definitions["genres"]["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["genre"].as_str()?.to_owned(), item["label"].as_str()?.to_owned())))
        .collect()
}

fn game(value: &Value) -> Game {
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    let title = text(&value["title"]).unwrap_or_else(|| tr!("Untitled", "Sin título").into());
    Game {
        app_id: value["id"].clone(),
        art: text(&value["imageUrl"]).or_else(|| text(&value["keyArtUrl"])).or_else(|| text(&value["heroImageUrl"])),
        genres: value["genres"].as_array().into_iter().flatten().filter_map(text).collect(),
        search_text: text(&value["searchText"]).unwrap_or_else(|| title.to_lowercase()),
        title,
        description: text(&value["description"]).map(|d| d.trim().to_owned()),
        rating: rating(&value["contentRatings"]),
        released: text(&value["releaseDate"]),
        last_played: text(&value["lastPlayed"]),
        publisher: text(&value["publisherName"]),
        developer: text(&value["developerName"]),
        hero: text(&value["heroImageUrl"]),
        screenshots: value["screenshotUrls"].as_array().into_iter().flatten().filter_map(text).collect(),
        variants: value["variants"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                Some(Variant {
                    id: text(&v["id"])?,
                    store: text(&v["store"]).unwrap_or_default(),
                    selected: v["librarySelected"] == true,
                    in_library: v["inLibrary"] == true,
                    hdr: v["hdr"] == true,
                    rtx: v["rtx"] == true,
                    reflex: v["reflex"] == true,
                })
            })
            .collect(),
    }
}

/// PEGI where the game has it (this app's users are mostly in Europe), otherwise the first rating.
fn rating(ratings: &Value) -> Option<String> {
    let ratings = ratings.as_array()?;
    let rating = ratings.iter().find(|r| r["system"] == "PEGI").or(ratings.first())?;
    let (system, category) = (rating["system"].as_str()?, rating["category"].as_str()?);
    let category = category.strip_prefix(system).map_or(category, |rest| rest.trim_start_matches(['_', ' ']));
    Some(format!("{system} {category}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_plan_keeps_its_tier_time_sizes_and_storage() {
        let answer = json!({"subscription": {
            "membershipTier": "PERFORMANCE", "isUnlimited": false, "remainingHours": 82.5, "totalHours": 100.0,
            "currentSpanEndDateTime": "2027-01-12T05:00:00Z",
            "entitledResolutions": [{"width": 2560, "height": 1440, "fps": 60}, {"width": 1920, "height": 1080, "fps": 60}, {"width": "x"}],
            "storageAddon": {"usedGb": 12.5, "sizeGb": 100.0}
        }});
        let performance = plan(&answer).expect("a tier");
        assert_eq!(performance.tier_name(), "Performance");
        assert_eq!(performance.hours, Some((82.5, 100.0)));
        assert_eq!(performance.period_ends.as_deref(), Some("2027-01-12"));
        assert_eq!(performance.sizes.len(), 2);
        assert_eq!(performance.storage, Some((12.5, 100.0)));
        let unlimited = plan_of(json!({"membershipTier": "ULTIMATE", "isUnlimited": true, "remainingHours": 0.0, "totalHours": 0.0, "storageAddon": null}));
        assert_eq!((unlimited.hours, unlimited.storage, unlimited.tier_name().as_str()), (None, None, "Ultimate"));
        assert_eq!(plan(&json!({"subscription": {"membershipTier": ""}})), None);
    }

    fn plan_of(subscription: Value) -> Plan {
        plan(&json!({ "subscription": subscription })).expect("a tier")
    }

    #[test]
    fn library_entries_keep_genres_search_text_and_hdr() {
        let game = game(&json!({
            "id": "cms-1", "title": "Cyberpunk 2077", "genres": ["ACTION", "RPG"], "searchText": "cyberpunk 2077 cd projekt red steam",
            "variants": [{"id": "1001", "store": "STEAM", "librarySelected": true, "inLibrary": true, "hdr": true}],
        }));
        assert_eq!(game.genres, ["ACTION", "RPG"]);
        assert!(game.search_text.contains("projekt"));
        assert!(game.hdr());
        assert_eq!(game.variants[0].store, "STEAM");
        let bare = super::game(&json!({"id": "cms-2", "title": "Portal 2", "variants": [{"id": "620"}]}));
        assert_eq!(bare.search_text, "portal 2");
        assert!(!bare.hdr());
    }

    #[test]
    fn detail_fields_and_the_pegi_rating_are_kept() {
        let game = game(&json!({
            "id": "cms-1", "title": "Cyberpunk 2077", "description": " Night City. ", "releaseDate": "2020-12-10T00:00:00.000000+0000",
            "publisherName": "CD PROJEKT RED", "heroImageUrl": "https://img/hero", "screenshotUrls": ["https://img/1", "", "https://img/2"],
            "contentRatings": [{"system": "ESRB", "category": "M"}, {"system": "PEGI", "category": "PEGI_18"}],
        }));
        assert_eq!(game.description.as_deref(), Some("Night City."));
        assert_eq!(game.rating.as_deref(), Some("PEGI 18"));
        assert_eq!(game.released.as_deref(), Some("2020-12-10T00:00:00.000000+0000"));
        assert_eq!(game.screenshots, ["https://img/1", "https://img/2"]);
        assert_eq!(rating(&json!([{"system": "ESRB", "category": "M"}])).as_deref(), Some("ESRB M"));
        assert_eq!(rating(&json!([])), None);
    }

    #[test]
    fn the_store_picker_offers_owned_versions_and_moves_the_launch() {
        let mut game = game(&json!({"id": "cms-1", "title": "T", "variants": [
            {"id": "1", "store": "STEAM", "librarySelected": true, "inLibrary": true},
            {"id": "2", "store": "EPIC", "inLibrary": false},
            {"id": "3", "store": "XBOX", "inLibrary": true},
        ]}));
        assert_eq!(game.owned_variants(), [0, 2]);
        game.select_variant(2);
        assert_eq!(game.launch_variant().map(|v| v.id.as_str()), Some("3"));
    }

    #[test]
    fn genre_names_come_from_the_definitions_section() {
        let names = genre_names(&json!({"genres": {"metadataKind": "genres", "items": [{"genre": "RPG", "label": "Role-Playing"}, {"genre": "X"}]}}));
        assert_eq!(names, HashMap::from([("RPG".to_owned(), "Role-Playing".to_owned())]));
    }

    #[test]
    fn session_scope_carries_only_the_core_canonical_fields() {
        // The core builds its scope as {generation, providerIdpId, userId} and compares by exact
        // equality on launch; any extra key breaks session.create ("different account context").
        let session = json!({
            "generation": 7,
            "session": {
                "user": {"userId": "u-123", "displayName": "Someone"},
                "provider": {"idpId": "dg", "code": "DIG", "displayName": "Digevo"},
            },
        });
        let scope = session_scope(&session);
        let object = scope.as_object().expect("scope is a JSON object");
        let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["generation", "providerIdpId", "userId"]);
        assert_eq!(scope["providerIdpId"], json!("dg"));
        assert_eq!(scope["userId"], json!("u-123"));
        assert_eq!(scope["generation"], json!(7));
        // No provider code or display name leaks into the scope.
        assert!(scope.get("providerCode").is_none());
        assert!(scope.get("providerDisplayName").is_none());
    }

    #[test]
    fn session_provider_name_prefers_display_name_then_code() {
        let with_name = json!({"session": {"provider": {"code": "DIG", "displayName": "Digevo"}}});
        assert_eq!(session_provider_name(&with_name), "Digevo");
        let code_only = json!({"session": {"provider": {"code": "DIG", "displayName": ""}}});
        assert_eq!(session_provider_name(&code_only), "DIG");
        let bare = json!({"session": {"provider": {}}});
        assert_eq!(session_provider_name(&bare), "");
    }

    #[test]
    fn the_usual_providers_lead_the_list() {
        let listed = json!([
            {"idpId": "nv", "code": "NVIDIA", "displayName": "NVIDIA"},
            {"idpId": "kd", "code": "KDD", "displayName": "au"},
            {"idpId": "zn", "code": "ZAI", "displayName": "Zain"},
            {"idpId": "dg", "code": "DIG", "displayName": "Digevo"},
            {"idpId": "ab", "code": "ABY", "displayName": ""},
        ]);
        let (providers, degraded) = discover_providers(&core(listed, "ready", json!([]))).unwrap();
        let names: Vec<&str> = providers.iter().map(|p| p.display_name.as_str()).collect();
        assert_eq!(names, ["Digevo", "NVIDIA", "ABY", "au", "Zain"]);
        assert!(degraded.is_none());
        let (_, degraded) = discover_providers(&core(nvidia_only(), "degraded", json!([]))).unwrap();
        assert_eq!(degraded.as_deref(), Some("unreachable"));
    }

    /// A core with these providers and one saved account, if any.
    fn core(providers: Value, state: &str, saved: Value) -> impl Fn(&str, Value, u64) -> Result<Value, String> {
        let state = state.to_owned();
        move |method, _, _| {
            Ok(match method {
                "auth.providers.list" => json!({
                    "providers": providers,
                    "defaultProviderIdpId": "nv",
                    "discovery": {"state": state, "message": "unreachable"},
                }),
                "auth.accounts.list" => json!({"accounts": saved}),
                other => panic!("unexpected call {other}"),
            })
        }
    }

    fn nvidia_only() -> Value {
        json!([{"idpId": "nv", "code": "NVIDIA", "displayName": "NVIDIA"}])
    }

    fn nvidia_and_digevo() -> Value {
        json!([
            {"idpId": "nv", "code": "NVIDIA", "displayName": "NVIDIA"},
            {"idpId": "dg", "code": "DIG", "displayName": "Digevo"},
        ])
    }

    #[test]
    fn choose_provider_takes_the_only_provider_without_prompting() {
        let send = |_: Progress| panic!("a single provider must not prompt the user");
        let call = core(nvidia_only(), "ready", json!([]));
        let chosen = choose_provider(&call, &AtomicBool::new(false), &send, (false, false), None).unwrap();
        assert!(matches!(chosen, ProviderPrompt::Pick(idp) if idp == "nv"));
    }

    #[test]
    fn choose_provider_prompts_when_several_and_returns_the_pick() {
        let send = |progress: Progress| {
            if let Progress::ChooseProvider { providers, reply, .. } = progress {
                let partner = providers.iter().find(|p| p.code == "DIG").unwrap().idp_id.clone();
                reply.send(ProviderPrompt::Pick(partner)).unwrap();
            }
        };
        let call = core(nvidia_and_digevo(), "ready", json!([]));
        let chosen = choose_provider(&call, &AtomicBool::new(false), &send, (false, false), None).unwrap();
        assert!(matches!(chosen, ProviderPrompt::Pick(idp) if idp == "dg"));
    }

    #[test]
    fn choose_provider_prompts_on_degraded_discovery_even_with_one_provider() {
        let prompted = std::cell::Cell::new(false);
        let send = |progress: Progress| {
            if let Progress::ChooseProvider { problem, reply, .. } = progress {
                prompted.set(problem.is_some());
                reply.send(ProviderPrompt::Pick("nv".into())).unwrap();
            }
        };
        let call = core(nvidia_only(), "degraded", json!([]));
        choose_provider(&call, &AtomicBool::new(false), &send, (false, false), None).unwrap();
        assert!(prompted.get(), "degraded discovery must not sign in silently");
    }

    #[test]
    fn a_saved_account_is_offered_next_to_the_providers_but_not_while_adding() {
        let offered = std::cell::RefCell::new(Vec::new());
        let send = |progress: Progress| {
            if let Progress::ChooseProvider { saved, reply, .. } = progress {
                offered.borrow_mut().push(saved);
                reply.send(ProviderPrompt::Cancel).unwrap();
            }
        };
        let call = core(nvidia_and_digevo(), "ready", json!([{"userId": "u1", "displayName": "Ana", "providerCode": "DIG"}]));
        let quit = AtomicBool::new(false);
        choose_provider(&call, &quit, &send, (false, false), None).unwrap();
        choose_provider(&call, &quit, &send, (true, true), None).unwrap();
        let ana = SavedAccount { user_id: "u1".into(), name: "Ana".into(), provider: "Digevo".into() };
        assert_eq!(ana.label(), "Ana (Digevo)");
        assert_eq!(*offered.borrow(), [vec![ana], vec![]]);
    }

    #[test]
    fn saved_accounts_leave_out_the_active_one() {
        let saved = json!([
            {"userId": "u1", "displayName": "Ana", "providerCode": "DIG"},
            {"userId": "u2", "displayName": "", "providerCode": "NVIDIA"},
        ]);
        let others = saved_accounts(&core(nvidia_only(), "ready", saved), Some("u1"));
        assert_eq!(others, [SavedAccount { user_id: "u2".into(), name: "Account".into(), provider: "NVIDIA".into() }]);
    }

    #[test]
    fn the_lowest_ping_is_among_the_measured_regions() {
        let mut listed = regions(&json!({"regions": [
            {"name": "LATAM North", "url": "https://north.example/"},
            {"name": "LATAM West", "url": "https://west.example/"},
            {"name": "US East", "url": "https://east.example/"}
        ]}));
        assert_eq!(lowest_ping(&listed), None);
        set_pings(&mut listed, &json!({"results": [
            {"url": "https://north.example/", "pingMs": 18},
            {"url": "https://west.example/", "pingMs": 85},
            {"url": "https://east.example/", "pingMs": null, "error": "All TCP measurements failed"}
        ]}));
        assert_eq!(listed.iter().map(|r| r.ping_ms).collect::<Vec<_>>(), [Some(18), Some(85), None]);
        assert_eq!(lowest_ping(&listed).map(|r| r.name.as_str()), Some("LATAM North"));
    }

    #[test]
    fn only_a_passing_network_failure_is_tried_again() {
        let run = |error: &str, failures: u32| {
            let (calls, told) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
            let call = |_: &str, _: Value, _: u64| {
                calls.set(calls.get() + 1);
                if calls.get() <= failures { Err(error.to_owned()) } else { Ok(json!("page")) }
            };
            let result = persistent(&call, &[Duration::ZERO; 2], &|| told.set(told.get() + 1), "m", json!({}), 1);
            (result.is_ok(), calls.get(), told.get())
        };
        assert_eq!(run("m: network_error: error sending request", 1), (true, 2, 1));
        assert_eq!(run("m: request timed out", 9), (false, 3, 2));
        assert_eq!(run("m: http_unauthorized: no", 9), (false, 1, 0));
    }

    #[test]
    fn a_failed_library_is_reported_and_not_fatal() {
        let call = |_: &str, _: Value, _: u64| -> Result<Value, String> { Err("unreachable".into()) };
        let seen = std::cell::RefCell::new(Vec::new());
        show_library(&call, &|progress| seen.borrow_mut().push(matches!(progress, Progress::LibraryFailed(_))));
        assert_eq!(*seen.borrow(), [true]);
    }

    #[test]
    fn regions_need_a_name_and_an_address() {
        let listed = json!({"regions": [{"name": "Bogota", "url": "https://bog.example/"}, {"name": "", "url": "https://x/"}, {"name": "y"}]});
        assert_eq!(regions(&listed), [Region { name: "Bogota".into(), url: "https://bog.example/".into(), ping_ms: None }]);
    }
}
