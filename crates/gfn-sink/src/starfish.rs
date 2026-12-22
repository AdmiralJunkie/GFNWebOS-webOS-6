//! The TV's hardware decoder: access units go straight into StarfishMediaAPIs, which presents
//! them on the video plane beneath the transparent UI.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::picture_window::PictureWindow;
use gfn_starfish::bitstream::nal_kinds;
use gfn_starfish::pacing::Pacer;
use gfn_starfish::{hdr_changed, needs_envelope};
use gfn_starfish::{Event, FeedResult, LoadPayload, OpenConfig, Rect, StarfishVideo, VideoCodec};
use opennow_streamer_platform_webos::{EncodedFrame, MediaStreamConfig, MediaVideoCodec};

use crate::refresh::Refresh;
use crate::{Decoded, DecoderFactory, VideoDecoder};

/// Frames remembered for the log when the picture stops.
const REMEMBERED: usize = 90;
/// Developer aid: while this file exists, the frames around a stopped picture are kept in
/// [`STOPPED_FILE`], to be played again with gfn-probe.
const RECORD_FILE: &str = "/tmp/io.github.gfnwebos.record";
const STOPPED_FILE: &str = "/tmp/io.github.gfnwebos.stopped";

struct Remembered {
    index: Option<u32>,
    /// NAL unit types.
    kinds: Vec<u8>,
    bytes: usize,
    data: Option<Arc<[u8]>>,
}

struct StarfishDecoder {
    video: StarfishVideo,
    codec: VideoCodec,
    /// The player can change the size of the picture.
    adaptive: bool,
    /// Declared as another picture than its own ([`crate::declared_picture`]).
    borrowed: bool,
    pacer: Pacer,
    last_index: Option<u32>,
    /// Frames taken since one was last shown.
    unshown: u32,
    fps: u32,
    recent: VecDeque<Remembered>,
    recording: bool,
    opened: Instant,
    /// Only for H.265: the same pictures in H.264 stay clean.
    refresh: Option<Refresh>,
    presented: u64,
    stats: Stats,
    /// This second's plane-lag samples (start, sum, count), published for the stats overlay.
    lag_window: (Instant, i64, i64),
    /// This second's counts for [`crate::PictureStats`].
    picture: PictureWindow,
    /// Whether the picture is HDR, as the pipeline first told it.
    hdr: Option<i64>,
    /// When [`TUNING_FILE`] last changed as this pipeline opened, and when that was last looked at.
    tuning: (Option<std::time::SystemTime>, Instant),
}

/// The pipeline's callback for a change between HDR (num 1) and SDR (num 0). It also comes once
/// right after Load, with the picture the stream starts with.
const CB_HDR: i32 = 42;

/// How long a fresh decoder may take frames without showing one before it is given up on.
const NEVER_SHOWN_SECONDS: u32 = 5;

impl StarfishDecoder {
    /// The player can stop showing pictures while it goes on taking them: LG's flushes itself
    /// when it meets a broken NAL unit, and then skips everything up to the next one (the firmware log of a
    /// Realtek TV has "Skip picture due to no IRAP decoded").
    fn check_shown(&mut self) -> Result<Decoded, String> {
        // A shown frame is reported every fifth of a second.
        let (ask, give_up) = (self.fps * 2 / 5, self.fps * 3 / 2);
        if self.presented == 0 {
            // A stream the TV takes but can't show (4K H.264 on an LG OLED with webOS 6) would
            // leave "Starting the stream" up for good with the sound playing. The first picture
            // can take a moment, so a fresh decoder gets longer, and only on a TV known to report
            // the pictures it shows.
            if crate::reports_shown() && self.unshown == NEVER_SHOWN_SECONDS * self.fps {
                self.report_stopped();
                let error = format!("the TV showed no picture in {NEVER_SHOWN_SECONDS} s");
                if self.borrowed {
                    crate::refuse_fast_1440p(&error);
                }
                return Err(error);
            }
            return Ok(Decoded::Accepted);
        }
        if self.unshown < ask {
            return Ok(Decoded::Accepted);
        }
        if self.unshown == ask {
            self.report_stopped();
        }
        if self.unshown >= give_up {
            return Err(format!("no picture shown for {} frames", self.unshown));
        }
        Ok(if (self.unshown - ask) % ask == 0 { Decoded::Stuck } else { Decoded::Accepted })
    }

