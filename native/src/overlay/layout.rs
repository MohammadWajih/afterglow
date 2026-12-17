//! Where the corner parts sit and which corner the cursor is in: plain sums
//! shared by the corner clock, the now-playing card and the hover corners, so
//! they can be tested without a graphics card.
//!
//! Cursors and zones are CSS px (physical px / the monitor's scale `d`);
//! places come out in physical px of the monitor's picture.

use super::View;

/// Not a corner: the middle of the screen (the screensaver's clock, and its
/// waiting list under it)
pub const CENTRE: &str = "centre";

/// Every place the screensaver's clock and list can be
pub const SPOTS: [&str; 5] = [CENTRE, "top-left", "top-right", "bottom-left", "bottom-right"];

/// The screensaver's OLED care: how far the clock or the list at `spot` has
/// wandered at `seconds` (whole CSS px). One slow round every half hour, a few
/// tens of px (a stroke is a few px wide: enough that no pixel stays lit for
/// hours, too little and too slow to be seen moving); from a corner only inwards (never off the
/// screen), in the middle both ways. Everything at one place moves together,
/// so the clock and the list under it never meet.
pub fn drift(spot: &str, view: View, seconds: f64) -> (i32, i32) {
    let i = SPOTS.iter().position(|s| *s == spot).unwrap_or(0) as f64;
    let r = view.w.min(view.h * 16.0 / 9.0) as f64;
    let tau = std::f64::consts::TAU;
    let k = i * 1.2;
    let (x, y) = ((tau * seconds / 1800.0 + k).sin(), (tau * seconds / 2520.0 + 2.0 * k).sin());
    let (dx, dy) = if spot == CENTRE {
        (x * 0.02 * r, y * 0.012 * r)
    } else {
        let (right, bottom) = sides(spot);
        ((x + 1.0) * 0.01 * r * if right { -1.0 } else { 1.0 }, (y + 1.0) * 0.006 * r * if bottom { -1.0 } else { 1.0 })
    };
    (dx.round() as i32, dy.round() as i32)
}

/// A corner's name ("top-left", "bottom-right" ...): on the right? at the bottom?
pub fn sides(corner: &str) -> (bool, bool) {
    (corner.ends_with("right"), corner.starts_with("bottom"))
}

/// Whether the cursor is inside the `zone` (width, height in CSS px) in `corner`
pub fn in_zone(view: View, corner: &str, zone: (f32, f32), (x, y): (f32, f32)) -> bool {
    let (right, bottom) = sides(corner);
    let in_x = if right { x >= view.w - zone.0 && x < view.w } else { x >= 0.0 && x < zone.0 };
    let in_y = if bottom { y >= view.h - zone.1 && y < view.h } else { y >= 0.0 && y < zone.1 };
    in_x && in_y
}

/// The top-left (px) of a picture `w` x `h` px in `corner`, `edge` CSS px in
/// from the screen's sides: (side, top, bottom; bottom clears a taskbar)
pub fn place(view: View, corner: &str, w: f32, h: f32, edge: (f32, f32, f32)) -> (f32, f32) {
    let d = view.d;
    if corner == CENTRE {
        // the screensaver's big clock: in the middle, a little above it
        return (((view.w * d - w) / 2.0).round(), ((view.h * d - h) * 0.42).round());
    }
    let (right, bottom) = sides(corner);
    let x = if right { (view.w - edge.0) * d - w } else { edge.0 * d };
    let y = if bottom { (view.h - edge.2) * d - h } else { edge.1 * d };
    (x, y)
}

/// Which corner the cursor is in: `zone` is (width from the side, height from
/// the top, height from the bottom) in CSS px. None between the corners.
pub fn corner_at(view: View, (x, y): (f32, f32), zone: (f32, f32, f32)) -> Option<String> {
    let side = if x >= 0.0 && x < zone.0 {
        "left"
    } else if x >= view.w - zone.0 && x < view.w {
        "right"
    } else {
        return None;
    };
    let edge = if y >= 0.0 && y < zone.1 {
        "top"
    } else if y >= view.h - zone.2 && y < view.h {
        "bottom"
    } else {
        return None;
    };
    Some(format!("{edge}-{side}"))
}

