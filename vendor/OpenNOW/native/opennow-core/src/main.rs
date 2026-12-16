#![recursion_limit = "512"]

mod account_connections;
mod artwork_cache;
mod catalog_types;
mod cloudmatch;
mod console_profiles;
mod credential_vault;
mod device_identity;
mod diagnostics;
mod frame_rate;
mod gfn;
mod language;
mod network;
mod network_test;
mod persistent_storage;
mod proxy;
mod queue_servers;
mod requests;
mod server_vpc_cache;
mod settings;
mod store_cache;
mod store_catalog_page;
mod store_index;
mod store_requests;
mod streamer;
mod version;

use fs2::FileExt;
use gfn::GfnService;
use serde_json::{Map, Value, json};
use settings::{SettingsStore, resolve_data_dir};
use std::env;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::Instant;
use streamer::StreamerService;

const PROTOCOL_VERSION: i64 = 5;
const MAXIMUM_LINE_BYTES: usize = 1024 * 1024;
static PROFILE_LOCK: OnceLock<std::fs::File> = OnceLock::new();

struct AppCore {
    session_update_gate: Mutex<()>,
    artwork: artwork_cache::ArtworkCache,
    settings: Mutex<SettingsStore>,
    gfn: Arc<GfnService>,
    streamer: StreamerService,
    diagnostics: diagnostics::DiagnosticsService,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("opennow-core: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let data_dir = resolve_data_dir(argument_value("--data-dir").map(PathBuf::from));
    if env::args_os().any(|argument| argument == "--graphics-preferences") {
        let windows_gpu_device_id = SettingsStore::windows_gpu_device_id_read_only(Some(data_dir))
            .map_err(|error| error.to_string())?;
        let stdout = io::stdout();
        return write_json(
            &mut stdout.lock(),
            &json!({"version":1,"windowsGpuDeviceId":windows_gpu_device_id}),
        );
    }
    std::fs::create_dir_all(&data_dir)
        .map_err(|error| format!("Could not initialize the data directory: {error}"))?;
    let profile_lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(data_dir.join("core.lock"))
        .map_err(|error| format!("Could not open the data directory lock: {error}"))?;
    profile_lock.try_lock_exclusive().map_err(|error| {
        if error.raw_os_error() == fs2::lock_contended_error().raw_os_error() {
            "The OpenNOW data directory is already in use".to_owned()
        } else {
            format!("Could not lock the data directory: {error}")
        }
    })?;
    PROFILE_LOCK.get_or_init(|| profile_lock);
    let (output_tx, output_rx) = mpsc::channel::<Value>();
    thread::Builder::new()
        .name("opennow-core-writer".to_owned())
        .spawn(move || {
            let stdout = io::stdout();
            let mut output = stdout.lock();
            for value in output_rx {
                if let Err(error) = write_json(&mut output, &value) {
                    eprintln!("opennow-core: output failed: {error}");
                    break;
                }
            }
        })
        .map_err(|error| error.to_string())?;
    let gfn = Arc::new(GfnService::new(data_dir.clone())?);
    let core = Arc::new(AppCore {
        session_update_gate: Mutex::new(()),
        artwork: artwork_cache::ArtworkCache::new(&data_dir, output_tx.clone()),
        settings: Mutex::new(
            SettingsStore::load(Some(data_dir.clone())).map_err(|error| error.to_string())?,
        ),
        gfn,
        streamer: StreamerService::new(),
        diagnostics: diagnostics::DiagnosticsService::new(&data_dir)
            .map_err(|error| format!("Could not initialize diagnostics: {error}"))?,
    });
    let requests = Arc::new(requests::Requests::default());
    let stdin = io::stdin();

    for line in stdin.lock().lines() {
        let line = line.map_err(|error| error.to_string())?;
        if line.len() > MAXIMUM_LINE_BYTES {
            return Err("protocol line exceeds the size limit".to_owned());
        }
        let message: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => return Err("malformed JSON protocol message".to_owned()),
        };
        if message["type"] == "cancel" {
            if let Some(id) = message["id"].as_str() {
                requests.cancel(id);
            }
            continue;
        }
        if message["type"] == "ack" {
            if let Some(id) = message["id"].as_str() {
                requests.acknowledge(id);
            }
            continue;
        }
        if message["type"] != "request" {
            return Err("unknown protocol message".to_owned());
        }
        let id = message["id"].as_str().unwrap_or_default().to_owned();
        let method = message["method"].as_str().unwrap_or_default().to_owned();
        let params = message.get("params").cloned().unwrap_or_else(|| json!({}));
        if id.is_empty() || method.is_empty() {
            output_tx.send(json!({"type":"response", "id":id, "ok":false, "error":{"code":"invalid_request", "message":"Request requires string id and method"}}))
                .map_err(|error| error.to_string())?;
            continue;
        }
        let Some(permit) = requests.admit(&id, &method) else {
            output_tx.send(json!({"type":"response", "id":id, "ok":false, "error":{"code":"busy", "message":"Core request limit reached"}}))
                .map_err(|error| error.to_string())?;
            continue;
        };

        let worker_core = Arc::clone(&core);
        let worker_output = output_tx.clone();
        thread::Builder::new().name(format!("opennow-rpc-{id}")).spawn(move || {
            let started = Instant::now();
            let result = requests::scope(permit.token.clone(), || {
                requests::check().map_err(|error| (error.code.to_owned(), error.message))?;
                dispatch(&method, &params, &worker_core)
            });
            let outcome = match &result {
                Ok(_) => "ok",
                Err((code, _)) => code.as_str(),
            };
            worker_core.diagnostics.record(
                "rpc",
                &method,
                format!("outcome={outcome} durationMs={}", started.elapsed().as_millis()),
            );
            let was_cancelled = permit.token.cancelled();
            if method == "session.create"
                && let Err((code, message)) = &result
                && code == "session_cleanup_pending"
            {
                let _ = worker_output.send(json!({"type":"event","name":"session.cleanup.pending",
                    "payload":{"code":code,"message":message}}));
            }
            if method == "session.create"
                && let Ok((value, _)) = &result
                && let Some(session_id) = value["session"]["sessionId"].as_str()
            {
                let delivered = !was_cancelled && worker_output.send(json!({"type":"response", "id":id, "ok":true, "result":value})).is_ok();
                let accepted = delivered && permit.token.await_acceptance(std::time::Duration::from_secs(10));
                let cleanup = worker_core.gfn.finish_session_create(session_id, accepted);
                worker_core.diagnostics.record("session", "allocation-handoff", format!(
                    "accepted={accepted} cleanup={}", cleanup.as_ref().map_or_else(|error| error.code, |()| "ok")
                ));
                if let Err(error) = cleanup {
                    let _ = worker_output.send(json!({"type":"event","name":"session.cleanup.pending","payload":{
                        "sessionId":session_id,"code":error.code,"message":"The cancelled cloud session could not be closed. End it before starting another game."
                    }}));
                }
                return;
            }
            if !was_cancelled {
                match result {
                    Ok((value, event)) => {
                        if let Some(("settings.changed", payload)) = &event {
                            let _ = worker_output.send(json!({"type":"event", "name":"settings.changed", "payload":payload}));
                        }
                        let _ = worker_output.send(json!({"type":"response", "id":id, "ok":true, "result":value}));
                        if let Some((name, payload)) = event && name != "settings.changed" {
                            let _ = worker_output.send(json!({"type":"event", "name":name, "payload":payload}));
                        }
                    }
                    Err((code, message)) => {
                        let _ = worker_output.send(json!({"type":"response", "id":id, "ok":false, "error":{"code":code, "message":message}}));
                    }
                }
            }
            drop(permit);
        }).map_err(|error| error.to_string())?;
    }
    Ok(())
}