    fn report_stopped(&self) {
        let uptime = std::fs::read_to_string("/proc/uptime").unwrap_or_default();
        eprintln!("starfish: no picture shown for {} frames, uptime {}", self.unshown, uptime.trim());
        // Ordinary frames are left out.
        for frame in self.recent.iter().filter(|frame| frame.kinds != [1]) {
            eprintln!("starfish: frame {:?}: NAL units {:?}, {} bytes", frame.index, frame.kinds, frame.bytes);
        }
        if self.recording {
            let stream: Vec<u8> = self.recent.iter().filter_map(|frame| frame.data.as_deref()).flatten().copied().collect();
            match std::fs::write(STOPPED_FILE, &stream) {
                Ok(()) => eprintln!("starfish: {} bytes kept in {STOPPED_FILE}", stream.len()),
                Err(error) => eprintln!("starfish: {STOPPED_FILE}: {error}"),
            }
        }
    }
}

fn sample_lag(window: &mut (Instant, i64, i64), lag: i64) {
    let (since, sum, count) = window;
    *sum += lag;
    *count += 1;
    if since.elapsed() >= Duration::from_secs(1) {
        crate::set_display_lag_ms(Some(*sum / *count));
        *window = (Instant::now(), 0, 0);
    }
}

impl Drop for StarfishDecoder {
    fn drop(&mut self) {
        crate::set_display_lag_ms(None);
        crate::set_picture_stats(None);
    }
}

/// Periodic feed-vs-presentation report: how far the plane trails what was fed is the
/// stream's display latency inside the TV, which nothing else measures.
struct Stats {
    since: Instant,
    fed: u64,
    full: u64,
    /// How long after feeding each position report showed a frame on the plane, in ms: the
    /// TV's display latency, which nothing else measures. Sampled at the report itself, since the
    /// position only arrives every 200 ms.
    lag_min: i64,
    lag_max: i64,
    lag_sum: i64,
    lag_samples: i64,
    /// The video sink's own counters (callback types 47 / 46, `streamQualityInfo`).
    sink_displayed: i64,
    sink_dropped: i64,
    max_feed_us: u128,
    max_gap_us: u128,
    last_feed: Option<Instant>,
    sizes: crate::repeats::FrameSizes,
}

impl Stats {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            fed: 0,
            full: 0,
            lag_min: i64::MAX,
            lag_max: 0,
            lag_sum: 0,
            lag_samples: 0,
            sink_displayed: 0,
            sink_dropped: 0,
            max_feed_us: 0,
            max_gap_us: 0,
            last_feed: None,
            sizes: crate::repeats::FrameSizes::default(),
        }
    }

    fn report(&mut self, presented: u64) {
        if self.since.elapsed() < Duration::from_secs(5) {
            return;
        }
        eprintln!(
            "starfish: fed={} presented={} buffer-full-drops={} {} plane-lag avg={}ms min={}ms max={}ms sink-displayed={} sink-dropped={} max-feed={}us max-gap={}us",
            self.fed,
            presented,
            self.full,
            self.sizes.take(),
            self.lag_sum / self.lag_samples.max(1),
            if self.lag_samples > 0 { self.lag_min } else { 0 },
            self.lag_max,
            self.sink_displayed,
            self.sink_dropped,
            self.max_feed_us,
            self.max_gap_us,
        );
        *self = Self {
            last_feed: self.last_feed,
            ..Self::new()
        };
    }
}

