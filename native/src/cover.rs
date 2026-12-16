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

/// When the PC is to lock, input ends the cover but its windows stay up until
/// the lock screen is in front (the desktop never shows between), and go by
/// themselves after this many seconds if nobody closes them
pub const STAY: f64 = 5.0;

/// Are the windows to go, `woken` seconds after input (None: no input yet)?
pub fn goes(woken: Option<f64>, stays: bool) -> bool {
    woken.is_some_and(|secs| !stays || secs >= STAY)
}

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

/// Input that ended the cover must be gone from the screen within this many
/// seconds; if it isn't, the drawing hangs (a graphics driver) and the app is
/// told to give up its windows the hard way (wall.rs `on_stuck`)
pub const STUCK: f64 = 8.0;

/// The second way out (Windows). The hooks that watch the keyboard and mouse
/// can go quiet without a word: Windows drops a hook that answered too slowly,
/// and tells it nothing while an admin's window is in front. Windows always
/// says when the last input was, though, so this looks at that: a far mouse
/// move ends the cover, and so does input that keeps coming without the mouse
/// moving (keys or clicks, five looks with input within three seconds).
#[derive(Default)]
pub struct Tries {
    last: Option<(u32, (i32, i32))>,
    from: Option<(i32, i32)>,
    at: Vec<f64>,
}

impl Tries {
    /// A look, about ten times a second: when Windows had the last input (its
    /// own clock), where the cursor is, seconds since the cover opened.
    /// True: end it.
    pub fn look(&mut self, input: u32, cursor: (i32, i32), secs: f64, move_wakes: bool) -> bool {
        if !counts(secs) {
            return false;
        }
        let from = *self.from.get_or_insert(cursor);
        let Some((before, was)) = self.last.replace((input, cursor)) else { return false };
        if input == before {
            return false;
        }
        if cursor != was {
            return move_wakes && moved_far((from.0 as f64, from.1 as f64), (cursor.0 as f64, cursor.1 as f64));
        }
        self.at.retain(|t| secs - t < 3.0);
        self.at.push(secs);
        self.at.len() >= 5
    }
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
    fn its_windows_always_go_after_input() {
        for stays in [true, false] {
            assert!(!goes(None, stays));
            assert!(goes(Some(STAY), stays));
        }
        assert!(goes(Some(0.0), false));
        assert!(!goes(Some(0.5), true));
        // sooner than the app gives up on a drawing that hangs
        assert!(STAY < STUCK);
    }

    #[test]
    fn a_small_move_is_a_bumped_desk() {
        assert!(!moved_far((100.0, 100.0), (100.0, 100.0)));
        assert!(!moved_far((100.0, 100.0), (108.0, 108.0))); // 11.3 px
        assert!(moved_far((100.0, 100.0), (113.0, 100.0)));
        assert!(moved_far((100.0, 100.0), (100.0, 87.0)));
    }

    #[test]
    fn keys_end_it_even_when_the_hooks_have_gone_quiet() {
        for moves in [true, false] {
            let mut t = Tries::default();
            // the key that started it, still in the grace: nothing
            assert!(!t.look(5, (10, 10), 0.3, moves));
            let ended: Vec<bool> = (0..6).map(|i| t.look(100 + i, (10, 10), 1.0 + i as f64 * 0.2, moves)).collect();
            assert_eq!(ended, [false, false, false, false, false, true]);
        }
    }

    #[test]
    fn a_bump_or_one_stray_input_now_and_then_does_not() {
        let mut t = Tries::default();
        for i in 0..200u32 {
            // no input at all for 10 s, then one every 5 s
            let input = 100 + i / 50;
            assert!(!t.look(input, (10, 10), 1.0 + i as f64 * 0.1, true), "look {i}");
        }
        let mut t = Tries::default();
        for i in 0..50 {
            assert!(!t.look(i, (10 + (i % 3) as i32, 10), 1.0 + i as f64 * 0.1, true), "a trembling mouse, look {i}");
        }
    }

    #[test]
    fn a_far_move_ends_it_only_when_moves_count() {
        for moves in [true, false] {
            let mut t = Tries::default();
            assert!(!t.look(1, (0, 0), 1.0, moves));
            assert!(!t.look(2, (5, 0), 1.1, moves));
            assert_eq!(t.look(3, (40, 0), 1.2, moves), moves);
        }
    }
}
