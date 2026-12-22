//! Streaming choices the user makes on the Settings screen. They live in our own file rather than
//! only in the core's settings so the TV can keep defaults different from the core's, and they are
//! handed to the core at each session start, where a blocking core call costs the UI nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::{Value, json};

use crate::TV;
use crate::lang::Language;

pub const RESOLUTIONS: [(&str, &str); 4] =
    [("1280x720", "720p"), ("1920x1080", "1080p"), ("2560x1440", "1440p"), ("3840x2160", "4K")];
pub const FRAME_RATES: [u32; 3] = [30, 60, 120];
/// Up to the 100 Mbps GeForce NOW Ultimate streams at.
pub const BITRATES: [u32; 10] = [10, 15, 20, 25, 30, 40, 50, 60, 75, 100];
/// No "auto": the core starts an embedded stream with "auto" as H.264, which would hide H.265.
/// [`codecs`] leaves out AV1 where the TV says it cannot decode it.
pub const CODECS: [(&str, &str); 3] = [("h264", "H.264"), ("h265", "H.265"), ("av1", "AV1")];
/// Not offered with H.264: the server sends only the top half of each 4K picture then, whatever it
/// is asked for. Some TVs fill the rest with noise and fall seconds behind; an OLED48A16LA shows
/// no picture at all.
const NOT_IN_H264: &str = "3840x2160";
/// The TV's video paths: Starfish (the media pipeline) or NDL (straight to the decoder, as
/// moonlight-tv plays), with none, one or two frames held back to hide late frames. On an
/// OLED48A16LA NDL showed 4K60 about 50 ms sooner than Starfish.
pub const PLAYERS: [&str; 4] = ["starfish", "ndl", "ndl-smooth1", "ndl-smooth2"];

/// The TV's own list of what its decoder takes; the app sandbox shows it on webOS 4.
const DECODER_CONFIG: &str = "/etc/umediaserver/device_codec_capability_config.json";

/// False only when the TV lists its video codecs and AV1 is not among them.
pub fn tv_decodes_av1() -> bool {
    static AV1: OnceLock<bool> = OnceLock::new();
    *AV1.get_or_init(|| !TV || std::fs::read_to_string(DECODER_CONFIG).map_or(true, |config| lists_av1(&config)))
}

fn lists_av1(config: &str) -> bool {
    let config: Value = serde_json::from_str(config).unwrap_or_default();
    let Some(codecs) = config["videoCodecs"].as_array().filter(|codecs| !codecs.is_empty()) else { return true };
    codecs.iter().any(|codec| codec["name"].as_str().is_some_and(|name| name.to_uppercase().contains("AV1")))
}

/// The largest picture and the frame rate the TV lists for a codec ([`DECODER_CONFIG`]).
#[derive(Debug, Clone, Copy, PartialEq)]
struct DecoderLimit {
    width: u64,
    height: u64,
    fps: u64,
    /// Mbps; none listed is no limit.
    bitrate: Option<u64>,
}

fn decoder_limit(config: &Value, codec: &str) -> Option<DecoderLimit> {
    let names: &[&str] = match codec {
        "h264" => &["H.264"],
        "h265" => &["H.265", "HEVC"],
        "av1" => &["AV1"],
        _ => return None,
    };
    let entry = config["videoCodecs"].as_array()?.iter().find(|entry| {
        entry["name"].as_str().is_some_and(|name| names.iter().any(|wanted| name.eq_ignore_ascii_case(wanted)))
    })?;
    Some(DecoderLimit {
        width: entry["maxWidth"].as_u64()?,
        height: entry["maxHeight"].as_u64()?,
        fps: entry["maxFrameRate"].as_u64()?,
        bitrate: entry["maxBitRate"].as_u64(),
    })
}

/// Whether a stream fits the decoder. A rate above the listed one still fits up to Full HD while
/// the pixels per second do: a UM7400 lists H.265 at 60 fps, plays 1080p at 120 and refuses 1440p
/// at 120 ("Resource Allocation Error"), as it gives larger pictures a decoder for 60 fps only.
/// With `fast_1440p` larger pictures count by their pixels per second too.
fn fits(limit: DecoderLimit, width: u64, height: u64, fps: u64, fast_1440p: bool) -> bool {
    if width > limit.width || height > limit.height {
        return true; // a size the TV does not list is the server's to scale, not ours to refuse
    }
    let full_hd = (width <= 1920 && height <= 1088) || fast_1440p;
    fps <= limit.fps || (full_hd && width * height * fps <= limit.width * limit.height * limit.fps)
}

