//! A report for the developer: the app's last runs, the TV, its network and decoder, and the
//! settings, without e-mail addresses, keys, device addresses or the network's name.
//!
//! A phone on the same network downloads it: while the Diagnostics window is open, a small web
//! server answers at an address with a random key, which the window shows as a QR code. It
//! answers nothing else, stops when the window closes or after [`OPEN_FOR`], and never runs
//! during a game.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, UdpSocket};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::TV;

/// The server stops by itself after this long.
pub const OPEN_FOR: Duration = Duration::from_secs(15 * 60);
/// How often the server looks for a stop while it waits for a phone.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// The port asked for first, short to type; any free one if it is taken.
const PORT: u16 = 8080;
/// A request for anything but the report waits this long, so keys can't be tried quickly.
const WRONG_WAIT: Duration = Duration::from_millis(500);
const DECODER_CONFIG: &str = "/etc/umediaserver/device_codec_capability_config.json";

/// What the report says about the app, beyond what it reads itself.
pub struct Facts {
    pub version: String,
    pub settings: Value,
    /// The membership and what it includes, as the service named them.
    pub plan: Option<String>,
    /// The sign-in provider, a service name such as "NVIDIA" or "Digevo".
    pub provider: String,
}

/// The whole report, scrubbed.
pub fn report(facts: &Facts, data_dir: &Path) -> String {
    let mut out = String::new();
    let mut section = |title: &str, body: &str| {
        out.push_str(&format!("===== {title} =====\n{}\n\n", body.trim_end()));
    };
    section(
        "GFNwebOS",
        &format!(
            "version: {}\nprovider: {}\nplan: {}\nsettings: {}",
            facts.version,
            facts.provider,
            facts.plan.as_deref().unwrap_or("unknown"),
            facts.settings
        ),
    );
    section("TV", &tv());
    section("Network", &network());
    section("Controllers", &controllers());
    section("Decoder", &std::fs::read_to_string(DECODER_CONFIG).unwrap_or_else(|e| format!("{DECODER_CONFIG}: {e}")));
    let logs = crate::applog::dir(data_dir);
    // Oldest first, so the report reads in order and ends with this run.
    for run in (0..crate::applog::RUNS).rev() {
        for part in [1, 0] {
            let name = if part == 0 { format!("run-{run}.log") } else { format!("run-{run}.{part}.log") };
            if let Ok(bytes) = std::fs::read(logs.join(&name)) {
                let when = if run == 0 { "this run" } else if run == 1 { "the run before" } else { "two runs before" };
                section(&format!("{name} ({when})"), &String::from_utf8_lossy(&bytes));
            }
        }
    }
    scrub(&out)
}

fn tv() -> String {
    let mut lines = Vec::new();
    if TV {
        let keys = json!({"keys": ["modelName", "sdkVersion", "boardType", "firmwareVersion"]});
        match gfn_luna::request("luna://com.webos.service.tv.systemproperty/getSystemInfo", &keys, Duration::from_secs(3)) {
            Ok(info) => {
                for key in ["modelName", "sdkVersion", "boardType", "firmwareVersion"] {
                    lines.push(format!("{key}: {}", info[key].as_str().unwrap_or("?")));
                }
            }
            Err(error) => lines.push(format!("system info: {error}")),
        }
    }
    let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
    lines.push(format!("kernel: {}", read("/proc/version").trim()));
    lines.push(format!("uptime: {}", read("/proc/uptime").split_whitespace().next().unwrap_or("?")));
    lines.push(format!("load: {}", read("/proc/loadavg").trim()));
    lines.extend(read("/proc/meminfo").lines().take(3).map(str::to_owned));
    lines.push(format!("cpus: {}", std::thread::available_parallelism().map_or(0, usize::from)));
    lines.join("\n")
}

