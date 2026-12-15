//! Even timestamps for frames that arrive unevenly.
//!
//! The TV works out the frame rate from the timestamps. With each frame stamped as it came off the
//! Wi-Fi it kept changing its mind (60, 59.94, 55, 29.97), about once a second on a Realtek TV.
//! Nearly even is not enough: 2 us per frame off is taken for 59.94 fps. So the grid stands still,
//! and jumps when it has to move.

use std::collections::VecDeque;

const MS: i64 = 1_000_000;
/// A frame later than this ends a stall; it and the burst behind it are due at once.
const STALL: i64 = 50 * MS;
/// How far a timestamp may be ahead of its frame, which holds the picture back by as much.
const LEAD: i64 = 2 * MS;
const WINDOW: usize = 64;
/// The grid jumps once every frame of the last [`WINDOW`] is later than this: the server's clock is
/// slower, or it left a frame out.
const LAG: i64 = 4 * MS;

/// Puts frames on a grid of the stream's frame rate that follows the earliest arrivals.
#[derive(Debug)]
pub struct Pacer {
    interval: i64,
    last: Option<i64>,
    /// How late each of the last frames was for its place on the grid.
    late: VecDeque<i64>,
    /// The grid has been put on the earliest arrivals since the last jump.
    aligned: bool,
}

impl Pacer {
    pub fn new(fps: u32) -> Self {
        Self { interval: 1_000_000_000 / i64::from(fps.max(1)), last: None, late: VecDeque::with_capacity(WINDOW), aligned: false }
    }

    /// The timestamp for a frame that arrived at `arrival` (ns), `skipped` frames after the last one.
    pub fn stamp(&mut self, arrival: i64, skipped: u32) -> i64 {
        let Some(last) = self.last else {
            self.last = Some(arrival);
            return arrival;
        };
        let mut pts = last + self.interval * (1 + i64::from(skipped));
        let late = arrival - pts;
        if late > STALL {
            self.late.clear();
            self.aligned = false;
            pts = arrival;
        } else if late < -LEAD {
            self.late.clear();
            self.aligned = false;
            pts = arrival + LEAD;
        } else {
            if self.late.len() == WINDOW {
                self.late.pop_front();
            }
            self.late.push_back(late);
            if self.late.len() == WINDOW {
                let least = self.late.iter().copied().min().unwrap_or(0);
                let shift = if least > LAG || !self.aligned { least } else { 0 };
                self.aligned = true;
                if shift > 0 {
                    pts += shift;
                    self.late.iter_mut().for_each(|late| *late -= shift);
                }
            }
        }
        // Frames of a burst still need timestamps in order.
        pts = pts.max(last + MS);
        self.last = Some(pts);
        pts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: i64 = 16_666_666;

    /// Up to 12 ms of jitter, the same on every run.
    fn jitter(n: i64) -> i64 {
        (n * 7_919 % 13) * MS
    }

    fn intervals(stamps: &[i64]) -> Vec<i64> {
        stamps.windows(2).map(|pair| pair[1] - pair[0]).collect()
    }

    #[test]
    fn jitter_does_not_reach_the_timestamps() {
        let mut pacer = Pacer::new(60);
        let stamps: Vec<i64> = (0..600).map(|n| pacer.stamp(n * FRAME + jitter(n), 0)).collect();
        for interval in &intervals(&stamps)[100..] {
            assert_eq!(*interval, FRAME);
        }
        for (n, pts) in stamps.iter().enumerate().skip(100) {
            let n = n as i64;
            let late = n * FRAME + jitter(n) - pts;
            assert!((-LEAD..=13 * MS).contains(&late), "frame {n}: {late}");
        }
    }

    #[test]
    fn a_stall_adds_no_lasting_delay() {
        let mut pacer = Pacer::new(60);
        (0..100).for_each(|n| { pacer.stamp(n * FRAME, 0); });
        // Twenty frames come together at the end of a stall, then all is normal.
        let end = 120 * FRAME;
        let burst: Vec<i64> = (0..20).map(|n| pacer.stamp(end + n * 100_000, 0)).collect();
        assert!(intervals(&burst).iter().all(|&i| i > 0), "{burst:?}");
        let after: Vec<i64> = (121..400).map(|n| n * FRAME - pacer.stamp(n * FRAME, 0)).collect();
        assert!(after.iter().all(|&late| late >= -20 * MS), "{after:?}");
        assert!(after[30..].iter().all(|late| (-LEAD..=2 * MS).contains(late)), "{after:?}");
    }

    #[test]
    fn lost_frames_leave_a_gap_of_their_length() {
        let mut pacer = Pacer::new(60);
        (0..100).for_each(|n| { pacer.stamp(n * FRAME, 0); });
        assert!((pacer.stamp(104 * FRAME, 4) - 104 * FRAME).abs() < MS);
    }

    #[test]
    fn a_frame_the_server_left_out_is_caught_up() {
        let mut pacer = Pacer::new(60);
        (0..100).for_each(|n| { pacer.stamp(n * FRAME, 0); });
        let late: Vec<i64> = (101..300).map(|n| n * FRAME - pacer.stamp(n * FRAME, 0)).collect();
        assert!(late[0] > 15 * MS && late[100].abs() < 2 * MS, "{} {}", late[0], late[100]);
    }
}