/// A picture size and frame rate the account's membership includes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanSize {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// The most frames per second the plan gives `resolution`: the best of its sizes that cover it.
/// `None` when the plan doesn't include it; with no sizes known, no limit.
fn plan_fps(sizes: &[PlanSize], resolution: &str) -> Option<u32> {
    if sizes.is_empty() {
        return Some(u32::MAX);
    }
    let (width, height) = resolution.split_once('x').and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))?;
    sizes.iter().filter(|s| s.width >= width && s.height >= height).map(|s| s.fps).max()
}

fn decoder_config() -> Option<&'static Value> {
    static CONFIG: OnceLock<Option<Value>> = OnceLock::new();
    CONFIG
        .get_or_init(|| if TV { std::fs::read(DECODER_CONFIG).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) } else { None })
        .as_ref()
}

/// Whether 1440p at 120 fps is worth declaring as 4K at 60 ([`gfn_sink::set_fast_1440p`]): from
/// webOS 6, and only on a TV that lists H.265 at 60 fps. Tried on webOS 26 and reported to work on an
/// OLED with webOS 6; a TV that refuses it goes back to 60 fps. Older TVs, and those that list
/// 120 fps themselves, go on as they were.
pub fn plays_1440p_as_4k(webos_major: u32) -> bool {
    webos_major >= 6 && decoder_config().and_then(|config| decoder_limit(config, "h265")).is_some_and(|limit| limit.fps == 60)
}

fn frame_rates_in(config: Option<&Value>, codec: &str, resolution: &str, fast_1440p: bool) -> Vec<u32> {
    let fast_1440p = fast_1440p && codec == "h265";
    let size = resolution.split_once('x').and_then(|(w, h)| Some((w.parse::<u64>().ok()?, h.parse::<u64>().ok()?)));
    match (config.and_then(|config| decoder_limit(config, codec)), size) {
        (Some(limit), Some((width, height))) => {
            let rates: Vec<u32> = FRAME_RATES.iter().copied().filter(|&fps| fits(limit, width, height, fps.into(), fast_1440p)).collect();
            if rates.is_empty() { FRAME_RATES[..1].to_vec() } else { rates }
        }
        _ => FRAME_RATES.to_vec(),
    }
}

/// Every bitrate, above what the decoder lists too. An OLED48A16LA lists 50 Mbps for H.265 and
/// AV1, yet with 100 allowed it took up to 81 Mbps (1440p120 and 4K60 HDR) over 5 GHz Wi-Fi with no
/// packet lost; with 50 allowed the server sent at most about 41.
fn bitrates_in(_config: Option<&Value>, _codec: &str) -> Vec<u32> {
    BITRATES.to_vec()
}

/// The [`CODECS`] this TV can be offered.
pub fn codecs() -> Vec<&'static str> {
    CODECS.iter().map(|(value, _)| *value).filter(|value| *value != "av1" || tv_decodes_av1()).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct StreamSettings {
    pub resolution: String,
    pub fps: u32,
    pub max_bitrate_mbps: u32,
    pub codec: String,
    /// HDR10, which needs H.265; turning it on picks H.265.
    pub hdr: bool,
    /// 10-bit colour in games that don't stream in HDR (HDR always has it). Needs H.265 too. Off by
    /// default: some TVs show such a picture as garbage.
    pub ten_bit: bool,
    /// One of [`PLAYERS`].
    pub player: String,
    /// Provider `idpId` to the address of the region to play from; empty or missing is automatic.
    pub regions: BTreeMap<String, String>,
    /// Ask for launchers made for a controller, such as Steam's Big Picture.
    pub big_picture: bool,
    /// Put the TV's picture mode on Game while a game streams ([`gfn_luna::picture`]).
    pub tv_game_mode: bool,
    /// Let games vibrate the controller.
    pub vibration: bool,
    /// Of the interface and, where they offer it, the games.
    pub language: Language,
    /// Whose buttons the hints show: `auto` (what was used last), `xbox`, `playstation` or
    /// `remote`. The TV's, like the language.
    pub buttons: String,
    /// What the signed-in account's membership includes; empty until the service says, and then
    /// no limit. Not saved: it belongs to the account, not to the TV.
    pub plan: Vec<PlanSize>,
}

