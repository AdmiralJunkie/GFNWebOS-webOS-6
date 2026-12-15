//! Installs a newer release from the app itself: downloads its package, checks the SHA-256 GitHub
//! gives for it and hands it to the TV's installer.
//!
//! The installer refuses apps, but answers `luna-send-pub`, the tool LG leaves in every app's
//! sandbox for Developer Mode; a rooted TV answers it too. No root and no other app are needed.
//!
//! The TV closes the app to replace it, so a shell left behind waits for the new version and
//! opens it.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::lang::{tr, trf};
use crate::release::{Package, Release, VERSION};
use crate::{TV, Update, Updates, app_id};

const SENDER: &str = "/usr/bin/luna-send-pub";
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
/// Between two messages of the installer; unpacking on a slow TV says nothing for a while.
const SILENCE: Duration = Duration::from_secs(180);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// Percent.
    Downloading(u8),
    Installing,
    /// The new version is on the TV; this one has to leave for it to open.
    Done,
    Failed(String),
}

/// Calls `uri` and hands every answer to `each` until it returns something, or gives up after
/// `silence` without one.
fn call<T>(uri: &str, payload: &Value, silence: Duration, mut each: impl FnMut(&Value) -> Option<T>) -> Result<T, String> {
    let mut sender = Command::new(SENDER)
        .args(["-i", uri, &payload.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{SENDER}: {error}"))?;
    let output = sender.stdout.take().ok_or("no output")?;
    let (answers_tx, answers) = channel();
    let reader = std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if let Ok(answer) = serde_json::from_str::<Value>(&line) {
                if answers_tx.send(answer).is_err() {
                    return;
                }
            }
        }
    });
    let result = loop {
        match answers.recv_timeout(silence) {
            Ok(answer) => {
                if let Some(result) = each(&answer) {
                    break Ok(result);
                }
            }
            Err(_) => break Err(tr!("The TV's installer doesn't answer.", "El instalador de la TV no responde.").to_owned()),
        }
    };
    let _ = sender.kill();
    let _ = sender.wait();
    let _ = reader.join();
    result
}

/// Whether the TV lets the app use its installer. Asks for the list of installed apps, which takes
/// the same permission and changes nothing.
pub fn available() -> bool {
    if !TV {
        return false;
    }
    let answer = call("luna://com.webos.applicationManager/dev/listApps", &json!({}), CHECK_TIMEOUT, |answer| Some(lists_apps(answer)));
    println!("updates from the app: {answer:?}");
    answer == Ok(true)
}

fn lists_apps(answer: &Value) -> bool {
    answer["returnValue"] != false && answer["apps"].is_array()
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
    // In memory, not on the partition the app is about to need room on.
    let file = PathBuf::from(format!("/tmp/{id}-update.ipk"));
    let reopen = reopen_command(&dir, &id, &release.version, &file)?;
    check_space(&dir, package)?;

    println!("installing {} from {}", release.version, package.url);
    report(Progress::Downloading(0));
    let result = download(package, &file, report).and_then(|()| {
        report(Progress::Installing);
        // Before the TV closes the app, which it may do at any moment from here on.
        leave_behind(&reopen).map_err(|error| error.to_string())?;
        let payload = json!({"id": id, "ipkUrl": file, "subscribe": true});
        call("luna://com.webos.appInstallService/dev/install", &payload, SILENCE, |answer| {
            println!("installer: {answer}");
            outcome(answer)
        })?
    });
    let _ = std::fs::remove_file(&file);
    result
}

/// Nothing is installed unless every byte is the one GitHub published.
fn download(package: &Package, file: &Path, report: &dyn Fn(Progress)) -> Result<(), String> {
    let failed = |error: String| trf!("The download failed: {error}", "La descarga falló: {error}");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_global(Some(DOWNLOAD_TIMEOUT))
        .user_agent(format!("gfn-webos/{VERSION}"))
        .build()
        .into();
    let mut response = agent.get(&package.url).call().map_err(|e| failed(e.to_string()))?;
    let body = response.body_mut().with_config().limit(package.size + 1).reader();
    // Made anew, so that it is this app's own and no other app can write to it.
    let _ = std::fs::remove_file(file);
    let out = std::fs::OpenOptions::new().write(true).create_new(true).open(file).map_err(|e| failed(e.to_string()))?;
    let sha256 = copy(body, out, package.size, &mut |percent| report(Progress::Downloading(percent))).map_err(|e| failed(e.to_string()))?;
    if sha256 != package.sha256 {
        return Err(tr!("The downloaded file is damaged. Try again.", "El archivo descargado está dañado. Intenta de nuevo.").to_owned());
    }
    Ok(())
}

