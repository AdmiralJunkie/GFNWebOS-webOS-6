//! The TV's NDL DirectMedia video path: access units go straight to the hardware decoder with no
//! media pipeline in between, which is why moonlight-tv prefers it over Starfish (ss4s
//! `ndl-webos4` and `ndl-webos5`).
//!
//! - API v2 (webOS 5+, H.264, H.265 and AV1): `NDL_DirectMediaLoad` with a media description,
//!   then `NDL_DirectVideoPlay` with a timestamp in milliseconds since the load, as ss4s's
//!   `ndl-webos5` does. There is no callback per frame; the frames the TV holds
//!   (`NDL_DirectVideoGetRenderBufferLength`) stand in for the display lag. HDR10 from the
//!   stream's Main 10 header and its SEI messages (`NDL_DirectVideoSetHDRInfo`).
//! - API v1 (webOS 4, H.264 only, used where v2 is missing): `NDL_DirectVideoOpen` and a callback
//!   per frame. An OLED48A16LA (webOS 6) has v2 only.
//!
//! The frames are stamped on an even grid of the stream's frame rate, as for Starfish
//! (`gfn_starfish::pacing`): stamped as they came off the Wi-Fi, they made some TVs change their
//! mind about the frame rate once a second. ss4s does stamp them like that.
//!
//! NDL shows each frame as soon as it arrives, so one that Wi-Fi delivers late shows as a stutter.
//! With smoothing, a pacer thread holds frames back by one or two frame lengths and plays each at
//! its sender time (`EncodedFrame::timestamp`), so a frame up to that late still shows on time.
//!
//! The library is dlopen'd and each function looked up on its own, so a TV without the library,
//! or without one of the APIs, only loses that option.

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use opennow_streamer_platform_webos::{EncodedFrame, MediaStreamConfig, MediaVideoCodec};

use gfn_starfish::pacing;

use crate::headers::{self, HdrMetadata};
use crate::repeats::FrameSizes;
use crate::{Decoded, VideoDecoder};

const LIBRARY: &CStr = c"libNDL_directmedia.so.1";

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

const RTLD_NOW: c_int = 2;

/// `NDL_DIRECTVIDEO_DATA_INFO_T`. `source` stays NONE as in ss4s, the only proven caller.
#[repr(C)]
struct VideoInfo {
    width: c_int,
    height: c_int,
    source: c_int,
}

type PlayCallback = extern "C" fn(u64);
type LoadCallback = extern "C" fn(c_int, i64, *const c_char);

/// `NDL_DIRECTMEDIA_DATA_INFO_T` (API v2): the video description, then a 32-byte audio union
/// (8-aligned, for the Opus description's double) left zeroed: no audio through NDL.
#[repr(C)]
struct MediaInfo {
    width: c_int,
    height: c_int,
    video_type: c_int,
    unknown1: c_int,
    audio: [u64; 4],
}

/// `NDL_VIDEO_TYPE_*` (API v2).
fn v2_video_type(codec: MediaVideoCodec) -> c_int {
    match codec {
        MediaVideoCodec::H264 => 1,
        MediaVideoCodec::H265 => 2,
        MediaVideoCodec::Av1 => 4,
    }
}

/// `NDL_DirectVideoSetHDRInfo`: the NDK header declares twelve ints, newer firmware (ss4s) takes
/// a struct of fifteen, passed the same way on ARM; the last three (transfer, primaries, matrix)
/// are ignored by the older one.
type SetHdrInfo = extern "C" fn(c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int) -> c_int;

/// API v1 functions.
struct V1 {
    video_open: extern "C" fn(*mut VideoInfo) -> c_int,
    video_close: extern "C" fn() -> c_int,
    video_set_area: extern "C" fn(c_int, c_int, c_int, c_int) -> c_int,
    video_set_callback: extern "C" fn(PlayCallback) -> c_int,
    video_play: extern "C" fn(*const c_void, u32, u64) -> c_int,
}

