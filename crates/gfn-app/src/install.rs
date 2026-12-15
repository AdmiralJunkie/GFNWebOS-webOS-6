//! Installs a newer release from the app itself, through the Homebrew Channel's service: LG lets
//! no ordinary app use its installer, and that service downloads a package, checks its SHA-256 and
//! installs it for others. TVs without it (or without root, which it needs) update by hand.
//!
//! The TV closes the app to replace it, so a root shell left behind by the same service waits for
//! the new version and opens it.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};

use crate::lang::{tr, trf};
use crate::release::{Package, Release};
use crate::{TV, Update, Updates, app_id};

const SERVICE: &str = "luna://org.webosbrew.hbchannel.service";
/// The service may have to be started first.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// Between two messages of an installation; unpacking on a slow TV says nothing for a while.
const SILENCE: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Percent.
    Downloading(u8),
    Installing,
    /// The new version is on the TV; this one has to leave for it to open.
    Done,
    Failed(String),
}

type Connection = (gfn_luna::Bus, Receiver<gfn_luna::Reply>);

/// Kept for the life of the process, which has few bus users to give out.
fn connection() -> Result<MutexGuard<'static, Connection>, String> {
    static CONNECTION: OnceLock<Result<Mutex<Connection>, String>> = OnceLock::new();
    let connection = CONNECTION.get_or_init(|| {
        let (replies_tx, replies) = channel();
        gfn_luna::Bus::open(replies_tx).map(|bus| Mutex::new((bus, replies)))
    });
    Ok(connection.as_ref().map_err(Clone::clone)?.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The next message on `call`, passing over those left from earlier calls.
fn next((_, replies): &Connection, call: u64, within: Duration) -> Option<Value> {
    loop {
        let reply = replies.recv_timeout(within).ok()?;
        if reply.call == call {
            return Some(reply.payload);
        }
    }
}

/// Whether the Homebrew Channel is here and has root.
pub fn available() -> bool {
    if !TV {
        return false;
    }
    let Ok(connection) = connection() else { return false };
    let call = connection.0.call(&format!("{SERVICE}/checkRoot"), &json!({}));
    let root = next(&connection, call, CHECK_TIMEOUT).is_some_and(|payload| payload["returnValue"] == true);
    println!("updates from the app: {}", if root { "through the Homebrew Channel" } else { "no Homebrew Channel with root" });
    root
}

/// Reports to the UI as [`Update::Install`] until `Done` or `Failed`.
pub fn start(release: &Release, updates: Updates) {
    let release = release.clone();
    let worker = move || {
        let report = |progress: Progress| drop(updates.send(Update::Install(progress)));
        let end = match install(&release, &report) {
            Ok(()) => Progress::Done,
            Err(error) => {
                eprintln!("update to {}: {error}", release.version);
                Progress::Failed(error)
            }
        };
        report(end);
    };
    if let Err(error) = std::thread::Builder::new().name("gfn-install".into()).spawn(worker) {
        eprintln!("install thread: {error}");
    }
}

fn install(release: &Release, report: &dyn Fn(Progress)) -> Result<(), String> {
    let package = release.package.as_ref().ok_or("the release has no package")?;
    let id = app_id();
    let dir = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_str()?.to_owned())).unwrap_or_default();
    let reopen = reopen_command(&dir, &id, &release.version)?;
    check_space(&dir, package)?;

    let connection = connection()?;
    let bus = &connection.0;
    println!("installing {} from {}", release.version, package.url);
    report(Progress::Downloading(0));
    let call = bus.call(&format!("{SERVICE}/install"), &json!({"id": id, "ipkUrl": package.url, "ipkHash": package.sha256, "subscribe": true}));
    let mut armed = false;
    loop {
        let payload = next(&connection, call, SILENCE)
            .ok_or_else(|| tr!("The Homebrew Channel stopped answering.", "El Homebrew Channel dejó de responder.").to_owned())?;
        match step(&payload) {
            Step::Downloading(percent) => report(Progress::Downloading(percent)),
            Step::Installing => {
                // Before the TV closes the app, which it may do at any moment from here on.
                if !armed {
                    armed = true;
                    bus.call(&format!("{SERVICE}/exec"), &json!({ "command": reopen }));
                }
                report(Progress::Installing);
            }
            Step::Finished => return Ok(()),
            Step::Failed(error) => return Err(error),
            Step::Other => {}
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Downloading(u8),
    Installing,
    Finished,
    Failed(String),
    Other,
}

/// What one message of the service's `install` says. It has no codes, only its English texts.
fn step(payload: &Value) -> Step {
    if payload["returnValue"] == false {
        return Step::Failed(payload["errorText"].as_str().unwrap_or("unknown error").to_owned());
    }
    if payload["finished"] == true {
        return Step::Finished;
    }
    let status = payload["statusText"].as_str().unwrap_or_default();
    if status.starts_with("Downloading") {
        Step::Downloading(payload["progress"].as_f64().unwrap_or(0.0).clamp(0.0, 100.0) as u8)
    } else if status.starts_with("Verifying") || status.starts_with("Installing") {
        Step::Installing
    } else {
        Step::Other
    }
}

/// The unpacked app is a little over twice its package. Said here, before anything is touched,
/// rather than found out by the TV halfway.
fn check_space(dir: &str, package: &Package) -> Result<(), String> {
    let need = package.size / 2 * 5;
    match free_space(dir) {
        Some(free) if free < need => Err(trf!(
            "It needs {} MB of free space on the TV, and there are {}. Remove an app you don't use.",
            "Necesita {} MB libres en la TV y hay {}. Borra una app que no uses.",
            need.div_ceil(1 << 20),
            free >> 20
        )),
        _ => Ok(()),
    }
}

fn free_space(dir: &str) -> Option<u64> {
    let dir = std::ffi::CString::new(dir).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(dir.as_ptr(), &mut stat) } == 0).then(|| u64::from(stat.f_bavail) * u64::from(stat.f_frsize))
}