fn network() -> String {
    let mut lines = vec![format!("address: {}", local_address().map_or_else(|| "none".to_owned(), |a| a.to_string()))];
    if TV {
        // Only how the TV is linked: the network's name stays out.
        match gfn_luna::request("luna://com.palm.wifi/getstatus", &json!({}), Duration::from_secs(3)) {
            Ok(status) => {
                let info = &status["networkInfo"];
                lines.push(format!("wifi: {}", status["status"].as_str().unwrap_or("?")));
                for key in ["connectState", "signalBars", "signalLevel"] {
                    lines.push(format!("{key}: {}", info[key]));
                }
            }
            Err(error) => lines.push(format!("wifi: {error}")),
        }
    }
    for line in std::fs::read_to_string("/proc/net/wireless").unwrap_or_default().lines().skip(2) {
        lines.push(format!("wireless: {}", line.trim()));
    }
    lines.join("\n")
}

/// Names, USB ids and what each input device declares (the `B:` lines: its keys, buttons and
/// axes); no device addresses (the `P:` and `U:` lines are left out).
fn controllers() -> String {
    let devices = std::fs::read_to_string("/proc/bus/input/devices").unwrap_or_default();
    devices
        .lines()
        .filter(|line| ["I:", "N:", "H:", "B:"].iter().any(|prefix| line.starts_with(prefix)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Takes out e-mail addresses, device addresses and anything that looks like a key or token.
pub fn scrub(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("ssid") || lower.contains("password") || lower.contains("authorization") {
            out.push_str("<line removed>");
            continue;
        }
        // Words here are runs of the characters addresses and keys are written with.
        let mut run = String::new();
        for c in line.chars() {
            if c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | ':' | '+' | '/' | '-') {
                run.push(c);
            } else {
                out.push_str(&scrub_word(&std::mem::take(&mut run)));
                out.push(c);
            }
        }
        out.push_str(&scrub_word(&run));
    }
    out
}

fn scrub_word(word: &str) -> String {
    let word_trimmed = word.trim_end_matches(['.', ':', '-']);
    let tail = &word[word_trimmed.len()..];
    let replacement = if is_email(word_trimmed) {
        "<e-mail>"
    } else if is_device_address(word_trimmed) {
        "<address>"
    } else if looks_like_key(word_trimmed) {
        "<key>"
    } else {
        return word.to_owned();
    };
    format!("{replacement}{tail}")
}

fn is_email(word: &str) -> bool {
    let Some((user, domain)) = word.rsplit_once('@') else { return false };
    let user = user.rsplit(['=', ':', '"', '\'']).next().unwrap_or(user);
    !user.is_empty() && domain.contains('.') && !domain.starts_with('.') && !domain.ends_with('.')
}

/// Six pairs of hex digits, as Bluetooth and Wi-Fi addresses are written.
fn is_device_address(word: &str) -> bool {
    word.split(['=', ' ']).any(|part| {
        let pairs: Vec<&str> = part.split(':').collect();
        pairs.len() == 6 && pairs.iter().all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
    })
}

/// A long run of letters and digits mixed, as keys, tokens and session ids are.
fn looks_like_key(word: &str) -> bool {
    word.split(['=', ':', '"', ',']).any(|part| {
        let run = part.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        run.len() >= 32
            && run.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/'))
            && run.chars().any(|c| c.is_ascii_digit())
            && run.chars().any(|c| c.is_ascii_alphabetic())
    })
}

/// The TV's address on its network: the one it would use to reach the internet. Nothing is sent.
pub fn local_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    Some(socket.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
}

/// Hands out one report while it lives.
pub struct Server {
    pub url: String,
    stop: Arc<AtomicBool>,
    downloads: Arc<AtomicUsize>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(report: String, name: String) -> Result<Self, String> {
        let address = local_address().ok_or("The TV isn't connected to a network.")?;
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
            .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))
            .map_err(|e| format!("web server: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| format!("web server: {e}"))?;
        let port = listener.local_addr().map_err(|e| format!("web server: {e}"))?.port();
        // Short enough to type from the screen; the file's name comes with the download.
        let path = format!("/{}", key());
        let url = format!("http://{address}:{port}{path}");
        let stop = Arc::new(AtomicBool::new(false));
        let downloads = Arc::new(AtomicUsize::new(0));
        let thread = std::thread::Builder::new()
            .name("gfn-report".into())
            .spawn({
                let (stop, downloads) = (Arc::clone(&stop), Arc::clone(&downloads));
                let body = report.into_bytes();
                move || serve(&listener, &path, &name, &body, &stop, &downloads)
            })
            .map_err(|e| format!("web server: {e}"))?;
        println!("diagnostics: report ready on port {port}");
        Ok(Self { url, stop, downloads, thread: Some(thread) })
    }

    /// How many times a phone has downloaded the report.
    pub fn downloads(&self) -> usize {
        self.downloads.load(Ordering::Relaxed)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        println!("diagnostics: web server stopped");
    }
}

fn serve(listener: &TcpListener, path: &str, name: &str, body: &[u8], stop: &AtomicBool, downloads: &AtomicUsize) {
    let started = Instant::now();
    while !stop.load(Ordering::Relaxed) && started.elapsed() < OPEN_FOR {
        match listener.accept() {
            Ok((stream, _)) => {
                if answer(stream, path, name, body) {
                    downloads.fetch_add(1, Ordering::Relaxed);
                } else {
                    std::thread::sleep(WRONG_WAIT);
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(LOOK_EVERY),
            Err(error) => {
                eprintln!("diagnostics: {error}");
                std::thread::sleep(LOOK_EVERY);
            }
        }
    }
}

/// Answers one request; true when it was for the report.
fn answer(mut stream: TcpStream, path: &str, name: &str, body: &[u8]) -> bool {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    while !request.windows(4).any(|w| w == b"\r\n\r\n") && request.len() < 8192 {
        match stream.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(n) => request.extend_from_slice(&buffer[..n]),
        }
    }
    let first = String::from_utf8_lossy(&request).lines().next().unwrap_or("").to_owned();
    let wanted = first.split(' ').nth(1).unwrap_or("");
    let ok = first.starts_with("GET ") && wanted == path;
    let head = if ok {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Disposition: attachment; filename=\"{name}\"\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            body.len()
        )
    } else {
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned()
    };
    let sent = stream.write_all(head.as_bytes()).and_then(|()| if ok { stream.write_all(body) } else { Ok(()) });
    ok && sent.is_ok()
}

/// Letters and digits that can't be mistaken for one another on a TV.
const KEY_LETTERS: &[u8] = b"23456789abcdefghjkmnpqrstuvwxyz";
const KEY_LENGTH: usize = 8;

/// A short random key, from the operating system's random source: about 40 bits, past guessing in
/// the minutes the server is open, more so as each wrong guess waits ([`WRONG_WAIT`]).
fn key() -> String {
    let mut bytes = [0u8; KEY_LENGTH];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes));
    if read.is_err() {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u128(Instant::now().elapsed().as_nanos());
        bytes = hasher.finish().to_le_bytes();
    }
    bytes.iter().map(|b| KEY_LETTERS[usize::from(*b) % KEY_LETTERS.len()] as char).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrubbing_takes_out_people_devices_and_keys() {
        let text = "user=ana.perez@example.com signed in\npad 41:42:43:44:45:46 connected\ntoken=eyJhbGciOiJIUzI1NiJ9abc123def456ghi789jkl012\nSSID: Casa\nstats: ping=14.1ms fps=120.0 display-lag=41ms";
        let clean = scrub(text);
        assert!(!clean.contains("ana.perez"));
        assert!(clean.contains("user=<e-mail> signed in"));
        assert!(clean.contains("pad <address> connected"));
        assert!(!clean.contains("eyJhbGci"));
        assert!(!clean.contains("Casa"));
        assert!(clean.ends_with("stats: ping=14.1ms fps=120.0 display-lag=41ms"));
    }

    #[test]
    fn the_server_gives_the_report_only_at_its_address() {
        let Ok(server) = Server::start("hello report".into(), "report.txt".into()) else { return }; // no network here
        let url = server.url.trim_start_matches("http://");
        let (host, path) = url.split_once('/').unwrap();
        let port = host.rsplit_once(':').unwrap().1;
        let get = |path: &str| {
            let mut stream = TcpStream::connect(("127.0.0.1", port.parse::<u16>().unwrap())).unwrap();
            stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: tv\r\n\r\n").as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        };
        assert!(get("/").starts_with("HTTP/1.1 404"));
        let answer = get(&format!("/{path}"));
        assert!(answer.starts_with("HTTP/1.1 200"));
        assert!(answer.ends_with("hello report"));
        assert_eq!(server.downloads(), 1);
    }
}
