//! Reaction tests (WS10-5): scripted timelines on a simulated clock. Each
//! wallpaper runs the same timeline twice, with and without the reaction; the
//! difference between the two is the reaction, checked for being there, in
//! its colour, in the right place, and fading over its afterglow.
//!
//!   message   WhatsApp green, afterglow 4 s: there after 1 s, less after 4, gone after 13
//!   waiting   Gmail red: lit near the spot the cursor rests on; fades out once seen
//!   flash     there at once, gone 4 s later
//!   echo      a waiting app's light swells at the top of its first echo (echo on vs off)
//!   count     30 waiting: the jellies' wallpapers show more jellies
//!
//! Needs a graphics adapter (AFTERGLOW_GPU=software for the software one);
//! without one it says so and passes. AFTERGLOW_SCENE=name tests one wallpaper (or several: name,name).
//! Run: cargo test --profile pictures --test reactions -- --nocapture

mod common;
use afterglow_native::apps::{Apps, Reaction};
use common::*;

const GREEN: [u8; 3] = [37, 211, 102];
const RED: [u8; 3] = [234, 67, 53];
/// what counts as a change: mean |difference| per channel, 0-255 (the smallest
/// reactions, a dot on a 480 x 270 picture, are about 0.005)
const SEEN: f64 = 0.002;
/// wallpapers without waiting apps
const NO_WAITING: [&str; 2] = ["cloudsea", "paws"];

fn lantern(source: &str, c: [u8; 3]) -> Reaction {
    Reaction::Lanterns(vec![(source.into(), c)])
}

/// The difference when nothing differs yet: some wallpapers are not the same
/// twice (random), which the checks must rise above
fn noise(with: &[u8], without: &[u8]) -> f64 {
    diff(with, without).size
}

#[test]
fn a_message_glows_in_its_colour_and_fades_over_its_afterglow() {
    let Some(h) = device() else { return };
    let mut p = Problems::new(&[
        ("paws", "a lasting change after the message has gone (not looked at yet: the cat's walk?)"),
        ("silicon", "a lasting change after the message has gone (not looked at yet)"),
        ("silicon-dark", "fades slowly and leaves a lasting change (not looked at yet)"),
        ("circuit", "no fading by 8 s and a lasting change (not looked at yet)"),
        ("magnet", "the message moves the whole field (mean change 10 of 255), so the change leans blue, the field's colour"),
        ("dashboard", "by design: a message stays as a faint dotted mark on the charts for ten minutes and in the alert panel's list for an hour (Grafana's annotations, in the approved mock)"),
    ]);
    // before it, then 1, 2, 4, 8 and 13 s after it (gone from the list after 3 afterglows: 12 s)
    let at = [1.95, 3.0, 4.0, 6.0, 10.0, 15.0];
    for scene in scenes_to_test() {
        let with = run(&h, scene, &[(2.0, Reaction::Pulse { source: "whatsapp".into(), colour: GREEN, afterglow: 4.0 })], &at, None);
        let without = run(&h, scene, &[], &at, None);
        let n = noise(&with[0], &without[0]);
        let d: Vec<Diff> = (1..at.len()).map(|i| diff(&with[i], &without[i])).collect();
        let floor = SEEN.max(n * 3.0);
        let top = (0..d.len()).max_by(|a, b| d[*a].size.total_cmp(&d[*b].size)).unwrap();
        let (peak, last) = (d[top], d[d.len() - 1]);
        println!("{:18} message: noise {n:.3}, after 1/2/4/8/13 s {} (top leans {})", scene.name, d.iter().map(|x| format!("{:.3}", x.size)).collect::<Vec<_>>().join(" "), "rgb".as_bytes()[leans(&peak)] as char);
        if peak.size < floor {
            p.add(scene.name, format!("no message to be seen ({:.4}, noise {n:.3})", peak.size));
            continue;
        }
        if leans(&peak) != 1 {
            p.add(scene.name, format!("the message isn't green: at its top it adds r {:.0} g {:.0} b {:.0}", peak.added[0], peak.added[1], peak.added[2]));
        }
        if d[3].size >= peak.size * 0.9 {
            p.add(scene.name, format!("no fading by 8 s: {:.3}, top {:.3}", d[3].size, peak.size));
        }
        if last.size > floor.max(peak.size * 0.1) {
            p.add(scene.name, format!("a lasting change 13 s after it (gone from the list at 12 s): {:.3}, top {:.3}", last.size, peak.size));
        }
    }
    p.check();
}

