//! When to ask for a keyframe the stream doesn't need.

use std::time::{Duration, Instant};

/// LG's H.265 decoder on the UM7400 doesn't rebuild every picture exactly, and each picture builds
/// on the one before. GFN sends no keyframes of its own, so after half a minute without one the
/// parts of the picture that stand still fall apart into blocks.
const EVERY: Duration = Duration::from_secs(10);

pub struct Refresh {
    last: Instant,
}

impl Refresh {
    pub fn new(now: Instant) -> Self {
        Self { last: now }
    }

    /// To be called with every frame fed. Whether to ask for a keyframe now.
    pub fn due(&mut self, keyframe: bool, now: Instant) -> bool {
        let due = !keyframe && now.saturating_duration_since(self.last) >= EVERY;
        if keyframe || due {
            self.last = now;
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_when_no_keyframe_has_come_for_a_while() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut refresh = Refresh::new(start);
        assert!(!refresh.due(true, at(0)));
        assert!(!refresh.due(false, at(9)));
        assert!(refresh.due(false, at(10)));
        assert!(!refresh.due(false, at(11)), "asked once, not with every frame");
        assert!(!refresh.due(true, at(12)));
        assert!(!refresh.due(false, at(21)), "counted from the last keyframe");
        assert!(refresh.due(false, at(22)));
    }
}
