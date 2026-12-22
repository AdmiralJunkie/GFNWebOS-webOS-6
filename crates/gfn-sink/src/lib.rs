//! The NVST engine's media backend for webOS and the desktop simulator.
//!
//! The engine pushes compressed access units and Opus packets; this crate queues them (bounded,
//! drop-oldest), decodes them on dedicated threads and reports the decoder state the engine turns
//! into NVST protocol traffic (frame acks, keyframe requests, drop counters).
//!
//! Video decoders are created ON the video thread from a factory, because the TV's Starfish
//! session must be driven entirely by the thread that loaded it.

mod audio;
mod headers;
#[cfg(unix)]
#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
pub mod ndl;
#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
mod refresh;
#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
mod repeats;
#[cfg(unix)]
mod priority;
mod video;
#[cfg(feature = "sim-video")]
pub mod sim;
#[cfg(all(feature = "sim-video", target_os = "macos"))]
pub mod vt;
mod picture_window;
#[cfg(all(target_os = "linux", target_arch = "arm"))]
pub mod starfish;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::Sender;

use opennow_streamer_platform_webos::{
    EncodedFrame, MediaBackend, MediaBackendSession, MediaFeedback, PushOutcome,
};
use opennow_streamer_protocol::{CodecCapability, VideoBackendCapability};

use gfn_sdl::{Audio, AudioOut};
pub use video::{VideoStats, VideoStatsWindow};
pub use opennow_streamer_platform_webos::{MediaRuntime, MediaStreamConfig, MediaVideoCodec, create_runtime};

/// Milliseconds from handing a frame to the decoder to seeing it on screen, averaged over the last
/// second; negative while nothing measures it (only the TV's decoder reports presentation).
static DISPLAY_LAG_MS: AtomicI64 = AtomicI64::new(-1);

pub fn display_lag_ms() -> Option<i64> {
    Some(DISPLAY_LAG_MS.load(Ordering::Relaxed)).filter(|ms| *ms >= 0)
}

#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
fn set_display_lag_ms(ms: Option<i64>) {
    DISPLAY_LAG_MS.store(ms.unwrap_or(-1), Ordering::Relaxed);
}

/// What the TV's decoder did with the stream over the last second. Only Starfish reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PictureStats {
    /// Frames the video pipeline put out for display (its own count), per second.
    pub shown: u32,
    /// Frames the pipeline dropped instead, per second.
    pub dropped: u32,
    /// Frames that reached the decoder more than half a frame late, per second: each one makes the
    /// screen show the previous picture again, which is felt as a stutter.
    pub late: u32,
}

static PICTURE: std::sync::Mutex<Option<PictureStats>> = std::sync::Mutex::new(None);

