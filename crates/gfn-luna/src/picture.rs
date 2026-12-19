//! Puts the TV's picture modes on Game during a stream, and back afterwards.
//!
//! An LG TV processes the picture after the decoder (motion smoothing, noise reduction, local
//! dimming) in every picture mode but Game, which adds latency that nothing in the app can see or
//! measure. SDR and HDR pictures each keep their own mode.
//!
//! The SDR mode is changed for the whole stream ([`GameMode`]). The HDR one cannot be: on a
//! 65UM7400PDA (webOS 4.10.2) every HDR mode is marked hidden in the setting's description until
//! HDR video plays, and the settings service refuses a hidden value ("There is No matched extended
//! item: pictureMode"), from root as well as from the app. So [`HdrGameMode`] changes it when the
//! decoder reports an HDR picture ([`hdr_on_screen`]) and gives it back as the stream ends, before
//! the decoder closes. If it cannot (the game ended on an SDR picture, the network went, the app was
//! killed), the mode waits in its file for the next HDR picture.
//!
//! The modes found before a change are written to a file first, so a crash or a power cut mid-stream
//! still gets them back ([`restore_left_over`] at the next start for SDR). A TV that refuses a mode,
//! or names its modes differently, is left as it was.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Map, Value, json};

const SERVICE: &str = "luna://com.webos.settingsservice";
const TIMEOUT: Duration = Duration::from_secs(3);
/// Each kind of picture changed, and its Game mode.
const GAME_MODES: [(&str, &str); 1] = [("sdr", "game")];
const HDR: &str = "hdr";
const HDR_GAME: &str = "hdrGame";
/// How long the TV is given to show its HDR modes once the decoder reports an HDR picture.
const HDR_TRIES: u32 = 20;
const HDR_RETRY: Duration = Duration::from_millis(500);

/// Game mode is on until this is dropped.
#[must_use]
pub struct GameMode {
    /// Kind of picture to the mode it had.
    before: Map<String, Value>,
    file: PathBuf,
}

impl GameMode {
    /// `None` if every kind of picture was already on Game, or the TV would not say or change.
    /// `file` keeps the modes to go back to.
    pub fn start(file: &Path) -> Option<Self> {
        let current: Vec<(&str, Option<String>)> = GAME_MODES.iter().map(|&(range, _)| (range, mode(range))).collect();
        let before = to_change(&current);
        if before.is_empty() {
            return None;
        }
        if let Err(error) = std::fs::write(file, Value::Object(before.clone()).to_string()) {
            // Without the file a crash would leave the TV on Game for good.
            eprintln!("picture: {}: {error}", file.display());
            return None;
        }
        let mut changed = Map::new();
        for (range, old) in before {
            let game = GAME_MODES.iter().find(|(r, _)| *r == range).map(|(_, game)| *game).unwrap_or_default();
            match set_mode(&range, game) {
                Ok(()) => {
                    println!("picture: {range} on {game} during the stream (was {})", old.as_str().unwrap_or_default());
                    changed.insert(range, old);
                }
                Err(error) => eprintln!("picture: {range}: {error}"),
            }
        }
        if changed.is_empty() {
            let _ = std::fs::remove_file(file);
            return None;
        }
        let _ = std::fs::write(file, Value::Object(changed.clone()).to_string());
        Some(Self { before: changed, file: file.to_owned() })
    }
}

impl Drop for GameMode {
    fn drop(&mut self) {
        restore(&self.before, &self.file);
    }
}

/// Gives back the modes a stream that never ended left on Game.
pub fn restore_left_over(file: &Path) {
    let Some(before) = std::fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) else {
        return;
    };
    println!("picture: giving back the modes an earlier stream left on Game");
    restore(before.as_object().unwrap_or(&Map::new()), file);
}

fn restore(before: &Map<String, Value>, file: &Path) {
    for (range, old) in before {
        let Some(old) = old.as_str() else { continue };
        match set_mode(range, old) {
            Ok(()) => println!("picture: {range} back on {old}"),
            Err(error) => eprintln!("picture: {range}: {error}"),
        }
    }
    let _ = std::fs::remove_file(file);
}

/// The kinds of picture to change, with the mode each one has now: those not on Game already.
fn to_change(current: &[(&str, Option<String>)]) -> Map<String, Value> {
    current
        .iter()
        .filter_map(|(range, mode)| {
            let game = GAME_MODES.iter().find(|(r, _)| r == range)?.1;
            let mode = mode.as_deref()?;
            (mode != game).then(|| (range.to_string(), json!(mode)))
        })
        .collect()
}

/// What the current stream does with an HDR picture.
struct HdrStream {
    file: PathBuf,
    /// Put it on Game; otherwise only give back a mode left by an earlier stream.
    game: bool,
}

static HDR_STREAM: Mutex<Option<HdrStream>> = Mutex::new(None);

/// HDR pictures go on Game until this is dropped, which gives the old mode back: drop it while the
/// stream's picture is still on screen.
#[must_use]
pub struct HdrGameMode(());

impl HdrGameMode {
    /// `file` keeps the mode to go back to. With `game` off, a mode an earlier stream could not
    /// give back is still given back.
    pub fn start(file: &Path, game: bool) -> Self {
        *hdr_stream() = Some(HdrStream { file: file.to_owned(), game });
        Self(())
    }
}

impl Drop for HdrGameMode {
    fn drop(&mut self) {
        let mut stream = hdr_stream();
        if let Some(HdrStream { file, .. }) = stream.take() {
            give_back_hdr(&file, true);
        }
    }
}

