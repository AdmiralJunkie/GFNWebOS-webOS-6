//! The app sandbox on 2019 Realtek TVs (k5lp, k3lp boards) leaves out `/dev/rtkmem`, without which
//! the TV's graphics and video libraries crash as SDL starts (seen on a 65UM7400PDA). Running LG's `jailer` once with the `native` profile
//! adds the device to the app's sandbox for good, which needs root: the Homebrew Channel's service
//! runs it. Found by the Homebrew Channel (webosbrew/webos-homebrew-channel#202) and plx-native
//! (GLinnik21/plx-native#74) projects, whose repair this follows.

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::{Value, json};

use crate::{TV, app_id};

const DEVICE: &str = "/dev/rtkmem";
const MACHINE: &str = "/etc/prefs/properties/machineName";
const DONE: &str = "gfn-sandbox-ok";
const NOT_ROOT: &str = "gfn-sandbox-not-root";
const REPAIR_TIMEOUT: Duration = Duration::from_secs(20);
const NOTIFY_TIMEOUT: Duration = Duration::from_secs(3);

/// Adds the device to the sandbox if this is one of those TVs and it is missing. The app goes on
/// either way; if the repair fails it will probably crash, so a notification says why.
pub fn repair_if_needed() {
    let affected = TV && std::fs::read_to_string(MACHINE).is_ok_and(|name| affected(&name));
    if !affected || Path::new(DEVICE).exists() {
        return;
    }
    let result = repair();
    println!("the sandbox lacks {DEVICE}; repair: {result:?}");
    if let Err(error) = result {
        notify(&format!("GFN webOS: this TV hides its video decoder from the app. {error}"));
    }
}

fn affected(machine: &str) -> bool {
    let machine = machine.trim();
    machine.starts_with("k5lp") || machine.starts_with("k3lp")
}

fn repair() -> Result<(), String> {
    let dir = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.to_str()?.to_owned()));
    let command = command(dir.as_deref().unwrap_or_default(), &app_id())?;
    let reply = call("luna://org.webosbrew.hbchannel.service/exec", &json!({ "command": command }), REPAIR_TIMEOUT)?;
    outcome(&reply)?;
    if Path::new(DEVICE).exists() { Ok(()) } else { Err("Start the app once more.".into()) }
}

fn notify(message: &str) {
    if let Err(error) = call("luna://com.webos.notification/createToast", &json!({ "message": message }), NOTIFY_TIMEOUT) {
        eprintln!("notification: {error}");
    }
}

fn call(uri: &str, payload: &Value, timeout: Duration) -> Result<Value, String> {
    let (replies_tx, replies) = channel();
    let bus = gfn_luna::Bus::open(replies_tx)?;
    bus.call(uri, payload);
    replies.recv_timeout(timeout).map(|reply| reply.payload).map_err(|_| format!("No answer from {uri}."))
}

/// Whether `id` is a plain app id and `dir` where the TV installs it: both safe to quote in a shell.
pub fn installed_at(dir: &str, id: &str) -> bool {
    let plain = !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'));
    plain && ["/media/developer", "/media/cryptofs"].iter().any(|root| dir == format!("{root}/apps/usr/palm/applications/{id}"))
}

/// Both values end up in a root shell, so nothing but a plain install path and id gets there.
fn command(dir: &str, id: &str) -> Result<String, String> {
    if !installed_at(dir, id) {
        return Err(format!("The app is not installed where the repair expects it ({dir})."));
    }
    Ok(format!(
        "if [ \"$(id -u)\" != 0 ]; then printf {NOT_ROOT}; \
         elif /usr/bin/jailer -t native -p '{dir}' -i '{id}' /bin/true >/dev/null 2>&1 && [ -c '/var/palm/jail/{id}{DEVICE}' ]; \
         then printf {DONE}; else exit 74; fi"
    ))
}

fn outcome(reply: &Value) -> Result<(), String> {
    match reply["stdoutString"].as_str() {
        Some(DONE) if reply["returnValue"] == true => Ok(()),
        Some(NOT_ROOT) => Err("The Homebrew Channel has no root access on this TV.".into()),
        _ => Err(format!("The Homebrew Channel answered: {}", reply["errorText"].as_str().unwrap_or("the command failed"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_realtek_boards_of_2019_are_affected() {
        assert!(affected("k5lp\n"));
        assert!(affected("k3lp"));
        assert!(!affected("k6lp"));
        assert!(!affected("m16p3"));
    }

    #[test]
    fn the_root_command_takes_only_a_plain_install_path() {
        let id = "io.github.gfnwebos";
        let dir = format!("/media/developer/apps/usr/palm/applications/{id}");
        assert!(command(&dir, id).unwrap().contains(&format!("jailer -t native -p '{dir}' -i '{id}' /bin/true")));
        assert!(command("/tmp/x", id).is_err());
        assert!(command("/media/developer/apps/usr/palm/applications/a';reboot;'", "a';reboot;'").is_err());
        assert!(command("", "").is_err());
    }

    #[test]
    fn only_the_marker_counts_as_repaired() {
        assert!(outcome(&json!({"returnValue": true, "stdoutString": DONE})).is_ok());
        assert!(outcome(&json!({"returnValue": true, "stdoutString": NOT_ROOT})).unwrap_err().contains("root"));
        assert!(outcome(&json!({"returnValue": true, "stdoutString": ""})).is_err());
        assert!(outcome(&json!({"returnValue": false, "errorText": "Service does not exist"})).unwrap_err().contains("does not exist"));
    }
}
