//! Cover mode: the walls as a screensaver. Instead of behind the desktop
//! icons, the windows sit above everything on every monitor, with the cursor
//! hidden, and the first key, click or (if it counts) mouse move ends them.
//! wall.rs (Windows) and wall_macos.rs make the windows and watch the input;
//! the sums they share are here, so they can be tested without a screen.
//!
//! The walls' thread ends with `WOKEN` as its reason when input ended it
//! (`Status::Ended`), so the app can tell that from a failure.

/// Cover mode's own choices (wall.rs / wall_macos.rs `Options::cover`)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    /// a mouse move ends it too (false: only a key or a click, so a bumped desk doesn't)
    pub move_wakes: bool,
}

/// The reason the walls' thread gives when input ended the cover
pub const WOKEN: &str = "woken";

/// Input in the first moments doesn't count: the key that started it
/// (a shortcut) is still coming up, and a mouse may still be settling
pub const GRACE: f64 = 0.8;

/// A move this far (physical px on Windows, points on a Mac) from where the
/// cursor was once the grace is over ends the cover: less is a bumped desk
pub const MOVE_PX: f64 = 12.0;

/// Does input at `secs` after the cover opened count?
pub fn counts(secs: f64) -> bool {
    secs >= GRACE
}

/// Has the mouse moved far enough from `from` to `to` to end the cover?
pub fn moved_far(from: (f64, f64), to: (f64, f64)) -> bool {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    dx * dx + dy * dy > MOVE_PX * MOVE_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_counts_only_after_the_grace() {
        assert!(!counts(0.0));
        assert!(!counts(GRACE - 0.01));
        assert!(counts(GRACE));
        assert!(counts(600.0));
    }

    #[test]
    fn a_small_move_is_a_bumped_desk() {
        assert!(!moved_far((100.0, 100.0), (100.0, 100.0)));
        assert!(!moved_far((100.0, 100.0), (108.0, 108.0))); // 11.3 px
        assert!(moved_far((100.0, 100.0), (113.0, 100.0)));
        assert!(moved_far((100.0, 100.0), (100.0, 87.0)));
    }
}