fn hdr_stream() -> std::sync::MutexGuard<'static, Option<HdrStream>> {
    HDR_STREAM.lock().unwrap_or_else(|e| e.into_inner())
}

/// For the decoder: whether its picture is HDR, as it starts and at every change. Returns at once;
/// the TV is asked on a thread of its own.
pub fn hdr_on_screen(on: bool) {
    // An SDR part keeps HDR Game for when HDR comes back; the mode goes back as the stream ends.
    if !on || hdr_stream().is_none() {
        return;
    }
    std::thread::spawn(|| {
        // The decoder reports HDR as its pipeline starts, a moment before the TV shows the HDR modes.
        for attempt in 0..HDR_TRIES {
            if attempt > 0 {
                std::thread::sleep(HDR_RETRY);
            }
            // Held for each try, so a stream that ends meanwhile gives back what this sets.
            let stream = hdr_stream();
            let last = attempt + 1 == HDR_TRIES;
            let done = match stream.as_ref() {
                Some(HdrStream { file, game: true }) => hdr_to_game(file, last),
                Some(HdrStream { file, game: false }) => give_back_hdr(file, last),
                None => true,
            };
            if done {
                return;
            }
        }
    });
}

/// `false` if the TV refused and this is not the `last` try.
fn hdr_to_game(file: &Path, last: bool) -> bool {
    let Some(current) = mode(HDR) else { return true };
    if current == HDR_GAME {
        return true;
    }
    // A mode an earlier stream left in the file is the one to go back to, not the Game it left.
    if !file.exists() {
        if let Err(error) = std::fs::write(file, json!({ HDR: current }).to_string()) {
            eprintln!("picture: {}: {error}", file.display());
            return true;
        }
    }
    match set_mode(HDR, HDR_GAME) {
        Ok(()) => {
            println!("picture: hdr on {HDR_GAME} during the stream (was {current})");
            true
        }
        Err(error) => {
            if !last {
                return false;
            }
            eprintln!("picture: hdr: {error}");
            if left_over_hdr(file).as_deref() == Some(current.as_str()) {
                let _ = std::fs::remove_file(file);
            }
            true
        }
    }
}

/// `false` if the TV refused and this is not the `last` try.
fn give_back_hdr(file: &Path, last: bool) -> bool {
    let Some(old) = left_over_hdr(file) else { return true };
    match set_mode(HDR, &old) {
        Ok(()) => {
            println!("picture: hdr back on {old}");
            let _ = std::fs::remove_file(file);
            true
        }
        Err(_) if !last => false,
        // Most likely no HDR picture on screen any more.
        Err(error) => {
            eprintln!("picture: hdr stays on {HDR_GAME} until the next HDR picture ({old} kept to go back to): {error}");
            true
        }
    }
}

fn left_over_hdr(file: &Path) -> Option<String> {
    let stored: Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
    stored[HDR].as_str().map(str::to_owned)
}

fn dimension(range: &str) -> Value {
    json!({ "dynamicRange": range, "input": "default", "_3dStatus": "2d" })
}

fn mode(range: &str) -> Option<String> {
    let payload = json!({ "category": "picture", "keys": ["pictureMode"], "dimension": dimension(range) });
    match crate::request(&format!("{SERVICE}/getSystemSettings"), &payload, TIMEOUT) {
        Ok(reply) => reply["settings"]["pictureMode"].as_str().map(str::to_owned),
        Err(error) => {
            eprintln!("picture: {range}: {error}");
            None
        }
    }
}

fn set_mode(range: &str, mode: &str) -> Result<(), String> {
    let payload = json!({ "category": "picture", "settings": { "pictureMode": mode }, "dimension": dimension(range) });
    crate::request(&format!("{SERVICE}/setSystemSettings"), &payload, TIMEOUT).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_picture_not_on_game_is_changed() {
        assert_eq!(Value::Object(to_change(&[("sdr", Some("standard".to_owned()))])), json!({ "sdr": "standard" }));
        assert!(to_change(&[("sdr", Some("game".to_owned()))]).is_empty());
    }

    #[test]
    fn a_mode_the_tv_does_not_report_is_left_alone() {
        assert!(to_change(&[("sdr", None)]).is_empty());
        assert!(to_change(&[("hdr", Some("hdrStandard".to_owned()))]).is_empty());
    }

    #[test]
    fn the_hdr_mode_to_go_back_to_is_read_from_its_file() {
        let file = std::env::temp_dir().join(format!("gfn-picture-hdr-{}", std::process::id()));
        std::fs::write(&file, json!({ "hdr": "hdrStandard" }).to_string()).unwrap();
        assert_eq!(left_over_hdr(&file).as_deref(), Some("hdrStandard"));
        std::fs::write(&file, "damaged").unwrap();
        assert_eq!(left_over_hdr(&file), None);
        std::fs::remove_file(&file).unwrap();
        assert_eq!(left_over_hdr(&file), None);
    }

    #[test]
    fn hdr_pictures_do_nothing_outside_a_stream() {
        hdr_on_screen(true); // no stream armed: no thread, no bus
        assert!(hdr_stream().is_none());
    }

    #[test]
    fn nothing_is_left_over_without_a_file() {
        let file = std::env::temp_dir().join(format!("gfn-picture-none-{}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        restore_left_over(&file); // no bus off the TV, and nothing to do
        assert!(!file.exists());
    }
}