/// The clock (`a`, x y w h px) and the list (`b`) each wander (`da`, `db`,
/// CSS px): how much of it they can do and stay `gap` px apart, from 1 (all
/// of it) down in small steps. Boxes that meet even standing still are the
/// layout's business, not the wander's: 1.
pub fn keep_apart(a: [f32; 4], da: (i32, i32), b: [f32; 4], db: (i32, i32), d: f32, gap: f32) -> f32 {
    let meets = |k: f32| {
        let (ax, ay) = (a[0] + da.0 as f32 * d * k, a[1] + da.1 as f32 * d * k);
        let (bx, by) = (b[0] + db.0 as f32 * d * k, b[1] + db.1 as f32 * d * k);
        ax < bx + b[2] + gap && bx < ax + a[2] + gap && ay < by + b[3] + gap && by < ay + a[3] + gap
    };
    if !meets(1.0) || meets(0.0) {
        return 1.0;
    }
    let mut k = 1.0;
    while k > 0.0 && meets(k) {
        k -= 0.02;
    }
    k.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-left", "bottom-right"];
    /// a 1080p monitor at 100%, a 4K one at 150% (2560 x 1440 CSS px), a portrait one at 200%
    const VIEWS: [View; 3] = [View { w: 1920.0, h: 1080.0, d: 1.0 }, View { w: 2560.0, h: 1440.0, d: 1.5 }, View { w: 1080.0, h: 1920.0, d: 2.0 }];

    #[test]
    fn a_zone_is_its_corner_only() {
        for v in VIEWS {
            for c in CORNERS {
                let (right, bottom) = sides(c);
                // just inside the corner's own edges
                let x = if right { v.w - 1.0 } else { 0.0 };
                let y = if bottom { v.h - 1.0 } else { 0.0 };
                assert!(in_zone(v, c, (220.0, 140.0), (x, y)), "{c} {}x{}", v.w, v.h);
                // the inner edge of the zone
                let xi = if right { v.w - 220.0 } else { 219.9 };
                let yi = if bottom { v.h - 140.0 } else { 139.9 };
                assert!(in_zone(v, c, (220.0, 140.0), (xi, yi)));
                // just past it
                let xo = if right { v.w - 220.1 } else { 220.0 };
                assert!(!in_zone(v, c, (220.0, 140.0), (xo, yi)));
                // off the screen, and the middle
                assert!(!in_zone(v, c, (220.0, 140.0), (if right { v.w } else { -1.0 }, yi)));
                assert!(!in_zone(v, c, (220.0, 140.0), (v.w / 2.0, v.h / 2.0)));
                // every other corner's spot is outside
                for other in CORNERS.iter().filter(|o| **o != c) {
                    let (r2, b2) = sides(other);
                    let p = (if r2 { v.w - 5.0 } else { 5.0 }, if b2 { v.h - 5.0 } else { 5.0 });
                    assert!(!in_zone(v, c, (220.0, 140.0), p), "{other}'s spot is in {c}");
                }
            }
        }
    }

    #[test]
    fn a_picture_sits_in_its_corner_at_the_monitors_scale() {
        let edge = (36.0, 30.0, 72.0);
        for v in VIEWS {
            let (w, h) = (300.0 * v.d, 90.0 * v.d);
            let (pw, ph) = (v.w * v.d, v.h * v.d); // the picture's size in px
            for c in CORNERS {
                let (right, bottom) = sides(c);
                let (x, y) = place(v, c, w, h, edge);
                // inside the picture
                assert!(x >= 0.0 && y >= 0.0 && x + w <= pw && y + h <= ph, "{c} at {x},{y} on {pw}x{ph}");
                // the same CSS px from its sides at every scale
                let gap_x = if right { pw - (x + w) } else { x };
                let gap_y = if bottom { ph - (y + h) } else { y };
                assert!((gap_x / v.d - 36.0).abs() < 1e-3, "{c} side gap {gap_x}");
                assert!((gap_y / v.d - if bottom { 72.0 } else { 30.0 }).abs() < 1e-3, "{c} top/bottom gap {gap_y}");
            }
        }
    }

    #[test]
    fn hover_corners_by_cursor() {
        let zone = (110.0, 90.0, 140.0);
        for v in VIEWS {
            assert_eq!(corner_at(v, (10.0, 10.0), zone).as_deref(), Some("top-left"));
            assert_eq!(corner_at(v, (v.w - 10.0, 10.0), zone).as_deref(), Some("top-right"));
            assert_eq!(corner_at(v, (10.0, v.h - 139.0), zone).as_deref(), Some("bottom-left"));
            assert_eq!(corner_at(v, (v.w - 1.0, v.h - 1.0), zone).as_deref(), Some("bottom-right"));
            // the bottom reaches higher than the top (the taskbar)
            assert_eq!(corner_at(v, (10.0, 95.0), zone), None);
            assert_eq!(corner_at(v, (10.0, v.h - 95.0), zone).as_deref(), Some("bottom-left"));
            // between corners and off the screen
            assert_eq!(corner_at(v, (v.w / 2.0, 10.0), zone), None);
            assert_eq!(corner_at(v, (10.0, v.h / 2.0), zone), None);
            assert_eq!(corner_at(v, (-1.0, 10.0), zone), None);
            assert_eq!(corner_at(v, (v.w, 10.0), zone), None);
        }
    }

    #[test]
    fn oled_care_moves_things_inwards_and_slowly() {
        for v in [View { w: 1920.0, h: 1080.0, d: 1.0 }, View { w: 1080.0, h: 1920.0, d: 2.0 }] {
            let r = v.w.min(v.h * 16.0 / 9.0);
            let mut moved = 0;
            let mut last = drift("top-left", v, 0.0);
            for step in 0..=3600 {
                let s = step as f64;
                for spot in SPOTS {
                    let (x, y) = drift(spot, v, s);
                    assert!((x as f32).abs() <= 0.02 * r + 1.0 && (y as f32).abs() <= 0.012 * r + 1.0);
                    if spot != CENTRE {
                        // only inwards: never off the screen
                        let (right, bottom) = sides(spot);
                        assert!(if right { x <= 0 } else { x >= 0 } && if bottom { y <= 0 } else { y >= 0 }, "{spot} {x} {y}");
                    }
                }
                let now = drift("top-left", v, s);
                // never more than a px a second
                assert!((now.0 - last.0).abs() <= 1 && (now.1 - last.1).abs() <= 1);
                moved += (now != last) as usize;
                last = now;
            }
            assert!(moved > 40, "it moves");
        }
    }

    #[test]
    fn the_clock_and_the_list_never_wander_into_each_other() {
        // a big clock in the middle and the list in the top left, 30 px apart standing still
        let (clock, list) = ([400.0, 200.0, 1200.0, 500.0], [40.0, 40.0, 330.0, 200.0]);
        // apart and wandering apart: all of it
        assert_eq!(keep_apart(clock, (40, 0), list, (0, 0), 1.0, 16.0), 1.0);
        // wandering towards each other: only as far as stays 16 px apart
        let k = keep_apart(clock, (-60, -30), list, (20, 10), 1.0, 16.0);
        assert!(k < 1.0 && k > 0.0);
        let gap = (clock[0] - 60.0 * k) - (list[0] + list[2] + 20.0 * k);
        assert!(gap >= 16.0 && gap < 20.0, "{gap}");
        // already touching standing still: nothing to do here
        assert_eq!(keep_apart(clock, (-10, 0), [380.0, 300.0, 100.0, 50.0], (0, 0), 1.0, 16.0), 1.0);
    }
}