#[test]
fn a_waiting_app_lights_its_place_and_fades_when_seen() {
    let Some(h) = device() else { return };
    let mut p = Problems::new(&[
        ("currents", "a sixth of the light still there 6 s after it was seen (not looked at yet)"),
        ("magnet", "a waiting app moves the whole field, which keeps changing after it is seen"),
    ]);
    // seen at 5 s: gone 6 s later (some drop petals or fade slowly first)
    let at = [0.95, 4.0, 11.0];
    for scene in scenes_to_test() {
        let with = run(&h, scene, &[(1.0, lantern("gmail", RED)), (5.0, Reaction::Lanterns(Vec::new()))], &at, None);
        let without = run(&h, scene, &[], &at, None);
        let n = noise(&with[0], &without[0]);
        let (lit, gone) = (diff(&with[1], &without[1]), diff(&with[2], &without[2]));
        let floor = SEEN.max(n * 3.0);
        if NO_WAITING.contains(&scene.name) {
            if lit.size > floor {
                p.add(scene.name, format!("has no waiting apps, but one changed the picture ({:.3})", lit.size));
            }
            continue;
        }
        let mut apps = Apps::default();
        apps.on(lantern("gmail", RED), 1.0);
        apps.tidy(4.0);
        let spot = find(&h, scene, &apps, 4.0, (W, H), std::env::var("AFTERGLOW_PROBE_STEP").ok().and_then(|v| v.parse().ok()).unwrap_or(6));
        let far = spot.map(|s| ((lit.at.0 - s.0 as f64).hypot(lit.at.1 - s.1 as f64)) / H as f64);
        println!("{:18} waiting: noise {n:.3}, lit {:.3} (leans {}) centre {:?} spot {spot:?} ({:.2} of the height away), seen +6 s {:.3}", scene.name, lit.size, "rgb".as_bytes()[leans(&lit)] as char, (lit.at.0 as i32, lit.at.1 as i32), far.unwrap_or(-1.0), gone.size);
        if lit.size < floor {
            p.add(scene.name, format!("a waiting app doesn't show ({:.3}, noise {n:.3})", lit.size));
            continue;
        }
        if leans(&lit) != 0 {
            p.add(scene.name, format!("the waiting app isn't red: it adds r {:.0} g {:.0} b {:.0}", lit.added[0], lit.added[1], lit.added[2]));
        }
        if far.is_some_and(|f| f > 0.25) {
            p.add(scene.name, format!("the light's middle is {:.2} of the height from where the cursor marks it seen", far.unwrap()));
        }
        if gone.size > floor.max(lit.size * 0.1) {
            p.add(scene.name, format!("still lit 6 s after it was seen: {:.3} (lit: {:.3})", gone.size, lit.size));
        }
    }
    p.check();
}

#[test]
fn a_flash_shows_at_once_and_is_gone_in_four_seconds() {
    let Some(h) = device() else { return };
    let mut p = Problems::new(&[
        ("jellyfish", "the flash excites the jellies: their pulse stays changed after the light has gone"),
        ("big-jellyfish", "the flash excites the jelly: its pulse stays changed after the light has gone"),
    ]);
    let at = [1.95, 2.1, 6.0];
    for scene in scenes_to_test() {
        let with = run(&h, scene, &[(2.0, Reaction::Flash)], &at, None);
        let without = run(&h, scene, &[], &at, None);
        let n = noise(&with[0], &without[0]);
        let (now, later) = (diff(&with[1], &without[1]), diff(&with[2], &without[2]));
        let floor = SEEN.max(n * 3.0);
        println!("{:18} flash: noise {n:.3}, +0.1 s {:.3} (lighter by {:.2}), +4 s {:.3}", scene.name, now.size, now.light, later.size);
        if now.size < floor {
            p.add(scene.name, format!("no flash to be seen ({:.3}, noise {n:.3})", now.size));
            continue;
        }
        if later.size > floor.max(now.size * 0.1) {
            p.add(scene.name, format!("the flash is still there after 4 s: {:.3} (at once: {:.3})", later.size, now.size));
        }
    }
    p.check();
}

#[test]
fn echo_swells_a_waiting_apps_light() {
    let Some(h) = device() else { return };
    let mut p = Problems::new(&[
    ]);
    // waiting from 1 s: the first echo starts 3 s later and is at its top 0.8 s into it
    let at = [3.5, 4.8];
    for scene in scenes_to_test().into_iter().filter(|s| !NO_WAITING.contains(&s.name)) {
        // On the software adapter (CI) jellyfish now and then draws two equal
        // runs differently; then "before it" is large and the echo is lost in
        // it. Such a pair says nothing, so it is drawn again (at most 3 times).
        let mut tries = 0;
        let (before, top) = loop {
            tries += 1;
            let with = run(&h, scene, &[(0.5, Reaction::Echo(true)), (1.0, lantern("gmail", RED))], &at, None);
            let without = run(&h, scene, &[(1.0, lantern("gmail", RED))], &at, None);
            let (before, top) = (diff(&with[0], &without[0]), diff(&with[1], &without[1]));
            if before.size < SEEN || tries == 3 {
                break (before, top);
            }
            println!("{:18} echo: not repeatable (before it {:.3}), drawn again", scene.name, before.size);
        };
        println!("{:18} echo: before it {:.3}, at its top {:.3} (lighter by {:.3})", scene.name, before.size, top.size, top.light);
        let floor = SEEN.max(before.size * 3.0);
        // magnet opts out, as on the web (magnet.js trackApps echo: false): a waiting app is a charge
        if scene.name == "magnet" {
            if top.size >= floor {
                p.add(scene.name, format!("echoes ({:.3}), but magnet opts out of echo", top.size));
            }
            continue;
        }
        if top.size < floor {
            p.add(scene.name, format!("no change at the top of an echo ({:.3}, lighter by {:.3}; before it {:.3})", top.size, top.light, before.size));
        }
    }
    p.check();
}

#[test]
fn many_waiting_brings_more_jellies() {
    let Some(h) = device() else { return };
    let mut p = Problems::new(&[]);
    for scene in scenes_to_test() {
        let with = run(&h, scene, &[(1.0, Reaction::Count(30))], &[0.95, 8.0], None);
        let without = run(&h, scene, &[], &[0.95, 8.0], None);
        let (n, d) = (noise(&with[0], &without[0]), diff(&with[1], &without[1]));
        let changed = d.size > SEEN.max(n * 3.0);
        println!("{:18} count 30: {} ({:.3}, noise {n:.3})", scene.name, if changed { "changes the picture" } else { "no change" }, d.size);
        // the web: only the jellyfish wallpaper counts (many unread -> more jellies)
        if scene.name == "jellyfish" && !changed {
            p.add(scene.name, "30 waiting brings no more jellies".into());
        }
    }
    p.check();
}