/// API v2 functions.
struct V2 {
    media_load: extern "C" fn(*mut MediaInfo, LoadCallback) -> c_int,
    media_unload: extern "C" fn() -> c_int,
    video_play: extern "C" fn(*const c_void, u32, i64) -> c_int,
    render_buffer_length: extern "C" fn(*mut c_int) -> c_int,
    set_hdr_info: Option<SetHdrInfo>,
}

struct Api {
    get_error: extern "C" fn() -> *const c_char,
    v1: Result<V1, String>,
    v2: Result<V2, String>,
}

impl Api {
    fn error(&self) -> String {
        let message = (self.get_error)();
        if message.is_null() { "unknown error".into() } else { unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned() }
    }
}

/// Loaded and initialised once per process: ss4s also initialises at startup and only quits on
/// exit, and a second `NDL_DirectMediaInit` after `Quit` has never been exercised.
static API: OnceLock<Result<Api, String>> = OnceLock::new();

fn api(app_id: &str) -> Result<&'static Api, String> {
    API.get_or_init(|| load(app_id)).as_ref().map_err(Clone::clone)
}

fn load(app_id: &str) -> Result<Api, String> {
    unsafe {
        let lib = dlopen(LIBRARY.as_ptr(), RTLD_NOW);
        if lib.is_null() {
            let reason = dlerror();
            let reason = if reason.is_null() { "not found".into() } else { CStr::from_ptr(reason).to_string_lossy() };
            return Err(format!("{}: {reason}", LIBRARY.to_string_lossy()));
        }
        let symbol = |name: &CStr| {
            let address = dlsym(lib, name.as_ptr());
            if address.is_null() { Err(format!("{} lacks {}", LIBRARY.to_string_lossy(), name.to_string_lossy())) } else { Ok(address) }
        };
        // Older headers declare a second argument (a resource-released callback), newer ones none;
        // passing a null second argument suits both under the ARM calling convention.
        let init: extern "C" fn(*const c_char, *const c_void) -> c_int =
            std::mem::transmute(symbol(c"NDL_DirectMediaInit")?);
        let v1 = (|| {
            Ok::<_, String>(V1 {
                video_open: std::mem::transmute(symbol(c"NDL_DirectVideoOpen")?),
                video_close: std::mem::transmute(symbol(c"NDL_DirectVideoClose")?),
                video_set_area: std::mem::transmute(symbol(c"NDL_DirectVideoSetArea")?),
                video_set_callback: std::mem::transmute(symbol(c"NDL_DirectVideoSetCallback")?),
                video_play: std::mem::transmute(symbol(c"NDL_DirectVideoPlayWithCallback")?),
            })
        })();
        let v2 = (|| {
            Ok::<_, String>(V2 {
                media_load: std::mem::transmute(symbol(c"NDL_DirectMediaLoad")?),
                media_unload: std::mem::transmute(symbol(c"NDL_DirectMediaUnload")?),
                video_play: std::mem::transmute(symbol(c"NDL_DirectVideoPlay")?),
                render_buffer_length: std::mem::transmute(symbol(c"NDL_DirectVideoGetRenderBufferLength")?),
                set_hdr_info: symbol(c"NDL_DirectVideoSetHDRInfo").ok().map(|address| std::mem::transmute::<*mut c_void, SetHdrInfo>(address)),
            })
        })();
        eprintln!("ndl: API v1 {}, API v2 {}", if v1.is_ok() { "found" } else { "missing" }, if v2.is_ok() { "found" } else { "missing" });
        let api = Api { get_error: std::mem::transmute(symbol(c"NDL_DirectMediaGetError")?), v1, v2 };
        let app_id = CString::new(app_id).map_err(|e| e.to_string())?;
        if init(app_id.as_ptr(), std::ptr::null()) != 0 {
            return Err(format!("NDL_DirectMediaInit: {}", api.error()));
        }
        Ok(api)
    }
}