/// Copies `body` to `out` telling how far it is, and returns its SHA-256.
fn copy(mut body: impl Read, mut out: impl Write, size: u64, progress: &mut dyn FnMut(u8)) -> std::io::Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let (mut done, mut told) = (0u64, 0);
    loop {
        let read = body.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        out.write_all(&buffer[..read])?;
        hash.update(&buffer[..read]);
        done += read as u64;
        let percent = (done * 100 / size.max(1)).min(100) as u8;
        if percent != told {
            told = percent;
            progress(percent);
        }
    }
    out.flush()?;
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// What one answer of the installer means: nothing yet, installed, or why not.
fn outcome(answer: &Value) -> Option<Result<(), String>> {
    const INSTALLED: i64 = 30;
    let details = &answer["details"];
    let text = |value: &Value| value.as_str().map(str::to_owned);
    if answer["returnValue"] == false || !details["errorCode"].is_null() {
        let why = text(&details["reason"]).or_else(|| text(&answer["errorText"])).unwrap_or_else(|| answer.to_string());
        return Some(Err(why));
    }
    (answer["statusValue"] == INSTALLED).then_some(Ok(()))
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

/// Opens the app once `version` is in place and the old process is gone, or gives up.
fn reopen_command(dir: &str, id: &str, version: &str, file: &Path) -> Result<String, String> {
    let plain = crate::sandbox::installed_at(dir, id) && !version.is_empty() && version.bytes().all(|c| c.is_ascii_digit() || c == b'.');
    if !plain {
        return Err(format!("the app is not installed where the update expects it ({dir})"));
    }
    let pattern = format!("\"version\": *\"{}\"", version.replace('.', "\\."));
    let file = file.display();
    Ok(format!(
        "i=0; while [ $i -lt 180 ]; do i=$((i+1)); sleep 1; \
           if grep -q '{pattern}' '{dir}/appinfo.json' 2>/dev/null && ! pidof gfn-app >/dev/null; then \
             rm -f '{file}'; sleep 3; pidof gfn-app >/dev/null && exit; \
             {SENDER} -n 1 luna://com.webos.applicationManager/launch '{{\"id\":\"{id}\"}}' | grep -q '\"returnValue\": *true' && exit; \
           fi; done"
    ))
}

/// Runs `command` in a session of its own, which the TV leaves alone when it closes the app.
fn leave_behind(command: &str) -> std::io::Result<()> {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", command]).current_dir("/").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    unsafe {
        shell.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    shell.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installers_answers_are_understood() {
        assert_eq!(outcome(&json!({"subscribed": true, "returnValue": true})), None);
        assert_eq!(outcome(&json!({"statusValue": 2, "details": {"state": "installing", "packageId": "a"}})), None);
        assert_eq!(outcome(&json!({"statusValue": 30, "details": {"state": "installed", "packageId": "a"}})), Some(Ok(())));
        let failed = json!({"statusValue": 22, "details": {"state": "install failed", "errorCode": -5, "reason": "FAILED_IPKG_INSTALL"}});
        assert_eq!(outcome(&failed), Some(Err("FAILED_IPKG_INSTALL".into())));
        let refused = json!({"returnValue": false, "errorCode": -1, "errorText": "Denied method call"});
        assert_eq!(outcome(&refused), Some(Err("Denied method call".into())));
    }

    #[test]
    fn a_refused_list_of_apps_means_updating_by_hand() {
        assert!(lists_apps(&json!({"apps": [], "returnValue": true})));
        assert!(!lists_apps(&json!({"returnValue": false, "errorCode": -1, "errorText": "Denied method call"})));
        assert!(!lists_apps(&json!({"returnValue": true})));
    }

    #[test]
    fn a_download_is_copied_hashed_and_told_in_percent() {
        let body = vec![7u8; 200 * 1024];
        let (mut out, mut told) = (Vec::new(), Vec::new());
        let sha256 = copy(body.as_slice(), &mut out, body.len() as u64, &mut |percent| told.push(percent)).unwrap();
        assert_eq!(out, body);
        assert_eq!(told.last(), Some(&100));
        assert_eq!(sha256, format!("{:x}", Sha256::digest(&body)));
        assert_eq!(copy(&b"abc"[..], std::io::sink(), 3, &mut |_| {}).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn the_shell_left_behind_takes_only_plain_values() {
        let (id, file) = ("io.github.gfnwebos", Path::new("/tmp/io.github.gfnwebos-update.ipk"));
        let dir = format!("/media/developer/apps/usr/palm/applications/{id}");
        let command = reopen_command(&dir, id, "1.1.0", file).unwrap();
        assert!(command.contains(r#"grep -q '"version": *"1\.1\.0"'"#), "{command}");
        assert!(command.contains(r#"launch '{"id":"io.github.gfnwebos"}'"#), "{command}");
        assert!(reopen_command(&dir, id, "1.1.0'; reboot; '", file).is_err());
        assert!(reopen_command(&dir, id, "", file).is_err());
        assert!(reopen_command("/tmp/x", id, "1.1.0", file).is_err());
    }
}
