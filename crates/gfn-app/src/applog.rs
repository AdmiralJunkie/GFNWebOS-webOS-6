//! The app's own log, kept on the TV's storage so a freeze or a crash can still be read after the
//! TV is switched off: `/tmp`, where it used to live, is emptied at every start of the TV.
//!
//! Each start of the app writes `run-0.log` in the data directory's `logs/`; the runs before it
//! move to `run-1.log` and `run-2.log`. A run that grows past [`PART`] goes on in a fresh
//! `run-0.log` and keeps the part before as `run-0.1.log`: a run keeps its last two parts, all of
//! a short session and the end of a long one, where a failure is. So at most [`RUNS`] times two
//! parts are kept. `/tmp/<app id>.log` points to the run being written, as before.
//!
//! The log carries no e-mail addresses or tokens: account details go to the core's own log.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Runs kept, the one being written included.
pub const RUNS: usize = 3;
/// Size at which a run starts its next part; about an hour of a game with the default logging.
pub const PART: u64 = 1_500_000;
const CHECK_EVERY: Duration = Duration::from_secs(20);

pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("logs")
}

fn part(dir: &Path, run: usize, part: usize) -> PathBuf {
    if part == 0 { dir.join(format!("run-{run}.log")) } else { dir.join(format!("run-{run}.{part}.log")) }
}

/// Moves the runs before this one down by one, forgetting the oldest.
pub fn shift_runs(dir: &Path) {
    for run in (0..RUNS).rev() {
        for p in 0..2 {
            let from = part(dir, run, p);
            if run + 1 == RUNS {
                let _ = std::fs::remove_file(&from);
            } else {
                // A run that never needed a second part must not inherit an older run's.
                let _ = std::fs::remove_file(part(dir, run + 1, p));
                let _ = std::fs::rename(&from, part(dir, run + 1, p));
            }
        }
    }
}

/// Starts this run's log in `dir` and returns it; `None` when the storage takes no file.
pub fn start(dir: &Path) -> Option<File> {
    std::fs::create_dir_all(dir).ok()?;
    shift_runs(dir);
    File::options().create(true).append(true).open(part(dir, 0, 0)).ok()
}

/// When the run being written is past [`PART`], keeps it as the run's first part and returns a
/// fresh file to write to.
pub fn next_part_if_full(dir: &Path) -> Option<File> {
    let current = part(dir, 0, 0);
    if std::fs::metadata(&current).ok()?.len() < PART {
        return None;
    }
    std::fs::rename(&current, part(dir, 0, 1)).ok()?;
    File::options().create(true).append(true).open(current).ok()
}

/// Watches the size of this run's log and moves stdout and stderr to a new part when it is full.
pub fn watch(dir: PathBuf, mut redirect: impl FnMut(&File) + Send + 'static) {
    let spawned = std::thread::Builder::new().name("applog".into()).spawn(move || {
        loop {
            std::thread::sleep(CHECK_EVERY);
            if let Some(file) = next_part_if_full(&dir) {
                redirect(&file);
            }
        }
    });
    if let Err(error) = spawned {
        eprintln!("applog: no size watch: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gfn-applog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(path: PathBuf) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    #[test]
    fn keeps_the_last_runs_and_forgets_older_ones() {
        let dir = temp_dir("runs");
        for n in 0..5 {
            let mut file = start(&dir).unwrap();
            write!(file, "run {n}").unwrap();
        }
        assert_eq!(read(part(&dir, 0, 0)).as_deref(), Some("run 4"));
        assert_eq!(read(part(&dir, 1, 0)).as_deref(), Some("run 3"));
        assert_eq!(read(part(&dir, 2, 0)).as_deref(), Some("run 2"));
        assert_eq!(read(part(&dir, 3, 0)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_short_run_does_not_inherit_an_older_runs_first_part() {
        let dir = temp_dir("parts");
        start(&dir).unwrap();
        std::fs::write(part(&dir, 0, 1), "old part").unwrap();
        start(&dir).unwrap(); // the long run is now run-1, with its part
        assert_eq!(read(part(&dir, 1, 1)).as_deref(), Some("old part"));
        start(&dir).unwrap(); // a short run moves down; the long one becomes run-2
        assert_eq!(read(part(&dir, 1, 1)), None);
        assert_eq!(read(part(&dir, 2, 1)).as_deref(), Some("old part"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_full_run_goes_on_in_a_new_part_and_keeps_its_end() {
        let dir = temp_dir("full");
        let mut file = start(&dir).unwrap();
        assert!(next_part_if_full(&dir).is_none());
        file.write_all(&vec![b'a'; PART as usize]).unwrap();
        let mut next = next_part_if_full(&dir).unwrap();
        next.write_all(b"the end").unwrap();
        assert_eq!(std::fs::metadata(part(&dir, 0, 1)).unwrap().len(), PART);
        assert_eq!(read(part(&dir, 0, 0)).as_deref(), Some("the end"));
        // A third part replaces the first: the run keeps its last two.
        next.write_all(&vec![b'b'; PART as usize]).unwrap();
        next_part_if_full(&dir).unwrap();
        assert!(read(part(&dir, 0, 1)).unwrap().starts_with("the end"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