impl VideoDecoder for StarfishDecoder {
    fn decode(&mut self, frame: &EncodedFrame) -> Result<Decoded, String> {
        // Arrival time, not the stream's RTP clock: the pipeline paces presentation by PTS, and
        // stream timestamps carry whatever head start the stream had over Load/Play, which it then
        // holds as a constant delay (measured 9 s). Evened out, or the TV keeps changing its mind
        // about the frame rate.
        let arrival = i64::try_from(self.opened.elapsed().as_nanos()).unwrap_or(i64::MAX);
        let skipped = match (self.last_index, frame.frame_index) {
            (Some(last), Some(index)) => index.wrapping_sub(last).wrapping_sub(1),
            _ => 0,
        };
        self.last_index = frame.frame_index;
        let pts = self.pacer.stamp(arrival, if skipped < 600 { skipped } else { 0 });
        if self.recent.len() == REMEMBERED {
            self.recent.pop_front();
        }
        self.recent.push_back(Remembered {
            index: frame.frame_index,
            kinds: nal_kinds(self.codec, &frame.data),
            bytes: frame.data.len(),
            data: self.recording.then(|| Arc::clone(&frame.data)),
        });
        // A full source buffer means the decoder is behind; waiting only adds latency.
        let started = Instant::now();
        if let Some(last) = self.stats.last_feed {
            let gap = started - last;
            self.stats.max_gap_us = self.stats.max_gap_us.max(gap.as_micros());
            // Half a frame late: the screen shows the previous picture once more.
            if gap.as_micros() * u128::from(self.fps.max(1)) > 1_500_000 {
                self.picture.counts.late += 1;
            }
        }
        self.stats.last_feed = Some(started);
        let result = self.video.feed(&frame.data, pts);
        self.stats.max_feed_us = self.stats.max_feed_us.max(started.elapsed().as_micros());
        self.stats.fed += 1;
        self.stats.sizes.record(frame.data.len());
        if result == FeedResult::BufferFull {
            self.stats.full += 1;
        }
        if result == FeedResult::Accepted {
            self.unshown += 1;
        }
        let mut pipeline_error = None;
        let mut restart = false;
        for event in self.video.events().try_iter() {
            match event {
                Event::FrameReady { pts } => {
                    if self.presented == 0 {
                        crate::set_reports_shown(true);
                    }
                    self.presented += 1;
                    self.unshown = 0;
                    let now = i64::try_from(self.opened.elapsed().as_nanos()).unwrap_or(i64::MAX);
                    let lag = (now - pts) / 1_000_000;
                    let stats = &mut self.stats;
                    (stats.lag_min, stats.lag_max) = (stats.lag_min.min(lag), stats.lag_max.max(lag));
                    stats.lag_sum += lag;
                    stats.lag_samples += 1;
                    sample_lag(&mut self.lag_window, lag);
                }
                Event::Error { code, message } => {
                    pipeline_error.get_or_insert(format!("pipeline error {code}: {message}"));
                }
                Event::Resized { width, height } => {
                    if !self.adaptive {
                        pipeline_error.get_or_insert(format!("the picture changed to {width}x{height}"));
                    }
                }
                Event::Other { kind: CB_HDR, num, .. } => {
                    let first = self.hdr.is_none();
                    let changed = hdr_changed(&mut self.hdr, num);
                    if first || changed {
                        crate::hdr_on_screen(num != 0);
                    }
                    if changed && self.adaptive {
                        eprintln!("starfish: the picture changed to {}", if num != 0 { "HDR" } else { "SDR" });
                        restart = true;
                    }
                }
                Event::Other { kind: 47, num, .. } => {
                    self.stats.sink_displayed += num;
                    self.picture.shown(u32::try_from(num).unwrap_or(0), Instant::now());
                }
                Event::Other { kind: 46, num, .. } => {
                    self.stats.sink_dropped += num;
                    self.picture.counts.dropped += u32::try_from(num).unwrap_or(0);
                }
                Event::Other { .. } => {}
            }
        }
        self.stats.report(self.presented);
        if let Some(stats) = self.picture.publish(Instant::now()) {
            crate::set_picture_stats(Some(stats));
        }
        if let Some(error) = pipeline_error {
            if self.borrowed && self.presented == 0 {
                crate::refuse_fast_1440p(&error);
            }
            return Err(error);
        }
        if !restart && self.tuning.1.elapsed() >= Duration::from_secs(1) {
            self.tuning.1 = Instant::now();
            // Developer aid: a changed tuning file takes effect in a fresh pipeline, mid-stream.
            if tuning_changed() != self.tuning.0 {
                eprintln!("starfish: {TUNING_FILE} changed");
                restart = true;
            }
        }
        if restart {
            return Ok(Decoded::Restart);
        }
        match result {
            FeedResult::Accepted => {
                let stale = self.refresh.as_mut().is_some_and(|refresh| refresh.due(frame.keyframe, started));
                match self.check_shown()? {
                    Decoded::Accepted if stale => Ok(Decoded::Stale),
                    decoded => Ok(decoded),
                }
            }
            FeedResult::BufferFull => Ok(Decoded::Skipped),
            FeedResult::Error => Err("Feed rejected the access unit".into()),
        }
    }