/// Feed-to-callback times, written by NDL's callback thread. The callback's userdata is the feed
/// time in microseconds since `EPOCH`.
static EPOCH: OnceLock<Instant> = OnceLock::new();
static DONE: AtomicU64 = AtomicU64::new(0);
static LAG_SUM_US: AtomicI64 = AtomicI64::new(0);
static LAG_COUNT: AtomicI64 = AtomicI64::new(0);
static LAG_MIN_US: AtomicI64 = AtomicI64::new(i64::MAX);
static LAG_MAX_US: AtomicI64 = AtomicI64::new(0);

fn micros_now() -> u64 {
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_micros()).unwrap_or(u64::MAX)
}

extern "C" fn on_frame_done(fed_at_us: u64) {
    let lag = i64::try_from(micros_now().saturating_sub(fed_at_us)).unwrap_or(i64::MAX);
    DONE.fetch_add(1, Ordering::Relaxed);
    LAG_SUM_US.fetch_add(lag, Ordering::Relaxed);
    LAG_COUNT.fetch_add(1, Ordering::Relaxed);
    LAG_MIN_US.fetch_min(lag, Ordering::Relaxed);
    LAG_MAX_US.fetch_max(lag, Ordering::Relaxed);
}

extern "C" fn on_load_event(kind: c_int, number: i64, text: *const c_char) {
    let text = if text.is_null() { String::new() } else { unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned() };
    eprintln!("ndl: load event type={kind} num={number} {text}");
}

/// Which API a decoder plays through, and its state.
enum Path {
    V1 { done_at_open: u64 },
    V2(V2State),
}

struct V2State {
    frame_ms: f64,
    held: c_int,
    lag_sum_ms: f64,
    lag_count: u32,
    h265: bool,
    hdr: Option<bool>,
    pacer: Option<Pacer>,
    stamps: Stamps,
    /// See [`crate::hdr_asked`].
    wants_hdr: bool,
}

/// Timestamps for `NDL_DirectVideoPlay`.
struct Stamps {
    loaded: Instant,
    grid: pacing::Pacer,
    last_index: Option<u32>,
}

impl Stamps {
    fn new(loaded: Instant, fps: u32) -> Self {
        Self { loaded, grid: pacing::Pacer::new(fps), last_index: None }
    }

    /// Milliseconds since the load for the frame about to be played, always later than the last.
    fn next(&mut self, index: Option<u32>) -> i64 {
        let skipped = match (self.last_index, index) {
            (Some(last), Some(index)) => index.wrapping_sub(last).wrapping_sub(1),
            _ => 0,
        };
        self.last_index = index;
        let now = i64::try_from(self.loaded.elapsed().as_nanos()).unwrap_or(i64::MAX);
        self.grid.stamp(now, if skipped < 600 { skipped } else { 0 }) / 1_000_000
    }
}

/// What the pacer thread reports back.
#[derive(Default)]
struct Counts {
    rejected: AtomicU64,
    queued: AtomicU64,
    /// Frames that missed the margin by up to 2, 4 and 8 ms, and by more: how much margin they needed.
    late: [AtomicU64; 4],
    refused_since_asked: AtomicBool,
}

struct Paced {
    data: Arc<[u8]>,
    index: Option<u32>,
    timestamp: u64,
    clock_rate: u32,
    arrived: Instant,
}

struct Pacer {
    frames: usize,
    send: Option<mpsc::Sender<Paced>>,
    thread: Option<JoinHandle<()>>,
}

fn play_v2(v2: &V2, pts: i64, data: &[u8]) -> c_int {
    let Ok(size) = u32::try_from(data.len()) else { return -1 };
    (v2.video_play)(data.as_ptr().cast(), size, pts)
}

