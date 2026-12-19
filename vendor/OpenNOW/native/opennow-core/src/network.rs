use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use url::Url;

const MAX_REGIONS: usize = 32;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const QUEUE_PROBE_TIMEOUT: Duration = Duration::from_millis(750);
const RESOLVER_WORKERS: usize = 32;
/// gfn-webos: how many regions are measured at once. Measuring all of them together (24 for an
/// NVIDIA account) made their connections queue behind each other on a TV's Wi-Fi, and nearby
/// regions came out slower than distant ones.
const PING_WORKERS: usize = 4;
/// gfn-webos: connections timed per region, after one that finds a working address.
const PING_SAMPLES: usize = 5;

struct ResolveJob {
    host: String,
    port: u16,
    deadline: Instant,
    cancellation: crate::requests::Cancellation,
    result: mpsc::SyncSender<Vec<SocketAddr>>,
}

fn resolver() -> Option<&'static mpsc::SyncSender<ResolveJob>> {
    static RESOLVER: OnceLock<Option<mpsc::SyncSender<ResolveJob>>> = OnceLock::new();
    RESOLVER
        .get_or_init(|| {
            let (sender, receiver) = mpsc::sync_channel::<ResolveJob>(RESOLVER_WORKERS);
            let receiver = Arc::new(Mutex::new(receiver));
            for index in 0..RESOLVER_WORKERS {
                let receiver = receiver.clone();
                thread::Builder::new()
                    .name(format!("queue-dns-{index}"))
                    .spawn(move || {
                        loop {
                            let job = match receiver.lock() {
                                Ok(receiver) => receiver.recv(),
                                Err(_) => return,
                            };
                            let Ok(job) = job else { return };
                            if job.cancellation.cancelled() || Instant::now() >= job.deadline {
                                continue;
                            }
                            let addresses = (job.host.as_str(), job.port)
                                .to_socket_addrs()
                                .map(|addresses| addresses.take(8).collect())
                                .unwrap_or_default();
                            let _ = job.result.try_send(addresses);
                        }
                    })
                    .ok()?;
            }
            Some(sender)
        })
        .as_ref()
}

pub(super) fn resolve_bounded(host: String, port: u16) -> Option<Vec<SocketAddr>> {
    let cancellation = crate::requests::current();
    if cancellation.cancelled() {
        return None;
    }
    let deadline = Instant::now() + QUEUE_PROBE_TIMEOUT;
    let (result, receive) = mpsc::sync_channel(1);
    resolver()?
        .try_send(ResolveJob {
            host,
            port,
            deadline,
            cancellation: cancellation.clone(),
            result,
        })
        .ok()?;
    receive_addresses(&receive, deadline, &cancellation)
}