/// Opens the app once `version` is in place and the old process is gone, or gives up. Also removes
/// the package, which the service leaves in /tmp: 10 MB of the TV's memory. All three
/// values end up in a root shell, so only a plain install path, id and version get there.
fn reopen_command(dir: &str, id: &str, version: &str) -> Result<String, String> {
    let plain = crate::sandbox::installed_at(dir, id) && !version.is_empty() && version.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    if !plain {
        return Err(format!("the app is not installed where the update expects it ({dir})"));
    }
    let pattern = format!("\"version\": *\"{}\"", version.replace('.', "\\."));
    Ok(format!(
        "(i=0; while [ $i -lt 180 ]; do i=$((i+1)); sleep 1; \
           if grep -q '{pattern}' '{dir}/appinfo.json' 2>/dev/null && ! pidof gfn-app >/dev/null; then \
             rm -f /tmp/.hbchannel-incoming-*.ipk; sleep 3; pidof gfn-app >/dev/null && exit; \
             luna-send -n 1 luna://com.webos.applicationManager/launch '{{\"id\":\"{id}\"}}' | grep -q '\"returnValue\": *true' && exit; \
           fi; done) >/dev/null 2>&1 </dev/null &"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_services_messages_are_understood() {
        assert_eq!(step(&json!({"statusText": "Downloading…"})), Step::Downloading(0));
        assert_eq!(step(&json!({"statusText": "Downloading…", "progress": 41.7})), Step::Downloading(41));
        assert_eq!(step(&json!({"statusText": "Verifying…"})), Step::Installing);
        assert_eq!(step(&json!({"statusText": "Installing…"})), Step::Installing);
        assert_eq!(step(&json!({"returnValue": true, "statusText": "Finished.", "finished": true})), Step::Finished);
        assert_eq!(step(&json!({"returnValue": false, "errorText": "Invalid file checksum"})), Step::Failed("Invalid file checksum".into()));
        assert_eq!(step(&json!({"returnValue": true})), Step::Other);
    }

    #[test]
    fn the_root_command_takes_only_plain_values() {
        let id = "io.github.gfnwebos";
        let dir = format!("/media/developer/apps/usr/palm/applications/{id}");
        let command = reopen_command(&dir, id, "1.1.0").unwrap();
        assert!(command.contains(r#"grep -q '"version": *"1\.1\.0"'"#), "{command}");
        assert!(command.contains(r#"launch '{"id":"io.github.gfnwebos"}'"#), "{command}");
        assert!(reopen_command(&dir, id, "1.1.0'; reboot; '").is_err());
        assert!(reopen_command(&dir, id, "").is_err());
        assert!(reopen_command("/tmp/x", id, "1.1.0").is_err());
    }
}