pub fn picture_stats() -> Option<PictureStats> {
    *PICTURE.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
fn set_picture_stats(stats: Option<PictureStats>) {
    *PICTURE.lock().unwrap_or_else(|e| e.into_inner()) = stats;
}

/// Whether the next stream on the TV plays through NDL instead of Starfish, and how many frames
/// NDL's pacer holds back (0: none). Chosen per session in Settings, while the backend is built
/// once at startup.
static NDL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

pub fn set_ndl(smoothing: Option<u32>) {
    NDL.store(smoothing.and_then(|frames| i32::try_from(frames).ok()).unwrap_or(-1), Ordering::Relaxed);
}

/// `Some(frames held back)` when the next stream plays through NDL.
pub fn ndl() -> Option<u32> {
    u32::try_from(NDL.load(Ordering::Relaxed)).ok()
}

const ON_TV: bool = cfg!(all(target_os = "linux", target_arch = "arm"));

/// Whether the next stream was asked for in HDR. NVIDIA doesn't always say what it settled on, and a
/// 10-bit stream is either HDR or, where HDR wasn't asked for, SDR with finer gradients.
static HDR_ASKED: AtomicBool = AtomicBool::new(false);

pub fn set_hdr_asked(asked: bool) {
    HDR_ASKED.store(asked, Ordering::Relaxed);
}

#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
pub(crate) fn hdr_asked() -> bool {
    HDR_ASKED.load(Ordering::Relaxed)
}

static HDR_LISTENER: std::sync::Mutex<Option<fn(bool)>> = std::sync::Mutex::new(None);

/// Told whether the picture on screen is HDR: once as a pipeline starts, then at every change.
/// It runs on the video thread, so it must return at once.
pub fn set_hdr_listener(listener: Option<fn(bool)>) {
    *HDR_LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = listener;
}

#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
pub(crate) fn hdr_on_screen(on: bool) {
    let listener = *HDR_LISTENER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(listener) = listener {
        listener(on);
    }
}

/// While another app has the screen the TV takes the video plane away, and a player fed through
/// that keeps showing black after the app returns; the video thread closes its decoder for the
/// duration and opens a fresh one afterwards (PlxNative's suspend/reload on the same events).
static BACKGROUNDED: AtomicBool = AtomicBool::new(false);

pub fn set_backgrounded(backgrounded: bool) {
    BACKGROUNDED.store(backgrounded, Ordering::Relaxed);
}

pub fn backgrounded() -> bool {
    BACKGROUNDED.load(Ordering::Relaxed)
}

/// Whether this TV's video pipeline has ever said that it showed a picture. Until it has, a new
/// decoder that shows nothing can't be told from a TV whose pipeline doesn't say so (as webOS 5
/// and newer seemed before the app read their numbering), and it is not given up on.
static REPORTS_SHOWN: AtomicBool = AtomicBool::new(false);

/// Whether H.265 above Full HD may go faster than 60 fps by declaring it as 4K at 60 fps, which has
/// more pixels a second. Declared as what it is, 1440p at 120 fps is refused ("Resource Allocation
/// Error"); declared as 4K at 60 it plays on webOS 26 (75NU855BPSA).
static FAST_1440P: AtomicBool = AtomicBool::new(false);
/// A stream declared like that never showed a picture.
static FAST_1440P_REFUSED: AtomicBool = AtomicBool::new(false);

pub fn set_fast_1440p(on: bool) {
    FAST_1440P.store(on, Ordering::Relaxed);
}

/// Not again in this run once the TV refused it.
pub fn fast_1440p() -> bool {
    FAST_1440P.load(Ordering::Relaxed) && !FAST_1440P_REFUSED.load(Ordering::Relaxed)
}

pub fn fast_1440p_refused() -> bool {
    FAST_1440P_REFUSED.load(Ordering::Relaxed)
}

#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
fn refuse_fast_1440p(error: &str) {
    if !FAST_1440P_REFUSED.swap(true, Ordering::Relaxed) {
        eprintln!("starfish: no more than 60 fps above Full HD from now on: {error}");
    }
}

/// The picture to declare for a stream when not its own: see [`FAST_1440P`].
pub fn declared_picture(h265: bool, width: u32, height: u32, fps: u32) -> Option<(u32, u32, u32)> {
    let rate = |w: u32, h: u32, fps: u32| u64::from(w) * u64::from(h) * u64::from(fps);
    let above_full_hd = width > 1920 || height > 1088;
    (h265 && above_full_hd && fps > 60 && rate(width, height, fps) <= rate(3840, 2160, 60)).then_some((3840, 2160, 60))
}

/// From the app's data directory as it starts: an earlier run saw pictures reported.
pub fn set_reports_shown(reports: bool) {
    REPORTS_SHOWN.store(reports, Ordering::Relaxed);
}

/// To remember for the next runs.
pub fn reports_shown() -> bool {
    REPORTS_SHOWN.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoded {
    Accepted,
    /// The decoder had no room and the access unit was dropped; the reference chain is broken
    /// until the next keyframe, but the decoder itself is healthy.
    Skipped,
    /// The decoder took the access unit but has stopped showing pictures; a keyframe may start it
    /// again.
    Stuck,
    /// The decoder took the access unit, and a keyframe is due to clear the errors that have added
    /// up in its picture.
    Stale,
    /// The decoder took the access unit, but the picture changed in a way it will not show (a 4K
    /// Starfish pipeline and a change between HDR and SDR): a fresh one is needed. Unlike an
    /// error, this is no sign of a broken decoder, and never ends the session.
    Restart,
}

/// A decoder driven by the video thread. `decode` must not block for long: the queue in front of
/// it is what keeps latency bounded.
pub trait VideoDecoder {
    /// Hands one Annex-B access unit to the decoder. `Err` is a decoder failure.
    fn decode(&mut self, frame: &EncodedFrame) -> Result<Decoded, String>;

    /// Pictures the decoder has put on screen so far.
    fn presented_frames(&self) -> u64;
}

pub type DecoderFactory = dyn Fn(&MediaStreamConfig) -> Result<Box<dyn VideoDecoder>, String> + Send + Sync;

pub struct SinkBackend {
    name: &'static str,
    platform: &'static str,
    codecs: Vec<MediaVideoCodec>,
    /// Codecs whose 10-bit 4:2:0 HDR10 the decoder and display can show.
    hdr_codecs: Vec<MediaVideoCodec>,
    decoder: Arc<DecoderFactory>,
    audio: Audio,
    stats: Arc<VideoStats>,
}

impl SinkBackend {
    /// `name` is what the engine reports as the playback backend; `codecs` what the decoder can
    /// reproduce exactly at 8-bit 4:2:0 SDR.
    pub fn new(
        name: &'static str,
        platform: &'static str,
        codecs: Vec<MediaVideoCodec>,
        decoder: Arc<DecoderFactory>,
        audio: Audio,
    ) -> Self {
        Self { name, platform, codecs, hdr_codecs: Vec::new(), decoder, audio, stats: Arc::default() }
    }

    pub fn with_hdr(mut self, codecs: Vec<MediaVideoCodec>) -> Self {
        self.hdr_codecs = codecs;
        self
    }

    /// Decode timing and queue depth across every session this backend starts.
    pub fn video_stats(&self) -> Arc<VideoStats> {
        Arc::clone(&self.stats)
    }
}

impl MediaBackend for SinkBackend {
    fn video_backends(&self) -> Vec<VideoBackendCapability> {
        let codecs = [MediaVideoCodec::H264, MediaVideoCodec::H265, MediaVideoCodec::Av1]
            .into_iter()
            .map(|codec| {
                let available = self.codecs.contains(&codec);
                let hdr = available && self.hdr_codecs.contains(&codec);
                let color_qualities = match (available, hdr) {
                    (false, _) => Vec::new(),
                    (true, false) => vec!["8bit_420"],
                    (true, true) => vec!["8bit_420", "10bit_420"],
                };
                CodecCapability {
                    codec: codec.label(),
                    available,
                    color_qualities: Some(color_qualities),
                    hdr_color_qualities: hdr.then(|| vec!["10bit_420"]),
                    hdr_supported: Some(hdr),
                    reason: (!available).then_some("not supported by this decoder"),
                }
            })
            .collect();
        vec![VideoBackendCapability {
            backend: self.name,
            platform: self.platform,
            codecs,
            zero_copy_modes: Vec::new(),
            available: !self.codecs.is_empty(),
            reason: None,
        }]
    }

    fn start(
        &self,
        config: &MediaStreamConfig,
        feedback: Sender<MediaFeedback>,
    ) -> Result<Box<dyn MediaBackendSession>, String> {
        if !self.codecs.contains(&config.codec) {
            return Err(format!("{} decode is unavailable", config.codec.label()));
        }
        let ten_bit_hdr = self.hdr_codecs.contains(&config.codec) && config.color_quality.bit_depth() == 10;
        if config.color_quality.is_444() || (config.color_quality.bit_depth() != 8 && !ten_bit_hdr) || (config.hdr && !ten_bit_hdr) {
            return Err(format!("unsupported color mode {}", config.color_quality.protocol_name()));
        }
        let video = video::VideoPipeline::start(
            self.name,
            config,
            Arc::clone(&self.decoder),
            feedback.clone(),
            Arc::clone(&self.stats),
        )?;
        // Opened with each stream, not with the app. The TV mutes an app's sound when its window goes
        // out of sight, as it does for a moment when the app is opened again soon after it was
        // closed, and a device opened just before that stayed mute until the app was reopened.
        let audio = match AudioOut::open(&self.audio, audio::SAMPLE_RATE, 2, 480) {
            Ok(output) => Some(audio::AudioPipeline::start(output, feedback)),
            Err(reason) => {
                eprintln!("audio output unavailable: {reason}");
                let _ = feedback.send(MediaFeedback::AudioUnavailable { backend: self.name, reason, rejected: 0 });
                None
            }
        };
        Ok(Box::new(Session { video, audio }))
    }
}

struct Session {
    video: video::VideoPipeline,
    audio: Option<audio::AudioPipeline>,
}

impl MediaBackendSession for Session {
    fn push_video(&self, frame: EncodedFrame) -> PushOutcome {
        self.video.push(frame)
    }

    fn push_audio(&self, frame: EncodedFrame) -> PushOutcome {
        match &self.audio {
            Some(audio) => audio.push(frame),
            None => PushOutcome::Unsupported,
        }
    }

    fn set_paused(&self, paused: bool) {
        self.video.set_paused(paused);
        if let Some(audio) = &self.audio {
            audio.set_paused(paused);
        }
    }

    fn stop(&self) {
        self.video.stop();
        if let Some(audio) = &self.audio {
            audio.stop();
        }
    }
}

#[cfg(test)]
mod declared {
    use super::declared_picture;

    #[test]
    fn only_h265_above_full_hd_and_60_fps_is_declared_as_4k() {
        assert_eq!(declared_picture(true, 2560, 1440, 120), Some((3840, 2160, 60)));
        assert_eq!(declared_picture(false, 2560, 1440, 120), None);
        assert_eq!(declared_picture(true, 2560, 1440, 60), None);
        assert_eq!(declared_picture(true, 1920, 1080, 120), None);
        // More than 4K at 60 fps would give the decoder.
        assert_eq!(declared_picture(true, 3840, 2160, 120), None);
    }
}