/// The pacer: plays each frame `frames` frame lengths after the earliest arrival its sender time
/// allows, tracking that baseline once a second so clock drift and route changes don't add lag.
/// A frame later than the margin plays at once; the queue never holds more than a few frames.
fn pace(api: &'static Api, loaded: Instant, frames: usize, fps: u32, receive: mpsc::Receiver<Paced>, counts: Arc<Counts>) {
    let Ok(v2) = api.v2.as_ref() else { return };
    let delay = frames as f64 / f64::from(fps.max(1));
    let epoch = Instant::now();
    let mut queue: VecDeque<(Instant, Option<u32>, Arc<[u8]>)> = VecDeque::new();
    let mut stamps = Stamps::new(loaded, fps);
    let (mut media, mut last): (f64, Option<u32>) = (0.0, None);
    let (mut base, mut earliest, mut window) = (None::<f64>, f64::MAX, Instant::now());
    loop {
        let wait = queue.front().map_or(Duration::from_millis(500), |(due, ..)| due.saturating_duration_since(Instant::now()));
        match receive.recv_timeout(wait) {
            Ok(frame) => {
                let arrived = frame.arrived.duration_since(epoch).as_secs_f64();
                // RTP timestamps are 32-bit; a jump of over a second is a new timeline.
                #[allow(clippy::cast_possible_truncation)]
                let stamp = frame.timestamp as u32;
                let step = match (last, frame.clock_rate) {
                    (Some(previous), rate) if rate > 0 => f64::from(stamp.wrapping_sub(previous)) / f64::from(rate),
                    _ => f64::NAN,
                };
                if frame.clock_rate == 0 {
                    media = arrived;
                } else if step.is_finite() && step <= 1.0 {
                    media += step;
                } else {
                    media = 0.0;
                    base = None;
                    earliest = f64::MAX;
                }
                last = Some(stamp);
                let offset = arrived - media;
                earliest = earliest.min(offset);
                let baseline = *base.get_or_insert(offset);
                let due_at = (media + baseline + delay).max(0.0);
                if due_at < arrived {
                    counts.late[lateness(arrived - due_at)].fetch_add(1, Ordering::Relaxed);
                }
                queue.push_back((epoch + Duration::from_secs_f64(due_at), frame.index, frame.data));
                counts.queued.fetch_add(1, Ordering::Relaxed);
                if window.elapsed() >= Duration::from_secs(1) {
                    base = Some(baseline + (earliest - baseline) / 2.0);
                    earliest = f64::MAX;
                    window = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        let now = Instant::now();
        while let Some((due, ..)) = queue.front() {
            if *due > now && queue.len() <= frames + 3 {
                break;
            }
            let Some((_, index, data)) = queue.pop_front() else { break };
            counts.queued.fetch_sub(1, Ordering::Relaxed);
            let rc = play_v2(v2, stamps.next(index), &data);
            if rc != 0 {
                if counts.rejected.fetch_add(1, Ordering::Relaxed) % 60 == 0 {
                    eprintln!("ndl: frame refused ({rc}): {}", api.error());
                }
                counts.refused_since_asked.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// Which of [`Counts::late`] a frame this many seconds past the margin belongs to.
fn lateness(seconds: f64) -> usize {
    [0.002, 0.004, 0.008].iter().position(|limit| seconds <= *limit).unwrap_or(3)
}

/// HDR10 metadata for NDL. ss4s passes Moonlight's units: luminance maximum in cd/m², minimum in
/// 0.0001 cd/m², the rest as in the SEI.
fn set_hdr_info(v2: &V2, metadata: &HdrMetadata) {
    let Some(set) = v2.set_hdr_info else {
        eprintln!("ndl: no NDL_DirectVideoSetHDRInfo; the TV goes by the stream alone");
        return;
    };
    let [gx, gy, bx, by, rx, ry] = metadata.primaries.map(c_int::from);
    let [wx, wy] = metadata.white_point.map(c_int::from);
    let max = c_int::try_from(metadata.max_luminance / 10_000).unwrap_or(c_int::MAX);
    let min = c_int::try_from(metadata.min_luminance).unwrap_or(c_int::MAX);
    let (cll, fall) = (c_int::from(metadata.max_content_light), c_int::from(metadata.max_average_light));
    // Transfer 16 (SMPTE ST 2084), primaries 9 and matrix 9 (BT.2020).
    let rc = set(gx, gy, bx, by, rx, ry, wx, wy, max, min, cll, fall, 16, 9, 9);
    eprintln!("ndl: HDR info {metadata:?} -> {rc}");
}

/// Only one NDL video can be open per process; the video thread opens at most one at a time.
pub struct NdlDecoder {
    api: &'static Api,
    path: Path,
    fed: u64,
    rejected: u64,
    since: Instant,
    lag_window: (Instant, i64, i64),
    counts: Arc<Counts>,
    sizes: FrameSizes,
}

impl NdlDecoder {
    /// `smoothing` is how many frames the pacer holds back; 0 plays each frame as it arrives.
    pub fn open(app_id: &str, config: &MediaStreamConfig, smoothing: u32) -> Result<Self, String> {
        let api = api(app_id)?;
        let width = c_int::try_from(config.width).map_err(|e| e.to_string())?;
        let height = c_int::try_from(config.height).map_err(|e| e.to_string())?;
        let counts = Arc::new(Counts::default());
        let path = match (&api.v2, config.codec) {
            (Ok(v2), codec) => {
                let mut info = MediaInfo { width, height, video_type: v2_video_type(codec), unknown1: 0, audio: [0; 4] };
                if (v2.media_load)(&raw mut info, on_load_event) != 0 {
                    return Err(format!("NDL_DirectMediaLoad {} {width}x{height}: {}", codec.label(), api.error()));
                }
                let loaded = Instant::now();
                let pacer = (smoothing > 0).then(|| {
                    let (send, receive) = mpsc::channel();
                    let (frames, fps, counts) = (smoothing as usize, config.fps, Arc::clone(&counts));
                    let thread = std::thread::Builder::new()
                        .name("ndl-pacer".into())
                        .spawn(move || pace(api, loaded, frames, fps, receive, counts))
                        .ok();
                    Pacer { frames, send: Some(send), thread }
                });
                eprintln!("ndl: v2 loaded {} {width}x{height}@{} smoothing={smoothing}", codec.label(), config.fps);
                Path::V2(V2State {
                    frame_ms: 1000.0 / f64::from(config.fps.max(1)),
                    held: 0,
                    lag_sum_ms: 0.0,
                    lag_count: 0,
                    h265: codec == MediaVideoCodec::H265,
                    hdr: None,
                    pacer,
                    stamps: Stamps::new(loaded, config.fps),
                    wants_hdr: crate::hdr_asked(),
                })
            }
            (Err(missing), MediaVideoCodec::H264) => {
                let v1 = api.v1.as_ref().map_err(|e| format!("{missing}; {e}"))?;
                let mut info = VideoInfo { width, height, source: 0 };
                if (v1.video_open)(&raw mut info) != 0 {
                    return Err(format!("NDL_DirectVideoOpen {width}x{height}: {}", api.error()));
                }
                (v1.video_set_callback)(on_frame_done);
                let (x, y, w, h) = fit_full_hd(width, height);
                (v1.video_set_area)(x, y, w, h);
                eprintln!("ndl: v1 open {width}x{height}@{} area {x},{y} {w}x{h} (no smoothing on API v1)", config.fps);
                Path::V1 { done_at_open: DONE.load(Ordering::Relaxed) }
            }
            (Err(missing), other) => return Err(format!("{missing}; API v1 plays H.264 only, not {}", other.label())),
        };
        Ok(Self { api, path, fed: 0, rejected: 0, since: Instant::now(), lag_window: (Instant::now(), 0, 0), counts, sizes: FrameSizes::default() })
    }

    /// API v2: the frames the TV holds, times a frame's length, as ss4s estimates the latency.
    fn sample_v2(&mut self) {
        let Path::V2(V2State { frame_ms, held, lag_sum_ms, lag_count, .. }) = &mut self.path else { return };
        let Ok(v2) = self.api.v2.as_ref() else { return };
        let mut length: c_int = 0;
        if (v2.render_buffer_length)(&raw mut length) == 0 {
            *held = length.max(0);
            *lag_sum_ms += f64::from(*held) * *frame_ms;
            *lag_count += 1;
        }
    }

    fn report_v2(&mut self) {
        if self.lag_window.0.elapsed() >= Duration::from_millis(100) {
            self.sample_v2();
            self.lag_window.0 = Instant::now();
        }
        let Path::V2(V2State { held, lag_sum_ms, lag_count, pacer, frame_ms, .. }) = &mut self.path else { return };
        if *lag_count > 0 && self.since.elapsed() >= Duration::from_secs(1) {
            // With smoothing, the frames held back count towards the lag too.
            let smoothing = pacer.as_ref().map_or(0.0, |pacer| pacer.frames as f64 * *frame_ms);
            #[allow(clippy::cast_possible_truncation)]
            let average = (*lag_sum_ms / f64::from(*lag_count) + smoothing) as i64;
            crate::set_display_lag_ms(Some(average));
            if self.lag_window.2 % 5 == 4 {
                let [two, four, eight, more] = [0, 1, 2, 3].map(|by| self.counts.late[by].load(Ordering::Relaxed));
                eprintln!(
                    "ndl: fed={} rejected={} held={held} queued={} late={} by-2/4/8/+ms={two}/{four}/{eight}/{more} {} buffer-lag avg={average}ms",
                    self.fed,
                    self.rejected + self.counts.rejected.load(Ordering::Relaxed),
                    self.counts.queued.load(Ordering::Relaxed),
                    two + four + eight + more,
                    self.sizes.take(),
                );
            }
            self.lag_window.2 += 1;
            (*lag_sum_ms, *lag_count) = (0.0, 0);
            self.since = Instant::now();
        }
    }

    fn report(&mut self) {
        if matches!(self.path, Path::V2(_)) {
            self.report_v2();
            return;
        }
        let window = &mut self.lag_window;
        if window.0.elapsed() >= Duration::from_secs(1) {
            let (sum, count) = (LAG_SUM_US.swap(0, Ordering::Relaxed), LAG_COUNT.swap(0, Ordering::Relaxed));
            window.1 += sum;
            window.2 += count;
            if count > 0 {
                crate::set_display_lag_ms(Some(sum / count / 1000));
            }
            window.0 = Instant::now();
        }
        if self.since.elapsed() >= Duration::from_secs(5) {
            let (sum, count) = (self.lag_window.1, self.lag_window.2);
            eprintln!(
                "ndl: fed={} done={} rejected={} {} callback-lag avg={}ms min={}ms max={}ms",
                self.fed,
                self.presented_frames(),
                self.rejected,
                self.sizes.take(),
                sum / count.max(1) / 1000,
                if count > 0 { LAG_MIN_US.swap(i64::MAX, Ordering::Relaxed) / 1000 } else { 0 },
                LAG_MAX_US.swap(0, Ordering::Relaxed) / 1000,
            );
            (self.lag_window.1, self.lag_window.2) = (0, 0);
            self.since = Instant::now();
        }
    }
}

/// NDL places the plane in 1920x1080 UI coordinates whatever the stream size; letterbox to fit.
fn fit_full_hd(width: c_int, height: c_int) -> (c_int, c_int, c_int, c_int) {
    let scaled_height = 1920 * height / width;
    if scaled_height <= 1080 {
        (0, (1080 - scaled_height) / 2, 1920, scaled_height)
    } else {
        let scaled_width = 1920 * 1080 / scaled_height;
        ((1920 - scaled_width) / 2, 0, scaled_width, 1080)
    }
}

impl VideoDecoder for NdlDecoder {
    fn decode(&mut self, frame: &EncodedFrame) -> Result<Decoded, String> {
        let size = u32::try_from(frame.data.len()).map_err(|e| e.to_string())?;
        let api = self.api;
        let rc = match (&mut self.path, &api.v1, &api.v2) {
            (Path::V1 { .. }, Ok(v1), _) => (v1.video_play)(frame.data.as_ptr().cast(), size, micros_now()),
            (Path::V2(state), _, Ok(v2)) => {
                // A stream asked for in HDR is HDR if it is Main 10.
                if state.h265 && frame.keyframe {
                    if let Some(depth) = headers::h265_bit_depth(&frame.data) {
                        let hdr = depth >= 10 && state.wants_hdr;
                        if state.hdr != Some(hdr) {
                            if depth >= 10 && !hdr {
                                eprintln!("ndl: SDR stream in {depth} bits");
                            }
                            if hdr {
                                let mut metadata = HdrMetadata::default();
                                let from_stream = headers::h265_hdr_sei(&frame.data, &mut metadata);
                                eprintln!("ndl: HDR stream ({depth}-bit), metadata {}", if from_stream { "from its SEI" } else { "assumed (no SEI)" });
                                set_hdr_info(v2, &metadata);
                            }
                            crate::hdr_on_screen(hdr);
                            state.hdr = Some(hdr);
                        }
                    }
                }
                match state.pacer.as_ref().and_then(|pacer| pacer.send.as_ref()) {
                    Some(send) => {
                        let paced = Paced { data: Arc::clone(&frame.data), index: frame.frame_index, timestamp: frame.timestamp, clock_rate: frame.clock_rate_hz, arrived: Instant::now() };
                        if send.send(paced).is_err() {
                            return Err("NDL pacer stopped".into());
                        }
                        i32::from(self.counts.refused_since_asked.swap(false, Ordering::Relaxed))
                    }
                    None => play_v2(v2, state.stamps.next(frame.frame_index), &frame.data),
                }
            }
            _ => return Err("NDL API gone".into()),
        };
        self.fed += 1;
        self.sizes.record(frame.data.len());
        self.report();
        if rc == 0 {
            Ok(Decoded::Accepted)
        } else {
            // A refused access unit has never been seen to mean a dead decoder; the pipeline
            // requests a keyframe for the broken chain. The pacer counts its own refusals.
            if !matches!(&self.path, Path::V2(state) if state.pacer.is_some()) {
                if self.rejected % 60 == 0 {
                    eprintln!("ndl: frame refused ({rc}): {}", api.error());
                }
                self.rejected += 1;
            }
            Ok(Decoded::Skipped)
        }
    }

    fn presented_frames(&self) -> u64 {
        match &self.path {
            Path::V1 { done_at_open } => DONE.load(Ordering::Relaxed) - done_at_open,
            // No callback per frame: what went in, less what the TV still holds.
            Path::V2(state) => {
                let gone = self.rejected + self.counts.rejected.load(Ordering::Relaxed) + self.counts.queued.load(Ordering::Relaxed);
                self.fed.saturating_sub(gone).saturating_sub(u64::try_from(state.held).unwrap_or(0))
            }
        }
    }
}

impl Drop for NdlDecoder {
    fn drop(&mut self) {
        match (&mut self.path, &self.api.v1, &self.api.v2) {
            (Path::V1 { .. }, Ok(v1), _) => {
                (v1.video_close)();
            }
            (Path::V2(state), _, Ok(v2)) => {
                // The pacer plays its last frames and stops once its queue's sender is gone.
                if let Some(pacer) = state.pacer.as_mut() {
                    pacer.send = None;
                    if let Some(thread) = pacer.thread.take() {
                        let _ = thread.join();
                    }
                }
                (v2.media_unload)();
            }
            _ => {}
        }
        crate::set_display_lag_ms(None);
        eprintln!("ndl: closed");
    }
}

#[cfg(test)]
mod tests {
    use super::{fit_full_hd, lateness};

    #[test]
    fn late_frames_are_sorted_by_how_much_margin_they_lacked() {
        assert_eq!([0.0001, 0.002, 0.003, 0.008, 0.0081, 0.5].map(lateness), [0, 0, 1, 2, 3, 3]);
    }

    #[test]
    fn letterboxes_into_full_hd() {
        assert_eq!(fit_full_hd(2560, 1440), (0, 0, 1920, 1080));
        assert_eq!(fit_full_hd(1920, 800), (0, 140, 1920, 800));
        assert_eq!(fit_full_hd(1440, 1080), (240, 0, 1440, 1080));
    }
}
