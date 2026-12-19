//! The TV decoder's own count of the frames it shows, turned into the per-second figures of
//! [`crate::PictureStats`].
#![cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]

use std::time::Instant;

/// A second's worth of [`crate::PictureStats`]. The pipeline reports shown frames in batches,
/// about five a second, so the shown rate is worked out between the first batch and the last:
/// counting whole batches into fixed seconds swung by a batch, up to 24 frames at 120 fps, and
/// could show more frames than arrived.
pub(crate) struct PictureWindow {
    started: Instant,
    pub(crate) counts: crate::PictureStats,
    /// When the first batch came, and the last.
    batches: Option<(Instant, Instant)>,
    /// Frames in the batches after the first.
    shown_after_first: u32,
}

impl PictureWindow {
    pub(crate) fn new(now: Instant) -> Self {
        Self { started: now, counts: crate::PictureStats::default(), batches: None, shown_after_first: 0 }
    }

    pub(crate) fn shown(&mut self, frames: u32, now: Instant) {
        self.counts.shown += frames;
        match &mut self.batches {
            None => self.batches = Some((now, now)),
            Some((_, last)) => {
                *last = now;
                self.shown_after_first += frames;
            }
        }
    }

    /// The stats once a second has gone by, scaled to one second; a fresh window starts then.
    pub(crate) fn publish(&mut self, now: Instant) -> Option<crate::PictureStats> {
        let elapsed = now.duration_since(self.started).as_secs_f64();
        if elapsed < 1.0 {
            return None;
        }
        let per_second = |count: u32, seconds: f64| (f64::from(count) / seconds).round() as u32;
        let shown = match self.batches {
            Some((first, last)) if last > first => per_second(self.shown_after_first, last.duration_since(first).as_secs_f64()),
            _ => per_second(self.counts.shown, elapsed),
        };
        let stats = crate::PictureStats {
            shown,
            dropped: per_second(self.counts.dropped, elapsed),
            late: per_second(self.counts.late, elapsed),
        };
        *self = Self::new(now);
        Some(stats)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_shown_rate_comes_from_between_the_batches() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut window = PictureWindow::new(start);
        // 120 fps in batches of 24 every 200 ms; six batches land in the first second.
        for batch in 0..6 {
            window.shown(24, at(10 + batch * 200));
        }
        window.counts.late += 3;
        assert_eq!(window.publish(at(900)), None);
        let stats = window.publish(at(1_010)).expect("a second went by");
        assert_eq!((stats.shown, stats.late), (120, 3));
        assert_eq!(window.publish(at(1_500)), None);
    }

    #[test]
    fn a_single_batch_is_scaled_to_the_second() {
        let start = Instant::now();
        let mut window = PictureWindow::new(start);
        window.shown(30, start + Duration::from_millis(500));
        let stats = window.publish(start + Duration::from_secs(1)).expect("a second went by");
        assert_eq!(stats.shown, 30);
    }
}
