//! A higher priority for the threads a frame passes through on its way to the screen.
//!
//! The TV's own programs keep its processor busy during a stream (a load of 38 on an OLED48A16LA
//! with four cores), and a frame whose thread has to wait its turn is shown late. Linux may refuse
//! an app this; the stream then goes on as before, and the log says so.

use std::ffi::c_int;

/// By the first 15 characters of their names, all Linux keeps: from the network to the decoder.
const THREADS: [&str; 6] = ["opennow-nvst-rx", "opennow-nvst-vi", "opennow-media-c", "gfn-video", "ndl-pacer", "gfn-audio"];
/// The nice values to try, best first: an app may be allowed only a small step.
const TRY: [c_int; 3] = [-10, -5, -1];

unsafe extern "C" {
    fn setpriority(which: c_int, who: u32, priority: c_int) -> c_int;
}
const PRIO_PROCESS: c_int = 0;

/// Raises the stream's threads and says in the log what came of it. A thread started by one of
/// them later gets its priority too.
pub fn raise() {
    let mut said = Vec::new();
    for (id, name) in threads() {
        if !THREADS.contains(&name.as_str()) {
            continue;
        }
        // On Linux a thread's id names that thread alone.
        let given = TRY.into_iter().find(|&nice| unsafe { setpriority(PRIO_PROCESS, id, nice) } == 0);
        said.push(match given {
            Some(nice) => format!("{name} {nice}"),
            None => format!("{name} refused ({})", std::io::Error::last_os_error()),
        });
    }
    eprintln!("priority: {}", if said.is_empty() { "no threads found".to_owned() } else { said.join(", ") });
}

fn threads() -> Vec<(u32, String)> {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else { return Vec::new() };
    tasks
        .flatten()
        .filter_map(|task| {
            let id = task.file_name().to_str()?.parse().ok()?;
            let name = std::fs::read_to_string(task.path().join("comm")).ok()?;
            Some((id, name.trim_end().to_owned()))
        })
        .collect()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn threads_are_found_by_their_short_names() {
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let (named, ready) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("opennow-nvst-video".into())
            .spawn(move || {
                named.send(()).unwrap();
                let _ = wait.recv();
            })
            .unwrap();
        ready.recv().unwrap();
        let found = threads().into_iter().any(|(_, name)| THREADS.contains(&name.as_str()));
        drop(stop);
        thread.join().unwrap();
        assert!(found);
        assert!(THREADS.iter().all(|name| name.len() <= 15));
    }
}