impl Default for StreamSettings {
    fn default() -> Self {
        // The TV caps an unprivileged UDP receive buffer at 512 KiB (net.core.rmem_max): ~80 ms at
        // 50 Mbps, which the core's own receive thread keeps up with (no packets dropped at 40-50
        // Mbps over 5 GHz Wi-Fi); at the core's 75 Mbps default a hiccup overflows it. The server
        // streams below this when the network or the game asks for less, and fit_to_decoder lowers
        // it where the decoder takes less.
        let max_bitrate_mbps = if TV { 50 } else { 75 };
        // Only the OpenH264 fallback (non-macOS simulator) is limited to H.264.
        let codec = if cfg!(all(feature = "sim", not(target_os = "macos"))) { "h264" } else { "h265" };
        Self {
            resolution: "1920x1080".into(),
            fps: 60,
            max_bitrate_mbps,
            codec: codec.into(),
            hdr: false,
            ten_bit: false,
            // NDL on the TV: Starfish takes over if NDL will not open.
            player: if TV { "ndl" } else { "starfish" }.into(),
            regions: BTreeMap::new(),
            big_picture: true,
            tv_game_mode: true,
            vibration: true,
            language: Language::of_tv(),
            buttons: "auto".into(),
            plan: Vec::new(),
        }
    }
}

