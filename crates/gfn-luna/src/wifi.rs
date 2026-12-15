//! Keeps the TV's Wi-Fi on its channel during a stream.
//!
//! webOS keeps listening for Wi-Fi Direct peers (phones that want to share their screen), which
//! takes the radio off the network's channel again and again. On a 65UM7400PDA (webOS 4.10.2) the
//! network worked for 300 ms and then stopped for 480 ms, for ever; with listening off the longest
//! ping fell from 463 ms to 7 ms. Only listening is switched off, and back on afterwards; Wi-Fi
//! Direct itself stays as it was.

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};

use crate::Bus;

const SERVICE: &str = "luna://com.webos.service.wifi/p2p";
const TIMEOUT: Duration = Duration::from_secs(3);

/// Listening is off until this is dropped.
#[must_use]
pub struct Quiet(());

impl Quiet {
    /// `None` if the TV was not listening, or will not say or stop.
    pub fn start() -> Option<Self> {
        match call("getstate", &json!({})).and_then(|state| if listening(&state) { set_listening(false).map(|()| true) } else { Ok(false) }) {
            Ok(true) => {
                println!("wifi: not listening for Wi-Fi Direct during the stream");
                Some(Self(()))
            }
            Ok(false) => None,
            Err(error) => {
                eprintln!("wifi: {error}");
                None
            }
        }
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        match set_listening(true) {
            Ok(()) => println!("wifi: listening for Wi-Fi Direct again"),
            Err(error) => eprintln!("wifi: {error}"),
        }
    }
}

fn listening(state: &Value) -> bool {
    state["P2P"] == "enabled" && state["listenState"] == "enabled"
}

fn set_listening(on: bool) -> Result<(), String> {
    call("setstate", &json!({ "listenState": if on { "enabled" } else { "disabled" } })).map(drop)
}

fn call(method: &str, payload: &Value) -> Result<Value, String> {
    // Kept for the life of the process, as a process has few bus users to give out.
    static CONNECTION: OnceLock<Result<Mutex<(Bus, Receiver<crate::Reply>)>, String>> = OnceLock::new();
    let connection = CONNECTION.get_or_init(|| {
        let (replies_tx, replies) = channel();
        Bus::open(replies_tx).map(|bus| Mutex::new((bus, replies)))
    });
    let connection = connection.as_ref().map_err(Clone::clone)?.lock().unwrap_or_else(|e| e.into_inner());
    let (bus, replies) = &*connection;
    let id = bus.call(&format!("{SERVICE}/{method}"), payload);
    loop {
        let reply = replies.recv_timeout(TIMEOUT).map_err(|_| format!("{method}: no answer"))?;
        if reply.call != id {
            continue;
        }
        return if reply.payload["returnValue"] == true { Ok(reply.payload) } else { Err(format!("{method}: {}", reply.payload)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_listening_tv_is_changed() {
        assert!(listening(&json!({"P2P": "enabled", "listenState": "enabled"})));
        assert!(!listening(&json!({"P2P": "enabled", "listenState": "disabled"})));
        assert!(!listening(&json!({"P2P": "disabled", "listenState": "disabled"})));
        assert!(!listening(&json!({})));
    }
}
