//! Keeps the TV's Wi-Fi on its channel during a stream.
//!
//! webOS keeps listening for Wi-Fi Direct peers (phones that want to share their screen), which
//! takes the radio off the network's channel again and again. On a 65UM7400PDA (webOS 4.10.2) the
//! network worked for 300 ms and then stopped for 480 ms, for ever; with listening off the longest
//! ping fell from 463 ms to 7 ms. Only listening is switched off, and back on afterwards; Wi-Fi
//! Direct itself stays as it was.

use std::time::Duration;

use serde_json::{Value, json};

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
    crate::request(&format!("{SERVICE}/{method}"), payload, TIMEOUT).map_err(|error| format!("{method}: {error}"))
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