impl StreamSettings {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("stream-settings.json")
    }

    /// Unknown or damaged values fall back to the defaults one by one.
    pub fn load(path: &Path) -> Self {
        let mut settings = Self::default();
        let Some(stored) = std::fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()) else {
            return settings;
        };
        if let Some(resolution) = stored["resolution"].as_str().filter(|r| RESOLUTIONS.iter().any(|(v, _)| v == r)) {
            settings.resolution = resolution.to_owned();
        }
        if let Some(fps) = stored["fps"].as_u64().and_then(|f| u32::try_from(f).ok()).filter(|f| FRAME_RATES.contains(f)) {
            settings.fps = fps;
        }
        if let Some(rate) = stored["maxBitrateMbps"].as_u64().and_then(|r| u32::try_from(r).ok()).filter(|r| BITRATES.contains(r)) {
            settings.max_bitrate_mbps = rate;
        }
        if let Some(codec) = stored["codec"].as_str().filter(|c| codecs().contains(c)) {
            settings.codec = codec.to_owned();
        }
        settings.hdr = stored["hdr"].as_bool().unwrap_or(false) && settings.codec == "h265";
        settings.ten_bit = stored["tenBit"].as_bool().unwrap_or(false) && settings.codec == "h265";
        if let Some(player) = stored["player"].as_str().filter(|p| TV && PLAYERS.contains(p)) {
            settings.player = player.to_owned();
        }
        settings.fit_to_decoder();
        settings.big_picture = stored["bigPicture"].as_bool().unwrap_or(settings.big_picture);
        settings.tv_game_mode = stored["tvGameMode"].as_bool().unwrap_or(settings.tv_game_mode);
        settings.vibration = stored["vibration"].as_bool().unwrap_or(settings.vibration);
        settings.language = stored["language"].as_str().and_then(Language::from_code).unwrap_or(settings.language);
        if let Some(buttons) = stored["buttons"].as_str().filter(|b| crate::ui::hints::CHOICES.iter().any(|(value, ..)| value == b)) {
            settings.buttons = buttons.to_owned();
        }
        for (provider, url) in stored["regions"].as_object().into_iter().flatten() {
            if let Some(url) = url.as_str() {
                settings.regions.insert(provider.clone(), url.to_owned());
            }
        }
        settings
    }

    /// The [`RESOLUTIONS`] the account's membership includes and the server streams in the codec
    /// chosen.
    pub fn resolutions(&self) -> Vec<&'static str> {
        let streams = |r: &&str| self.codec != "h264" || *r != NOT_IN_H264;
        let included: Vec<&str> =
            RESOLUTIONS.iter().map(|(v, _)| *v).filter(streams).filter(|r| plan_fps(&self.plan, r).is_some()).collect();
        if included.is_empty() { vec![RESOLUTIONS[0].0] } else { included }
    }

    /// The [`FRAME_RATES`] this TV's decoder takes with the chosen codec and resolution, up to what
    /// the account's membership includes there.
    /// `Some(frames held back)` when the stream plays through NDL.
    pub fn ndl_smoothing(&self) -> Option<u32> {
        match self.player.as_str() {
            "ndl" => Some(0),
            "ndl-smooth1" => Some(1),
            "ndl-smooth2" => Some(2),
            _ => None,
        }
    }

    pub fn frame_rates(&self) -> Vec<u32> {
        let rates = frame_rates_in(decoder_config(), &self.codec, &self.resolution, gfn_sink::fast_1440p());
        let most = plan_fps(&self.plan, &self.resolution).unwrap_or(0);
        let included: Vec<u32> = rates.iter().copied().filter(|&fps| fps <= most).collect();
        if included.is_empty() { rates[..1].to_vec() } else { included }
    }

    /// The [`BITRATES`] up to the most this TV's decoder takes with the chosen codec.
    pub fn bitrates(&self) -> Vec<u32> {
        bitrates_in(decoder_config(), &self.codec)
    }

    /// Lowers the resolution to the biggest the membership and the codec allow, and the frame rate and
    /// bitrate to the most the decoder and the membership take, after a change of size, codec or
    /// account.
    pub fn fit_to_decoder(&mut self) {
        let lower = |choices: Vec<u32>, current: u32| {
            if choices.contains(&current) { current } else { choices.iter().copied().filter(|&c| c <= current).max().unwrap_or(choices[0]) }
        };
        let sizes = self.resolutions();
        if !sizes.contains(&self.resolution.as_str()) {
            let pixels = |r: &str| r.split_once('x').and_then(|(w, h)| Some(w.parse::<u64>().ok()? * h.parse::<u64>().ok()?)).unwrap_or(0);
            let wanted = pixels(&self.resolution);
            let fitted = sizes.iter().copied().filter(|r| pixels(r) <= wanted).max_by_key(|r| pixels(r)).unwrap_or(sizes[0]);
            self.resolution = fitted.to_owned();
        }
        self.fps = lower(self.frame_rates(), self.fps);
        self.max_bitrate_mbps = lower(self.bitrates(), self.max_bitrate_mbps);
    }

    /// The address of the region chosen for this provider: empty for automatic.
    pub fn region(&self, provider: &str) -> &str {
        self.regions.get(provider).map_or("", String::as_str)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.to_json()).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn to_json(&self) -> Value {
        json!({
            "resolution": self.resolution,
            "fps": self.fps,
            "maxBitrateMbps": self.max_bitrate_mbps,
            "codec": self.codec,
            "hdr": self.hdr,
            "tenBit": self.ten_bit,
            "player": self.player,
            "regions": self.regions,
            "bigPicture": self.big_picture,
            "tvGameMode": self.tv_game_mode,
            "vibration": self.vibration,
            "language": self.language.code(),
            "buttons": self.buttons,
        })
    }

    /// `(key, value)` pairs for the core's `settings.set`.
    pub fn core_settings(&self) -> Vec<(&'static str, Value)> {
        // The core resolves an HDR session to 10-bit itself, so the color mode is 10-bit only for
        // 10-bit SDR, which needs H.265; an H.264 choice is then never refused for it. Color goes
        // first: the core rejects a codec the saved color mode cannot use.
        let ten_bit_sdr = self.ten_bit && !self.hdr && self.codec == "h265";
        vec![
            ("colorQuality", json!(if ten_bit_sdr { "10bit_420" } else { "8bit_420" })),
            ("resolution", json!(self.resolution)),
            ("fps", json!(self.fps)),
            ("maxBitrateMbps", json!(self.max_bitrate_mbps)),
            ("codec", json!(self.codec)),
            ("enableHdr", json!(self.hdr)),
            // CloudMatch accepts HDR from a "Linux" client but never turns it on in the cloud PC;
            // presenting as Windows (a setting in our OpenNOW fork) gets a real HDR session. NVIDIA
            // offers 10-bit SDR to its Windows app too, so that goes the same way.
            ("reportedPlatform", json!(if self.hdr || ten_bit_sdr { "windows" } else { "auto" })),
            // NVIDIA Reflex in the cloud PC, which the core asks for on its own only at 120 fps.
            ("enableReflex", json!(true)),
        ]
    }
}

static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