    fn presented_frames(&self) -> u64 {
        self.presented
    }
}

pub fn decoder_factory(app_id: String, display: Rect) -> Arc<DecoderFactory> {
    Arc::new(move |config: &MediaStreamConfig| {
        let codec = match config.codec {
            MediaVideoCodec::H264 => VideoCodec::H264,
            MediaVideoCodec::H265 => VideoCodec::H265,
            MediaVideoCodec::Av1 => VideoCodec::Av1,
        };
        let mut payload = LoadPayload::live(codec, config.width, config.height, config.fps);
        payload.adaptive = needs_envelope(config.width, config.height, config.fps);
        if crate::fast_1440p() {
            payload.envelope = crate::declared_picture(codec == VideoCodec::H265, config.width, config.height, config.fps);
        }
        if let Some((width, height, fps)) = payload.envelope {
            eprintln!("starfish: {}x{} at {} fps declared as {width}x{height} at {fps} fps", config.width, config.height, config.fps);
        }
        let borrowed = payload.envelope.is_some();
        let payload = tuned(payload);
        let adaptive = payload.adaptive;
        let video = StarfishVideo::open(OpenConfig {
            app_id: app_id.clone(),
            payload,
            display,
        })
        .inspect_err(|error| {
            if borrowed {
                crate::refuse_fast_1440p(error);
            }
        })?;
        Ok(Box::new(StarfishDecoder {
            video,
            codec,
            adaptive,
            borrowed,
            pacer: Pacer::new(config.fps),
            last_index: None,
            unshown: 0,
            fps: config.fps.max(30),
            recent: VecDeque::with_capacity(REMEMBERED),
            recording: std::path::Path::new(RECORD_FILE).exists(),
            opened: Instant::now(),
            refresh: (codec == VideoCodec::H265).then(|| Refresh::new(Instant::now())),
            presented: 0,
            stats: Stats::new(),
            lag_window: (Instant::now(), 0, 0),
            picture: PictureWindow::new(Instant::now()),
            hdr: None,
            tuning: (tuning_changed(), Instant::now()),
        }) as Box<dyn VideoDecoder>)
    })
}

/// Developer aid for latency experiments: `key=value` lines in this file override the load
/// payload at each stream start, so variants are compared without reinstalling. The app jail's
/// `/tmp` is the TV's.
const TUNING_FILE: &str = "/tmp/io.github.gfnwebos.starfish";

fn tuning_changed() -> Option<std::time::SystemTime> {
    std::fs::metadata(TUNING_FILE).and_then(|meta| meta.modified()).ok()
}

fn tuned(mut payload: LoadPayload) -> LoadPayload {
    let Ok(tuning) = std::fs::read_to_string(TUNING_FILE) else { return payload };
    for line in tuning.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        let flag = value == "true";
        match key {
            "provider" => payload.provider = value.to_owned(),
            "contents_type" => payload.contents_type = if value == "LIVE" { "LIVE" } else { "WEBRTC" },
            "video_buffer_max" => payload.video_buffer_max = value.parse().unwrap_or(payload.video_buffer_max),
            "adaptive" => payload.adaptive = flag,
            "low_delay" => payload.low_delay = flag,
            "audio_sync" => payload.audio_sync = flag,
            "pause_at_decode_time" => payload.pause_at_decode_time = flag,
            "corrupted_frame_info" => payload.corrupted_frame_info = flag,
            _ => eprintln!("starfish: {TUNING_FILE}: unknown key {key}"),
        }
    }
    eprintln!("starfish: tuned payload {payload:?}");
    payload
}
