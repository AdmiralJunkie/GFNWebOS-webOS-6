//! The TV's NDL DirectMedia video path: access units go straight to the hardware decoder with no
//! media pipeline in between, which is why moonlight-tv prefers it over Starfish (ss4s
//! `ndl-webos4` and `ndl-webos5`).
//!
//! - API v1 (webOS 4, [`NdlDecoder`] with H.264): `NDL_DirectVideoOpen` and a callback per frame.
//! - API v2 (webOS 5+, [`NdlDecoder`] with H.265): `NDL_DirectMediaLoad` with a media description,
//!   then `NDL_DirectVideoPlay` with a timestamp in milliseconds since the load, as ss4s's
//!   `ndl-webos5` does. There is no callback per frame; the frames the TV holds
//!   (`NDL_DirectVideoGetRenderBufferLength`) stand in for the display lag. No HDR yet.
//!
//! The library is dlopen'd and each function looked up on its own, so a TV without the library,
//! or without one of the APIs, only loses that option.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use opennow_streamer_platform_webos::{EncodedFrame, MediaStreamConfig, MediaVideoCodec};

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

/// `NDL_VIDEO_TYPE_H265` (API v2).
const NDL_VIDEO_TYPE_H265: c_int = 2;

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
    V2 { loaded: Instant, frame_ms: f64, held: c_int, lag_sum_ms: f64, lag_count: u32 },
}

/// Only one NDL video can be open per process; the video thread opens at most one at a time.
pub struct NdlDecoder {
    api: &'static Api,
    path: Path,
    fed: u64,
    rejected: u64,
    since: Instant,
    lag_window: (Instant, i64, i64),
}

impl NdlDecoder {
    pub fn open(app_id: &str, config: &MediaStreamConfig) -> Result<Self, String> {
        let api = api(app_id)?;
        let width = c_int::try_from(config.width).map_err(|e| e.to_string())?;
        let height = c_int::try_from(config.height).map_err(|e| e.to_string())?;
        let path = match config.codec {
            MediaVideoCodec::H264 => {
                let v1 = api.v1.as_ref().map_err(Clone::clone)?;
                let mut info = VideoInfo { width, height, source: 0 };
                if (v1.video_open)(&raw mut info) != 0 {
                    return Err(format!("NDL_DirectVideoOpen {width}x{height}: {}", api.error()));
                }
                (v1.video_set_callback)(on_frame_done);
                let (x, y, w, h) = fit_full_hd(width, height);
                (v1.video_set_area)(x, y, w, h);
                eprintln!("ndl: v1 open {width}x{height}@{} area {x},{y} {w}x{h}", config.fps);
                Path::V1 { done_at_open: DONE.load(Ordering::Relaxed) }
            }
            MediaVideoCodec::H265 => {
                let v2 = api.v2.as_ref().map_err(Clone::clone)?;
                let mut info = MediaInfo { width, height, video_type: NDL_VIDEO_TYPE_H265, unknown1: 0, audio: [0; 4] };
                if (v2.media_load)(&raw mut info, on_load_event) != 0 {
                    return Err(format!("NDL_DirectMediaLoad H.265 {width}x{height}: {}", api.error()));
                }
                eprintln!("ndl: v2 loaded H.265 {width}x{height}@{}", config.fps);
                Path::V2 { loaded: Instant::now(), frame_ms: 1000.0 / f64::from(config.fps.max(1)), held: 0, lag_sum_ms: 0.0, lag_count: 0 }
            }
            other => return Err(format!("NDL plays H.264 and H.265, not {}", other.label())),
        };
        Ok(Self { api, path, fed: 0, rejected: 0, since: Instant::now(), lag_window: (Instant::now(), 0, 0) })
    }

    /// API v2: the frames the TV holds, times a frame's length, as ss4s estimates the latency.
    fn sample_v2(&mut self) {
        let Path::V2 { frame_ms, held, lag_sum_ms, lag_count, .. } = &mut self.path else { return };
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
        let Path::V2 { held, lag_sum_ms, lag_count, .. } = &mut self.path else { return };
        if *lag_count > 0 && self.since.elapsed() >= Duration::from_secs(1) {
            #[allow(clippy::cast_possible_truncation)]
            let average = (*lag_sum_ms / f64::from(*lag_count)) as i64;
            crate::set_display_lag_ms(Some(average));
            if self.lag_window.2 % 5 == 4 {
                eprintln!("ndl: fed={} rejected={} held={held} buffer-lag avg={average}ms", self.fed, self.rejected);
            }
            self.lag_window.2 += 1;
            (*lag_sum_ms, *lag_count) = (0.0, 0);
            self.since = Instant::now();
        }
    }

    fn report(&mut self) {
        if matches!(self.path, Path::V2 { .. }) {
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
                "ndl: fed={} done={} rejected={} callback-lag avg={}ms min={}ms max={}ms",
                self.fed,
                self.presented_frames(),
                self.rejected,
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
        let rc = match (&self.path, &self.api.v1, &self.api.v2) {
            (Path::V1 { .. }, Ok(v1), _) => (v1.video_play)(frame.data.as_ptr().cast(), size, micros_now()),
            (Path::V2 { loaded, .. }, _, Ok(v2)) => {
                let pts = i64::try_from(loaded.elapsed().as_millis()).unwrap_or(i64::MAX);
                (v2.video_play)(frame.data.as_ptr().cast(), size, pts)
            }
            _ => return Err("NDL API gone".into()),
        };
        if rc != 0 && self.rejected % 60 == 0 {
            eprintln!("ndl: frame refused ({rc}): {}", self.api.error());
        }
        self.fed += 1;
        self.report();
        if rc == 0 {
            Ok(Decoded::Accepted)
        } else {
            // A refused access unit has never been seen to mean a dead decoder; the pipeline
            // requests a keyframe for the broken chain.
            self.rejected += 1;
            Ok(Decoded::Skipped)
        }
    }

    fn presented_frames(&self) -> u64 {
        match &self.path {
            Path::V1 { done_at_open } => DONE.load(Ordering::Relaxed) - done_at_open,
            // No callback per frame: what went in, less what the TV still holds.
            Path::V2 { held, .. } => (self.fed - self.rejected).saturating_sub(u64::try_from(*held).unwrap_or(0)),
        }
    }
}

impl Drop for NdlDecoder {
    fn drop(&mut self) {
        match (&self.path, &self.api.v1, &self.api.v2) {
            (Path::V1 { .. }, Ok(v1), _) => {
                (v1.video_close)();
            }
            (Path::V2 { .. }, _, Ok(v2)) => {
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
    use super::fit_full_hd;

    #[test]
    fn letterboxes_into_full_hd() {
        assert_eq!(fit_full_hd(2560, 1440), (0, 0, 1920, 1080));
        assert_eq!(fit_full_hd(1920, 800), (0, 140, 1920, 800));
        assert_eq!(fit_full_hd(1440, 1080), (240, 0, 1440, 1080));
    }
}