pub fn remember_data_dir(dir: &Path) {
    let _ = DATA_DIR.set(dir.to_owned());
}

/// Where the picture modes a stream changed wait to be given back.
pub fn picture_modes_file() -> Option<PathBuf> {
    DATA_DIR.get().map(|dir| dir.join("picture-modes.json"))
}

/// Where the HDR picture mode a stream changed waits to be given back.
pub fn hdr_picture_mode_file() -> Option<PathBuf> {
    DATA_DIR.get().map(|dir| dir.join("picture-mode-hdr.json"))
}

/// Moves `current` one step through `choices`, stopping at either end.
pub fn step<T: PartialEq + Copy>(choices: &[T], current: T, forward: bool) -> T {
    let index = choices.iter().position(|c| *c == current).unwrap_or(0);
    let next = if forward { (index + 1).min(choices.len() - 1) } else { index.saturating_sub(1) };
    choices[next]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_values_it_does_not_offer() {
        let dir = std::env::temp_dir().join(format!("gfn-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = StreamSettings::path(&dir);
        let chosen =
            StreamSettings {
            resolution: "2560x1440".into(),
            fps: 120,
            max_bitrate_mbps: 40,
            codec: "h265".into(),
            hdr: true,
            ten_bit: true,
            player: "starfish".into(),
            regions: BTreeMap::from([("dg".to_owned(), "https://bog.example/".to_owned())]),
            big_picture: false,
            tv_game_mode: false,
            vibration: false,
            language: Language::Spanish,
            buttons: "playstation".into(),
            plan: Vec::new(),
        };
        chosen.save(&path).unwrap();
        assert_eq!(StreamSettings::load(&path), chosen);

        std::fs::write(&path, r#"{"resolution":"999x1","fps":61,"maxBitrateMbps":40,"codec":"vp9"}"#).unwrap();
        let loaded = StreamSettings::load(&path);
        assert_eq!(loaded.max_bitrate_mbps, 40);
        assert_eq!((loaded.resolution.as_str(), loaded.fps), ("1920x1080", 60));
        assert_eq!(loaded.codec, StreamSettings::default().codec);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn ten_bit_color_is_asked_for_only_without_hdr_and_with_h265() {
        let asked = |hdr, ten_bit, codec: &str| {
            let settings = StreamSettings { hdr, ten_bit, codec: codec.into(), ..StreamSettings::default() };
            let core = settings.core_settings();
            let value = |key| core.iter().find(|(name, _)| *name == key).unwrap().1.as_str().unwrap().to_owned();
            (value("colorQuality"), value("reportedPlatform"))
        };
        assert_eq!(asked(false, false, "h265"), ("8bit_420".into(), "auto".into()));
        assert_eq!(asked(false, true, "h265"), ("10bit_420".into(), "windows".into()));
        assert_eq!(asked(true, true, "h265"), ("8bit_420".into(), "windows".into()), "the core makes HDR 10-bit");
        assert_eq!(asked(false, true, "h264"), ("8bit_420".into(), "auto".into()));
        let first = StreamSettings::default().core_settings()[0].0;
        assert_eq!(first, "colorQuality", "before the codec, which the core checks against it");
    }

    #[test]
    fn av1_is_ruled_out_only_by_a_list_without_it() {
        assert!(!lists_av1(r#"{"videoCodecs":[{"name":"H.264"},{"name":"HEVC"},{"name":"VP9"}]}"#));
        assert!(lists_av1(r#"{"videoCodecs":[{"name":"H.264"},{"name":"AV1"}]}"#));
        assert!(lists_av1(r#"{"videoCodecs":[]}"#));
        assert!(lists_av1("not json"));
    }

    const UM7400: &str = r#"{"videoCodecs": [
        {"name": "H.264", "maxWidth": 4096, "maxHeight": 2160, "maxFrameRate": 30, "maxBitRate": 50},
        {"name": "H.265", "maxWidth": 4096, "maxHeight": 2160, "maxFrameRate": 60, "maxBitRate": 50},
        {"name": "HEVC", "maxWidth": 4096, "maxHeight": 2160, "maxFrameRate": 60, "maxBitRate": 50}]}"#;

    #[test]
    fn frame_rates_follow_what_the_decoder_took_on_a_um7400() {
        let config: Value = serde_json::from_str(UM7400).unwrap();
        let rates = |codec, resolution| frame_rates_in(Some(&config), codec, resolution, false);
        // Played on the TV: 720p and 1080p up to 120 fps, 1440p and 4K up to 60.
        assert_eq!(rates("h265", "1280x720"), [30, 60, 120]);
        assert_eq!(rates("h265", "1920x1080"), [30, 60, 120]);
        assert_eq!(rates("h265", "2560x1440"), [30, 60]);
        assert_eq!(rates("h265", "3840x2160"), [30, 60]);
        assert_eq!(rates("h264", "3840x2160"), [30]);
        // Nothing listed, nothing ruled out.
        assert_eq!(rates("av1", "3840x2160"), FRAME_RATES);
        assert_eq!(frame_rates_in(None, "h265", "3840x2160", false), FRAME_RATES);
    }

    #[test]
    fn a_4k_decoder_plays_1440p_at_120_with_h265_only() {
        let config = json!({"videoCodecs": [
            {"name": "H.264", "maxWidth": 4096, "maxHeight": 2176, "maxFrameRate": 60},
            {"name": "H.265", "maxWidth": 4096, "maxHeight": 2176, "maxFrameRate": 60, "maxBitRate": 150}]});
        let rates = |codec, resolution| frame_rates_in(Some(&config), codec, resolution, true);
        assert_eq!(rates("h265", "2560x1440"), [30, 60, 120]);
        assert_eq!(rates("h265", "3840x2160"), [30, 60]);
        assert_eq!(rates("h264", "2560x1440"), [30, 60]);
    }

    #[test]
    fn the_membership_limits_sizes_and_frame_rates() {
        let size = |width, height, fps| PlanSize { width, height, fps };
        let performance = [size(2560, 1440, 60), size(1920, 1080, 60), size(1280, 720, 60)];
        assert_eq!(plan_fps(&performance, "1920x1080"), Some(60));
        assert_eq!(plan_fps(&performance, "3840x2160"), None);
        assert_eq!(plan_fps(&[], "3840x2160"), Some(u32::MAX));
        let ultimate = [size(3840, 2160, 60), size(1920, 1080, 120)];
        assert_eq!(plan_fps(&ultimate, "1920x1080"), Some(120));
        assert_eq!(plan_fps(&ultimate, "2560x1440"), Some(60));

        let mut settings = StreamSettings { resolution: "3840x2160".into(), fps: 120, plan: performance.to_vec(), ..StreamSettings::default() };
        assert_eq!(settings.resolutions(), ["1280x720", "1920x1080", "2560x1440"]);
        settings.fit_to_decoder();
        assert_eq!((settings.resolution.as_str(), settings.fps), ("2560x1440", 60));
        settings.resolution = "1920x1080".into();
        assert_eq!(settings.frame_rates(), [30, 60]);
    }

    #[test]
    fn h264_stops_at_1440p() {
        let mut settings = StreamSettings { resolution: "3840x2160".into(), fps: 60, codec: "h265".into(), ..StreamSettings::default() };
        settings.fit_to_decoder();
        assert_eq!(settings.resolution, "3840x2160");
        settings.codec = "h264".into();
        settings.fit_to_decoder();
        assert_eq!((settings.resolution.as_str(), settings.fps), ("2560x1440", 60));
        settings.codec = "av1".into();
        assert!(settings.resolutions().contains(&"3840x2160"));
    }

    #[test]
    fn every_bitrate_is_offered() {
        let config: Value = serde_json::from_str(UM7400).unwrap();
        assert_eq!(bitrates_in(Some(&config), "h265"), BITRATES);
        assert_eq!(bitrates_in(Some(&config), "av1"), BITRATES);
        assert_eq!(bitrates_in(None, "h265"), BITRATES);
    }

    #[test]
    fn a_tv_that_lists_120_fps_keeps_it_at_every_size() {
        let config = json!({"videoCodecs": [{"name": "HEVC", "maxWidth": 3840, "maxHeight": 2160, "maxFrameRate": 120}]});
        assert_eq!(frame_rates_in(Some(&config), "h265", "3840x2160", false), [30, 60, 120]);
    }

    #[test]
    fn steps_stop_at_the_ends() {
        assert_eq!(step(&BITRATES, 100, true), 100);
        assert_eq!(step(&BITRATES, 10, false), 10);
        assert_eq!(step(&BITRATES, 20, true), 25);
    }
}