type DispatchResult = Result<(Value, Option<(&'static str, Value)>), (String, String)>;

fn dispatch(method: &str, params: &Value, core: &AppCore) -> DispatchResult {
    let session_transition = matches!(
        method,
        "session.create" | "session.claim" | "session.poll" | "streamer.start" | "streamer.prepare"
    );
    let _session_update_guard = if session_transition {
        Some(core.session_update_gate.try_lock().map_err(|_| {
            (
                "session_update_busy".to_owned(),
                "A session transition is in progress".to_owned(),
            )
        })?)
    } else {
        None
    };
    match method {
        "core.hello" => {
            if params["protocolVersion"].as_i64() != Some(PROTOCOL_VERSION) {
                return Err((
                    "incompatible_protocol".to_owned(),
                    "Shell and core protocol versions differ".to_owned(),
                ));
            }
            Ok((
                json!({"protocolVersion":PROTOCOL_VERSION, "coreVersion":version::APPLICATION_VERSION, "capabilities":["settings", "gfn.deviceAuth", "gfn.providers", "gfn.publicCatalog", "catalog.storePages.v1", "catalog.libraryPages.v1", "catalog.metadata.v1", "account.syncObservation.v1", "catalog.languages.v1", "queue.servers.v1", "catalog.storeLocal.v1", "gfn.accountLibrary", "gfn.regions", "gfn.subscription", "gfn.cloudmatch", "sessionProxy", "catalogArtworkCache.v1", "nativeStreamer.v7", "nativeStreamer.ownedNvstNegotiation", "nativeStreamer.dynamicSurface", "osCredentialStore", "electronAccountMigration", "redactedDiagnostics", "social.capabilitySurface"]}),
                None,
            ))
        }
        "app.status" => Ok((
            json!({"status":"ready", "version":version::APPLICATION_VERSION}),
            None,
        )),
        "social.capabilities.get" => Ok((
            json!({
                "friendsAvailable":false,
                "presenceAvailable":false,
                "invitesAvailable":false,
                "localControllerJoin":true,
                "reason":"NVIDIA does not expose the GeForce NOW friends, presence, or invitation service to third-party clients. OpenNOW will not display invented contacts or claim invitations were sent."
            }),
            None,
        )),
        "settings.get" => Ok((
            json!({"settings":core.settings.lock().expect("settings poisoned").all(),
                "keyboardLayouts":language::keyboard_choices()}),
            None,
        )),
        "settings.choices.get" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            Ok((
                json!({"colorQualities":streamer::StreamerService::color_quality_choices(
                &settings, &params["runtimeCapabilities"]),
                "codecs":streamer::StreamerService::codec_choices(
                &settings, &params["runtimeCapabilities"]),
                "frameRates":frame_rate::frame_rate_choices(
                &settings, &params["runtimeCapabilities"])}),
                None,
            ))
        }
        "settings.set" => {
            let key = params["key"].as_str().ok_or((
                "invalid_params".to_owned(),
                "settings.set requires a key".to_owned(),
            ))?;
            let value = params.get("value").cloned().ok_or((
                "invalid_params".to_owned(),
                "settings.set requires a value".to_owned(),
            ))?;
            if key == "region" {
                let provider = params["providerIdpId"].as_str().unwrap_or("");
                let event = core.gfn.with_region_provider(provider, || {
                    let mut settings = core.settings.lock().expect("settings poisoned");
                    let applied = settings.set_provider_region(provider, value).map_err(|message| gfn::ServiceError { code: "invalid_setting", message })?;
                    Ok(json!({"key":key,"value":applied,"changes":{
                        "regionProviderIdpId":provider,"providerRegions":settings.all()["providerRegions"]
                    }}))
                }).map_err(gfn_error)?;
                return Ok((event.clone(), Some(("settings.changed", event))));
            }
            let mut settings = core.settings.lock().expect("settings poisoned");
            let codec_before = settings.all()["codec"].clone();
            let fallback_before = settings.all()["fallbackCodec"].clone();
            let applied = settings
                .set(key, value)
                .map_err(|message| ("invalid_setting".to_owned(), message))?;
            let mut event = json!({"key":key, "value":applied});
            if key == "colorQuality" {
                // An explicitly saved codec the new color mode cannot use is
                // healed toward Auto in the same save; report the repair so the
                // shell follows it without re-reading all settings.
                let current = settings.all();
                let mut changes = Map::new();
                if current["codec"] != codec_before {
                    changes.insert("codec".to_owned(), current["codec"].clone());
                }
                if current["fallbackCodec"] != fallback_before {
                    changes.insert("fallbackCodec".to_owned(), current["fallbackCodec"].clone());
                }
                if !changes.is_empty() {
                    event["changes"] = Value::Object(changes);
                }
            }
            if key == "launchInConsoleMode" && applied == json!(false) {
                event["changes"] = json!({"switchToConsoleOnPad": false});
            } else if key == "themePack" {
                let values = settings.all();
                event["changes"] = json!({
                    "appTheme": values["appTheme"],
                    "themeAccentOverride": values["themeAccentOverride"]
                });
            } else if key == "appAccentColor" {
                event["changes"] = json!({"themeAccentOverride": true});
            }
            if key == "microphoneMode" && applied == json!("voice-activity") {
                event["changes"] = json!({"microphoneDeviceId": ""});
            }
            Ok((event.clone(), Some(("settings.changed", event))))
        }
        "settings.shortcuts.update" => {
            let bindings = core
                .settings
                .lock()
                .expect("settings poisoned")
                .set_shortcuts(&params["bindings"])
                .map_err(|message| ("invalid_setting".to_owned(), message))?;
            let (key, value) = bindings
                .iter()
                .next()
                .map(|(key, value)| (key.clone(), value.clone()))
                .expect("shortcut transaction applies at least one binding");
            let event = json!({"key":key, "value":value, "changes":bindings});
            Ok((
                json!({"bindings":bindings}),
                Some(("settings.changed", event)),
            ))
        }
        "settings.reset" => {
            let values = core
                .settings
                .lock()
                .expect("settings poisoned")
                .reset()
                .map_err(|message| ("settings_write_failed".to_owned(), message))?;
            Ok((
                json!({"settings":values}),
                Some(("settings.reset", json!({}))),
            ))
        }
        "auth.providers.list" => core
            .gfn
            .providers()
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.device.start" => core
            .gfn
            .start_device_login(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.device.poll" => core
            .gfn
            .poll_device_login(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.device.complete" => core
            .gfn
            .complete_device_login(params)
            .map(|value| (value.clone(), Some(("auth.session.changed", value))))
            .map_err(gfn_error),
        "auth.device.cancel" => core
            .gfn
            .cancel_device_login(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.session.get" => core
            .gfn
            .session()
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.logout" => {
            let value = core.gfn.logout().map_err(gfn_error)?;
            Ok((value.clone(), Some(("auth.session.changed", value))))
        }
        "auth.accounts.logoutAll" => {
            let value = core.gfn.logout_all().map_err(gfn_error)?;
            Ok((value.clone(), Some(("auth.session.changed", value))))
        }
        "auth.accounts.list" => core
            .gfn
            .saved_accounts()
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.accounts.switch" => core
            .gfn
            .switch_account(params)
            .map(|value| (value.clone(), Some(("auth.session.changed", value))))
            .map_err(gfn_error),
        "auth.accounts.remove" => core
            .gfn
            .remove_account(params)
            .map(|value| (value.clone(), Some(("auth.session.changed", value))))
            .map_err(gfn_error),
        "auth.pin.status" => core
            .gfn
            .pin_status(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.pin.set" => core
            .gfn
            .set_pin(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.pin.clear" => core
            .gfn
            .clear_pin(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "auth.pin.verify" => core
            .gfn
            .verify_pin(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "catalog.public.list" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .public_catalog(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.library.list" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .library_catalog(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.game.get" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .catalog_game(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.launch.inspect" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .catalog_launch_inspect(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.launch.store.inspect" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .store_launch_inspect(params, None, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.favorites.list" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .catalog_favorites(&settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.favorites.add"
        | "catalog.favorites.remove"
        | "catalog.ownership.add"
        | "catalog.ownership.remove"
        | "catalog.ownership.select" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .catalog_mutate(method, params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.definitions.get" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .catalog_definitions(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.languages.get" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .catalog_languages(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.store.local" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .store_local_catalog(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.store.list" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .store_catalog(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "catalog.store.presentation" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .store_presentation(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "artwork.resolve" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.artwork
                .resolve(params, &settings)
                .map(|value| (value, None))
                .map_err(|message| ("invalid_params".to_owned(), message))
        }
        "network.regions.list" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .regions(&settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "network.regions.ping" => network::ping_regions(params)
            .map(|value| (value, None))
            .map_err(|message| ("region_ping_failed".to_owned(), message)),
        "queue.servers.list" => queue_servers::list()
            .map(|value| (value, None))
            .map_err(gfn_error),
        "account.subscription.get" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .subscription(&settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.connections.list" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .account_connections(&settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.connections.sync" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .sync_account_connection(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.connections.unlink" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .unlink_account_connection(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.connections.link.start" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .start_account_link(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.connections.link.poll" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .poll_account_link(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.connections.sync.status" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .account_sync_status(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.connections.sync.cancel" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .account_sync_status(
                    &json!({"operationId":params["operationId"],"cancelObservation":true}),
                    &settings,
                )
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "account.storage.locations" => core
            .gfn
            .persistent_storage_locations(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "account.storage.reset" => core
            .gfn
            .reset_persistent_storage(params)
            .map(|value| (value, None))
            .map_err(gfn_error),
        "session.create" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            let settings = if !params["runtimeCapabilities"].is_null() {
                StreamerService::embedded_session_settings(
                    &settings,
                    &params["runtimeCapabilities"],
                )
                .map_err(streamer_error)?
            } else {
                core.streamer
                    .validate_codec(&settings)
                    .map_err(streamer_error)?;
                settings
            };
            core.gfn
                .create_session(params, &settings)
                .map(|value| (value.clone(), Some(("session.changed", value))))
                .map_err(gfn_error)
        }
        "session.poll" => core
            .gfn
            .poll_session(params)
            .map(|value| {
                (
                    value.clone(),
                    (params["recoveryMode"] != true).then_some(("session.changed", value)),
                )
            })
            .map_err(gfn_error),
        "session.stop" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .stop_session(params, &settings)
                .map(|value| (value.clone(), Some(("session.changed", value))))
                .map_err(gfn_error)
        }
        "session.active.get" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .reconcile_active_session(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "session.remote.list" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .remote_sessions(params, &settings)
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "session.claim" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .claim_session(params, &settings)
                .map(|value| (value.clone(), Some(("session.changed", value))))
                .map_err(gfn_error)
        }
        "session.ad.report" => core
            .gfn
            .report_session_ad(params)
            .map(|value| (value.clone(), Some(("session.changed", value))))
            .map_err(gfn_error),
        "streamer.detect" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.streamer
                .detect(&settings)
                .map(|value| (value, None))
                .map_err(streamer_error)
        }
        "streamer.start" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.streamer
                .start(params, &settings)
                .map(|value| (value.clone(), Some(("streamer.changed", value))))
                .map_err(streamer_error)
        }
        "streamer.prepare" => {
            let settings = core.settings.lock().expect("settings poisoned").all();
            core.gfn
                .prepare_owned_stream(params, |owned| {
                    core.streamer
                        .prepare_embedded(owned, &settings)
                        .map_err(|error| gfn::ServiceError {
                            code: error.code,
                            message: error.message,
                        })
                })
                .inspect_err(|error| {
                    core.diagnostics.record(
                        "streamer",
                        "prepare_profile",
                        diagnostics::stream_profile_evidence(&params["session"]).to_string(),
                    );
                    core.diagnostics.record(
                        "streamer",
                        "prepare_rejected",
                        diagnostics::runtime_failure_reason(&error.message),
                    );
                })
                .map(|value| (value, None))
                .map_err(gfn_error)
        }
        "streamer.status.get" => Ok((core.streamer.status(), None)),
        "streamer.stop" => core
            .streamer
            .stop(params["reason"].as_str().unwrap_or("session stopped"))
            .map(|value| (value.clone(), Some(("streamer.changed", value))))
            .map_err(streamer_error),
        "streamer.input.pause" => core
            .streamer
            .set_input_paused(params["paused"].as_bool().unwrap_or(true))
            .map(|value| (value, None))
            .map_err(streamer_error),
        "streamer.control" => core
            .streamer
            .control(params["action"].as_str().unwrap_or_default())
            .map(|value| (value, None))
            .map_err(streamer_error),
        "streamer.surface.update" => core
            .streamer
            .update_surface(params)
            .map(|value| (value, None))
            .map_err(streamer_error),
        "diagnostics.snapshot" => Ok((core.diagnostics.snapshot(), None)),
        "diagnostics.export" => {
            let runtime = json!({
                "schemaVersion": 1,
                "kind": "opennow.acceptance",
                "generatedAtMs": streamer::unix_time_millis().to_string(),
                "applicationVersion": version::APPLICATION_VERSION,
                "os": std::env::consts::OS,
                "cpuArchitecture": std::env::consts::ARCH,
                "streamer": core.streamer.acceptance_snapshot(),
                "nativeRuntime": diagnostics::native_runtime_evidence(&params["runtimeCapabilities"]),
                "shell": diagnostics::embedded_drop_evidence(params)
            });
            core.diagnostics
                .export_with_runtime(Some(&runtime))
                .map(|value| (value, None))
                .map_err(|error| ("diagnostics_export_failed".to_owned(), error.to_string()))
        }
        "cache.delete" => Ok((core.gfn.clear_cache(), Some(("cache.changed", json!({}))))),
        _ => Err((
            "method_not_found".to_owned(),
            format!("Unknown core method: {method}"),
        )),
    }
}

fn gfn_error(error: gfn::ServiceError) -> (String, String) {
    (error.code.to_owned(), error.message)
}

fn streamer_error(error: streamer::StreamerError) -> (String, String) {
    (error.code.to_owned(), error.message)
}

fn write_json(output: &mut impl Write, value: &Value) -> Result<(), String> {
    serde_json::to_writer(&mut *output, value).map_err(|error| error.to_string())?;
    output
        .write_all(b"\n")
        .and_then(|_| output.flush())
        .map_err(|error| error.to_string())
}

fn argument_value(name: &str) -> Option<String> {
    let arguments: Vec<String> = env::args().collect();
    arguments
        .windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}