fn receive_addresses(
    receive: &mpsc::Receiver<Vec<SocketAddr>>,
    deadline: Instant,
    cancellation: &crate::requests::Cancellation,
) -> Option<Vec<SocketAddr>> {
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || cancellation.cancelled() {
            return None;
        }
        match receive.recv_timeout(remaining.min(Duration::from_millis(50))) {
            Ok(addresses) => return Some(addresses),
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

pub(super) fn measure_queue_region(region_url: &str) -> Option<u64> {
    if crate::requests::check().is_err() {
        return None;
    }
    let parsed = Url::parse(region_url).ok()?;
    let addresses = resolve_bounded(
        parsed.host_str()?.to_owned(),
        parsed.port_or_known_default()?,
    )?;
    let _ = bounded_tcp_ping(&addresses);
    let mut samples = Vec::with_capacity(2);
    for attempt in 0..2 {
        if crate::requests::check().is_err() {
            return None;
        }
        if attempt > 0 {
            thread::sleep(Duration::from_millis(50));
        }
        if let Some(sample) = bounded_tcp_ping(&addresses) {
            samples.push(sample);
        }
    }
    (!samples.is_empty()).then(|| samples.iter().sum::<u64>().div_ceil(samples.len() as u64))
}

fn bounded_tcp_ping(addresses: &[SocketAddr]) -> Option<u64> {
    let started = Instant::now();
    for address in addresses {
        let remaining = QUEUE_PROBE_TIMEOUT.saturating_sub(started.elapsed());
        if remaining.is_zero() || crate::requests::check().is_err() {
            return None;
        }
        if TcpStream::connect_timeout(address, remaining).is_ok() {
            return Some(started.elapsed().as_millis() as u64);
        }
    }
    None
}

pub fn ping_regions(params: &Value) -> Result<Value, String> {
    let cancellation = crate::requests::current();
    cancellation.check().map_err(|error| error.message)?;
    let regions = params["regions"]
        .as_array()
        .ok_or_else(|| "network.regions.ping requires a regions array".to_owned())?;
    if regions.len() > MAX_REGIONS {
        return Err(format!(
            "At most {MAX_REGIONS} regions can be measured at once"
        ));
    }
    let inputs = regions
        .iter()
        .map(|region| region["url"].as_str().unwrap_or_default().to_owned())
        .collect::<Vec<_>>();
    let results = Arc::new(Mutex::new(vec![Value::Null; inputs.len()]));
    let next = Arc::new(Mutex::new(0_usize));
    let inputs = Arc::new(inputs);
    thread::scope(|scope| {
        for _ in 0..PING_WORKERS.min(inputs.len()) {
            let output = Arc::clone(&results);
            let next = Arc::clone(&next);
            let inputs = Arc::clone(&inputs);
            let cancellation = cancellation.clone();
            scope.spawn(move || loop {
                let index = {
                    let mut next = next.lock().expect("region ping queue poisoned");
                    let index = *next;
                    *next += 1;
                    index
                };
                let Some(region_url) = inputs.get(index) else { break };
                let result = crate::requests::scope(cancellation.clone(), || measure_region(region_url));
                output.lock().expect("region ping output poisoned")[index] = result;
            });
        }
    });
    cancellation.check().map_err(|error| error.message)?;
    let results = Arc::try_unwrap(results)
        .map_err(|_| "Region measurement workers did not finish".to_owned())?
        .into_inner()
        .map_err(|_| "Region measurement output was poisoned".to_owned())?;
    Ok(json!({"results":results}))
}

fn measure_region(region_url: &str) -> Value {
    if crate::requests::check().is_err() {
        return Value::Null;
    }
    let endpoint = match region_endpoint(region_url) {
        Ok(endpoint) => endpoint,
        Err(error) => return json!({"url":region_url,"pingMs":null,"error":error}),
    };
    // gfn-webos: the first connection finds an address that answers (and warms the route); the
    // samples then time only that one, so an unreachable address listed first is not counted.
    let Some(address) = endpoint.iter().copied().find(|address| tcp_ping(&[*address]).is_some()) else {
        return json!({"url":region_url,"pingMs":null,"error":"All TCP measurements failed"});
    };
    let mut samples = Vec::with_capacity(PING_SAMPLES);
    for attempt in 0..PING_SAMPLES {
        if crate::requests::check().is_err() {
            return Value::Null;
        }
        if attempt > 0 {
            thread::sleep(Duration::from_millis(50));
        }
        if let Some(sample) = tcp_ping(&[address]) {
            samples.push(sample);
        }
    }
    // gfn-webos: the quickest connection, not the average. Waiting on a busy network only ever adds
    // time, so the lowest sample is the one nearest the route's own delay; an average let one slow
    // connection put a near region behind a far one.
    let Some(best) = samples.iter().copied().min() else {
        return json!({"url":region_url,"pingMs":null,"error":"All TCP measurements failed"});
    };
    let host = Url::parse(region_url).ok().and_then(|url| url.host_str().map(ToOwned::to_owned));
    json!({"url":region_url,"host":host,"pingMs":u64::try_from(best).unwrap_or(u64::MAX),"samples":samples.len()})
}

fn region_endpoint(region_url: &str) -> Result<Vec<SocketAddr>, String> {
    let parsed = Url::parse(region_url).map_err(|_| "Invalid region URL".to_owned())?;
    if !matches!(parsed.scheme(), "https" | "http") {
        return Err("Unsupported region URL scheme".to_owned());
    }
    let host = parsed
        .host_str()
        .filter(|host| !host.is_empty())
        .ok_or_else(|| "Region URL has no host".to_owned())?;
    let port = parsed
        .port_or_known_default()
        .ok_or_else(|| "Region URL has no TCP port".to_owned())?;
    let addresses = (host, port)
        .to_socket_addrs()
        .map_err(|_| "Region host could not be resolved".to_owned())?
        .collect::<Vec<_>>();
    if addresses.is_empty() {
        return Err("Region host has no routable address".to_owned());
    }
    Ok(addresses)
}

fn tcp_ping(addresses: &[SocketAddr]) -> Option<u128> {
    let started = Instant::now();
    for address in addresses {
        if crate::requests::check().is_err() {
            return None;
        }
        if TcpStream::connect_timeout(address, CONNECT_TIMEOUT).is_ok() {
            return Some(started.elapsed().as_millis());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn queue_tcp_measurement_warms_up_then_takes_two_samples_without_http() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = thread::spawn(move || {
            use std::io::Read;
            for _ in 0..3 {
                let (mut connection, _) = listener.accept().unwrap();
                connection
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                assert_eq!(connection.read(&mut [0]).unwrap(), 0);
            }
        });
        assert!(measure_queue_region(&format!("http://127.0.0.1:{port}")).is_some());
        worker.join().unwrap();
    }

    #[test]
    fn stalled_resolution_obeys_deadline_and_cancellation() {
        let (_sender, receive) = mpsc::sync_channel(1);
        let cancellation = crate::requests::Cancellation::default();
        let started = Instant::now();
        assert!(
            receive_addresses(&receive, started + Duration::from_millis(20), &cancellation)
                .is_none()
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        let requests = Arc::new(crate::requests::Requests::default());
        let permit = requests.admit("dns", "queue.servers.list").unwrap();
        requests.cancel("dns");
        assert!(
            receive_addresses(
                &receive,
                Instant::now() + Duration::from_secs(60),
                &permit.token
            )
            .is_none()
        );
        crate::requests::scope(permit.token.clone(), || {
            assert!(resolve_bounded("unresolvable.invalid".into(), 443).is_none());
        });
    }

    #[test]
    fn cancelled_region_measurement_does_not_start_network_work() {
        let requests = Arc::new(crate::requests::Requests::default());
        let permit = requests.admit("ping", "network.regions.ping").unwrap();
        requests.cancel("ping");
        crate::requests::scope(permit.token.clone(), || {
            assert_eq!(
                ping_regions(&json!({"regions":[]})).unwrap_err(),
                "Request cancelled"
            );
            assert_eq!(measure_region("https://unresolvable.invalid"), Value::Null);
        });
    }

    #[test]
    fn region_ping_rejects_invalid_and_unbounded_input() {
        let invalid = ping_regions(&json!({"regions":[{"url":"file:///tmp/nope"}]}))
            .expect("invalid regions return per-item results");
        assert_eq!(invalid["results"][0]["pingMs"], Value::Null);
        assert_eq!(
            invalid["results"][0]["error"],
            "Unsupported region URL scheme"
        );

        let regions = (0..=MAX_REGIONS)
            .map(|_| json!({"url":"https://example.invalid"}))
            .collect::<Vec<_>>();
        assert!(ping_regions(&json!({"regions":regions})).is_err());
    }

    #[test]
    fn every_region_is_measured_a_few_at_a_time_and_keeps_its_quickest_sample() {
        // More regions than workers: each still gets its own result, in its own place.
        let listeners = (0..PING_WORKERS + 2)
            .map(|_| TcpListener::bind(("127.0.0.1", 0)).expect("ephemeral port"))
            .collect::<Vec<_>>();
        let regions = listeners
            .iter()
            .map(|listener| json!({"url":format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port())}))
            .collect::<Vec<_>>();
        let result = ping_regions(&json!({"regions":regions})).expect("local regions measure");
        for (index, region) in regions.iter().enumerate() {
            let measured = &result["results"][index];
            assert_eq!(measured["url"], region["url"]);
            assert_eq!(measured["host"], "127.0.0.1");
            assert_eq!(measured["samples"], PING_SAMPLES);
            assert!(measured["pingMs"].as_u64().is_some_and(|ms| ms < 1000), "{measured}");
        }
    }

    #[test]
    fn offline_region_is_a_scoped_result_instead_of_a_request_failure() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("ephemeral port");
        let port = listener.local_addr().expect("listener address").port();
        drop(listener);

        let result = ping_regions(&json!({
            "regions":[{"url":format!("http://127.0.0.1:{port}")}]
        }))
        .expect("offline measurements remain serializable");
        assert_eq!(result["results"][0]["pingMs"], Value::Null);
        assert_eq!(result["results"][0]["error"], "All TCP measurements failed");
    }
}
