//! On-device probes. `play-file` checks the Starfish live path (Phase 2) without GeForce NOW:
//!
//!     gfn-probe play-file <stream.h264|stream.h265> [--fps 60] [--loops 3] [--app-id <id>]
//!
//! The app id must be the installed package's id: ACB binds the video plane to that application.
//! The TV's bus lets only the package's main executable use the media server, so run the probe from
//! that path (`.../gfn-app`); under another name the media library ends the process silently.
//!
//! `--live` feeds as a game does: each frame is stamped when it is fed, `--delay <ms>` after the
//! load, and `--stall <ms>` holds the frames back that long once a second and then feeds them in a
//! burst, as bad Wi-Fi does; `--jitter <ms>` makes every frame up to that late. `--wander <ms>` lets the
//! delay rise to that and fall again every two seconds. `--paced` evens the
//! timestamps out, as the app does.
//! `--flush-at <frame>` empties the player there, as LG's does by itself
//! when it is fed a broken NAL unit; `--header-at <frame,frame...>` feeds one, the end of a GFN frame header
//! that `patches/opennow-frame-header.patch` keeps out of the stream. `--contents`, `--no-audio-sync`, `--no-low-delay`, `--pause-at-decode`,
//! `--adaptive` and `--buffer <bytes>` change the load payload. `--quiet-wifi` does to the Wi-Fi what a game does.
//! `--size <WxH>` is the picture size the payload declares (1920x1080 by default); like the app, a
//! size above 1080p or a rate above 60 fps also declares `adaptiveStreaming` unless `--no-envelope`.
//!
//!     gfn-probe core-hello <opennow-core> [--data-dir <dir>]
//!
//! Spawns the core, completes the protocol handshake and prints its capabilities and auth state.
//!
//! A full GeForce NOW session is the app itself (`gfn-app`).

mod annexb;

use std::time::{Duration, Instant};

use gfn_starfish::{Event, FeedResult, LoadPayload, OpenConfig, Rect, StarfishVideo, VideoCodec};

const EVENT_LOG: &str = "/tmp/gfn-webos-events.log";

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let result = match args.get(1).map(String::as_str) {
        Some("play-file") => play_file(&args[2..]),
        Some("core-hello") => core_hello(&args[2..]),
        _ => Err(format!(
            "usage: {0} play-file <file> [--fps N] [--loops N] [--app-id ID] [--live [--delay MS] [--stall MS]]\n       {0} core-hello <opennow-core> [--data-dir DIR]",
            args[0]
        )),
    };
    if let Err(error) = result {
        eprintln!("gfn-probe: {error}");
        std::process::exit(1);
    }
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(String::as_str)
}

fn core_hello(args: &[String]) -> Result<(), String> {
    use gfn_core_client::{CoreClient, SpawnOptions};
    let executable = std::path::Path::new(args.first().ok_or("missing opennow-core path")?);
    let data_dir = flag(args, "--data-dir").map(std::path::Path::new);
    let started = Instant::now();
    let (core, _events) = CoreClient::spawn(SpawnOptions {
        executable,
        data_dir,
        shell_version: env!("CARGO_PKG_VERSION"),
        diagnostics: Some(Box::new(|line| eprintln!("core: {line}"))),
    })
    .map_err(|e| e.to_string())?;
    println!("handshake ok in {} ms", started.elapsed().as_millis());
    let session = core
        .request("auth.session.get", serde_json::json!({}), Duration::from_secs(10))
        .map_err(|e| e.to_string())?;
    let signed_in = session.get("session").is_some_and(|s| !s.is_null());
    println!("signed_in={signed_in} persistence={}", session.get("persistence").unwrap_or(&serde_json::Value::Null));
    Ok(())
}

