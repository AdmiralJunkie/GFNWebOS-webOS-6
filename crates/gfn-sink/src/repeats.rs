//! How many of the frames the server sends show nothing new.
//!
//! The server keeps sending about 60 frames a second whatever the game renders: an OLED48A16LA got
//! 58 to 62 fps with the picture nearly still (0.1 Mbps, some 200 bytes a frame) and with a game
//! that counted 40 to 55 fps of its own. So the frame rate the app shows says nothing about the
//! game's. The server doesn't mark a repeated frame, but one has next to nothing to encode, so it
//! is told by its size. That makes this an estimate: on a still screen every frame looks repeated.

/// A frame no bigger than this repeats the last one, whatever the others are like.
const TINY: u32 = 1_000;
/// Otherwise a repeated frame is this many times smaller than the window's larger frames.
const TIMES_SMALLER: u32 = 8;
/// Enough for 5 seconds at 360 fps, should nobody ask for the summary.
const MOST: usize = 2_000;

/// The sizes of the frames since the last [`FrameSizes::take`].
#[derive(Default)]
pub struct FrameSizes(Vec<u32>);

impl FrameSizes {
    pub fn record(&mut self, bytes: usize) {
        if self.0.len() < MOST {
            self.0.push(u32::try_from(bytes).unwrap_or(u32::MAX));
        }
    }

    /// `repeats=74/303 kb=2/140/171` for the log: frames that look repeated, of how many, and the
    /// sizes a tenth, half and nine tenths of them stay under. Starts a new window.
    pub fn take(&mut self) -> String {
        let mut sizes = std::mem::take(&mut self.0);
        sizes.sort_unstable();
        let at = |tenths: usize| sizes.get(sizes.len() * tenths / 10).copied().unwrap_or(0);
        // The larger frames, not the middle one, so a game at half the stream's rate still counts.
        let limit = TINY.max(at(8) / TIMES_SMALLER);
        let repeats = sizes.iter().filter(|&&size| size <= limit).count();
        format!("repeats={repeats}/{} kb={}/{}/{}", sizes.len(), at(1) / 1_000, at(5) / 1_000, at(9) / 1_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(sizes: impl IntoIterator<Item = usize>) -> String {
        let mut window = FrameSizes::default();
        sizes.into_iter().for_each(|size| window.record(size));
        window.take()
    }

    #[test]
    fn a_game_at_45_fps_in_a_60_fps_stream() {
        assert_eq!(summary((0..300).map(|n| if n % 4 == 3 { 3_000 } else { 160_000 + n * 10 })), "repeats=75/300 kb=3/161/162");
    }

    #[test]
    fn a_game_at_30_fps_in_a_60_fps_stream() {
        assert_eq!(summary((0..300).map(|n| if n % 2 == 1 { 5_000 } else { 200_000 })), "repeats=150/300 kb=5/200/200");
    }

    #[test]
    fn ordinary_changes_in_size_are_not_repeats() {
        assert_eq!(summary((0..300).map(|n| 60_000 + (n * 7_919 % 100) * 1_000)), "repeats=0/300 kb=70/110/150");
    }

    #[test]
    fn a_still_screen_is_all_repeats() {
        assert_eq!(summary([210; 300]), "repeats=300/300 kb=0/0/0");
    }

    #[test]
    fn each_summary_starts_over() {
        let mut window = FrameSizes::default();
        window.record(100_000);
        window.take();
        assert_eq!(window.take(), "repeats=0/0 kb=0/0/0");
    }
}