fn play_file(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or("missing input file")?;
    let fps: u32 = flag(args, "--fps").map_or(Ok(60), str::parse).map_err(|_| "bad --fps")?;
    let loops: u32 = flag(args, "--loops").map_or(Ok(3), str::parse).map_err(|_| "bad --loops")?;
    let app_id = flag(args, "--app-id")
        .map(str::to_owned)
        .or_else(|| std::env::var("APPID").ok())
        .ok_or("no --app-id and APPID is not set")?;
    let number = |name: &str, default: u64| flag(args, name).map_or(Ok(default), str::parse).map_err(|_| format!("bad {name}"));
    let has = |name: &str| args.iter().any(|a| a == name);
    let jitter = number("--jitter", 0)?;
    let wander = number("--wander", 0)? as f64 / 1000.0;
    let flush_at = number("--flush-at", u64::MAX)?;
    let header_at: Vec<u64> = args
        .iter()
        .position(|a| a == "--header-at")
        .and_then(|i| args.get(i + 1))
        .map(|list| list.split(',').filter_map(|frame| frame.parse().ok()).collect())
        .unwrap_or_default();
    let paced = has("--paced");
    let mut pacer = gfn_starfish::pacing::Pacer::new(fps);
    let live = has("--live");
    let delay = Duration::from_millis(number("--delay", 0)?);
    let stall = Duration::from_millis(number("--stall", 0)?);
    let codec = if path.ends_with(".h265") || path.ends_with(".hevc") { VideoCodec::H265 } else { VideoCodec::H264 };

    let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let units = annexb::access_units(codec, &data);
    if units.is_empty() {
        return Err("no access units found".into());
    }
    gfn_starfish::open_event_log(Some(EVENT_LOG));
    let sdl = gfn_sdl::Sdl::init(gfn_sdl::INIT_VIDEO)?;
    let mut window = gfn_sdl::Window::open(&sdl, "gfn-probe", 1920, 1080, true, false)?;
    window.present_transparent();
    println!("plane={:?} codec={codec:?} units={} fps={fps}", gfn_starfish::video_plane(), units.len());

    let (width, height) = match flag(args, "--size") {
        Some(size) => size
            .split_once('x')
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .ok_or("bad --size, expected WxH")?,
        None => (1920, 1080),
    };
    let mut payload = LoadPayload::live(codec, width, height, fps);
    payload.contents_type = match flag(args, "--contents") {
        Some("LIVE") => "LIVE",
        _ => payload.contents_type,
    };
    payload.adaptive = has("--adaptive") || (!has("--no-envelope") && gfn_starfish::needs_envelope(width, height, fps));
    payload.audio_sync = !has("--no-audio-sync");
    payload.low_delay = !has("--no-low-delay");
    payload.pause_at_decode_time = has("--pause-at-decode");
    payload.video_buffer_max = u32::try_from(number("--buffer", payload.video_buffer_max.into())?).map_err(|_| "bad --buffer")?;
    let opened = Instant::now();
    let adaptive = payload.adaptive;
    let open = || StarfishVideo::open(OpenConfig { app_id: app_id.clone(), payload: payload.clone(), display: Rect::FULL_HD });
    let mut player = Some(open()?);
    // As the app does when the size of the picture changes.
    let (mut reopen, mut await_keyframe) = (false, false);
    println!("load+play in {} ms ({width}x{height}, adaptive={adaptive})", opened.elapsed().as_millis());
    std::thread::sleep(delay);
    let _quiet = if has("--quiet-wifi") { gfn_luna::wifi::Quiet::start() } else { None };

    let interval = Duration::from_nanos(1_000_000_000 / u64::from(fps.max(1)));
    let start = Instant::now();
    let (mut fed, mut full_retries, mut errors) = (0u64, 0u64, 0u64);
    let mut first_frame: Option<Duration> = None;
    let (mut displayed, mut dropped) = (0i64, 0i64);
    // How long after its time stamp each reported frame was shown, in ms.
    let mut lags: Vec<i64> = Vec::new();
    for unit in (0..loops).flat_map(|_| units.iter()) {
        let mut due = start + interval * fed as u32;
        // Frames due during the stall are all fed at its end.
        let in_second = Duration::from_nanos((interval.as_nanos() * u128::from(fed) % 1_000_000_000) as u64);
        if in_second < stall {
            due += stall - in_second;
        }
        due += Duration::from_micros(fed * 7_919 % 1_000 * jitter);
        let phase = interval.as_secs_f64() * fed as f64 / 2.0 * std::f64::consts::TAU;
        due += Duration::from_secs_f64(wander * (1.0 - phase.cos()) / 2.0);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let pts = if live {
            let arrival = i64::try_from(opened.elapsed().as_nanos()).unwrap_or(0);
            if paced { pacer.stamp(arrival, 0) } else { arrival }
        } else {
            i64::try_from(interval.as_nanos()).unwrap_or(0) * fed as i64
        };
        if std::mem::take(&mut reopen) {
            let since = Instant::now();
            // The old one has to go first.
            drop(player.take());
            player = Some(open()?);
            println!("{:.1}s reopened in {} ms", start.elapsed().as_secs_f64(), since.elapsed().as_millis());
            await_keyframe = true;
        }
        let keyframe = || gfn_starfish::bitstream::nal_kinds(codec, unit).iter().any(|kind| match codec {
            VideoCodec::H265 => (16..=21).contains(kind),
            _ => *kind == 5,
        });
        if await_keyframe && !keyframe() {
            fed += 1;
            continue;
        }
        await_keyframe = false;
        let Some(video) = player.as_mut() else { break };
        let broken;
        if fed == flush_at {
            println!("{:.1}s flush: {}", start.elapsed().as_secs_f64(), video.flush());
        }
        let mut unit: &[u8] = unit;
        if header_at.contains(&fed) {
            println!("{:.1}s broken unit", start.elapsed().as_secs_f64());
            broken = [&[0, 0, 1, 0, 0], &unit[..]].concat();
            unit = &broken[..];
        }
        loop {
            match video.feed(unit, pts) {
                FeedResult::Accepted => break,
                // A game's frame is lost here.
                FeedResult::BufferFull if live => {
                    full_retries += 1;
                    break;
                }
                FeedResult::BufferFull => {
                    full_retries += 1;
                    std::thread::sleep(Duration::from_millis(1));
                }
                FeedResult::Error => {
                    errors += 1;
                    break;
                }
            }
        }
        fed += 1;
        if fed % u64::from(fps.max(1) * 2) == 0 {
            println!("{:.1}s fed={fed} frame-events={} displayed={displayed} dropped={dropped} full={full_retries}", start.elapsed().as_secs_f64(), video.frames_presented());
        }
        if fed % u64::from((fps / 10).max(1)) == 0 {
            window.present_transparent();
        }
        for event in video.events().try_iter() {
            match event {
                Event::FrameReady { pts } => {
                    if live {
                        lags.push((i64::try_from(opened.elapsed().as_nanos()).unwrap_or(0) - pts) / 1_000_000);
                    }
                    first_frame.get_or_insert_with(|| start.elapsed());
                }
                Event::Resized { width, height } => {
                    println!("{:.1}s picture is {width}x{height}", start.elapsed().as_secs_f64());
                    reopen = !adaptive;
                }
                Event::Other { kind: 47, num, .. } => displayed += num,
                Event::Other { kind: 46, num, .. } => dropped += num,
                Event::Error { code, message } => eprintln!("pipeline error {code}: {message}"),
                _ => {}
            }
        }
    }
    let elapsed = start.elapsed().as_secs_f64();
    if !lags.is_empty() {
        lags.sort_unstable();
        let at = |part: usize| lags[(lags.len() - 1) * part / 100];
        println!("lag ms: min={} median={} p95={} max={}", at(0), at(50), at(95), at(100));
    }
    println!(
        "fed={fed} presented={} feed_fps={:.1} first_frame_ms={} buffer_full_retries={full_retries} feed_errors={errors}",
        player.as_ref().map_or(0, StarfishVideo::frames_presented),
        fed as f64 / elapsed,
        first_frame.map_or("none".into(), |d| d.as_millis().to_string()),
    );
    Ok(())
}
