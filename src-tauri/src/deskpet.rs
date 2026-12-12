// DeskPet: a small ASCII pet in a corner of the desktop that mirrors job
// state (docs/deskpet.md; drawn by native/src/overlay/pet.rs). It is one of
// the things a corner holds (Settings → corners, hover.rs set_corner): off
// until it's put in one. The pet only ever sees job names, states and
// counts, never content.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

use crate::host::Host;
use crate::settings;

pub const PETS: &[&str] = &["cat", "duck", "blob", "robot", "aftey"];
pub const SHOWS: &[&str] = &["always", "hover"];
pub const CORNERS: &[&str] = &["bottom-right", "bottom-left", "top-right", "top-left"];

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Prefs {
    pub on: bool,
    /// The main pet: one of PETS. Extra jobs bring guest pets.
    pub pet: String,
    /// Which corner the party sits in: one of CORNERS
    pub corner: String,
    /// always there, or hover: only while the cursor is in its corner (one of SHOWS)
    pub show: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { on: false, pet: "cat".into(), corner: "bottom-right".into(), show: "always".into() }
    }
}

impl Prefs {
    pub fn tidy(mut self) -> Self {
        if !PETS.contains(&self.pet.as_str()) {
            self.pet = "cat".into();
        }
        if !CORNERS.contains(&self.corner.as_str()) {
            self.corner = "bottom-right".into();
        }
        if !SHOWS.contains(&self.show.as_str()) {
            self.show = "always".into();
        }
        self
    }
}

/// A corner for the pet that holds nothing else (`taken`: hover.rs layout):
/// the one asked for when it's free, else the same corner on the other side
/// of the screen, else any free one. None when every corner is taken.
pub fn free_corner(taken: &BTreeMap<String, String>, wanted: &str) -> Option<String> {
    let free = |corner: &str| taken.get(corner).is_none_or(|thing| thing.is_empty());
    let across = if wanted.ends_with("-right") { wanted.replace("-right", "-left") } else { wanted.replace("-left", "-right") };
    [wanted, across.as_str()].into_iter().chain(CORNERS.iter().copied()).find(|c| free(c)).map(str::to_string)
}

/// The pet never shares a corner with the clock, the now-playing card or a
/// hover corner (it would be drawn on top of them). The corners page keeps
/// them apart by itself (hover.rs set_corner swaps); this is for the other
/// ways in (a settings file edited by hand, set_clock, set_now_playing):
/// when something else holds its corner the pet moves to a free one, and
/// with none free it is switched off. True when the pet changed.
pub fn keep_clear(s: &mut settings::Settings) -> bool {
    if !s.deskpet.on {
        return false;
    }
    // what the corners hold besides the pet itself
    let mut taken = crate::hover::layout(s);
    taken.retain(|_, thing| thing != "pet");
    match free_corner(&taken, &s.deskpet.corner) {
        Some(corner) if corner == s.deskpet.corner => false,
        Some(corner) => {
            s.deskpet.corner = corner;
            true
        }
        None => {
            s.deskpet.on = false;
            true
        }
    }
}

/// Tell the walls the pet's settings (nativewall.rs passes it to the overlay)
pub fn emit(app: &AppHandle) {
    let prefs = app.state::<Host>().settings.lock().unwrap().deskpet.clone();
    crate::nativewall::event("deskpet", serde_json::to_value(prefs).unwrap_or_default());
}

/// Save DeskPet's options (Settings → corners: which pet, when it shows).
/// Whether it's on and where it sits are the corners' (hover.rs
/// set_corner), so those two are kept as saved. Returns what was saved.
#[tauri::command]
pub fn set_deskpet(app: AppHandle, deskpet: Prefs) -> Prefs {
    let snapshot = {
        let host = app.state::<Host>();
        let mut s = host.settings.lock().unwrap();
        s.deskpet = Prefs { on: s.deskpet.on, corner: s.deskpet.corner.clone(), ..deskpet }.tidy();
        s.clone()
    };
    settings::save(&app, &snapshot);
    emit(&app);
    snapshot.deskpet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_in_older_settings_and_tidied() {
        let s: settings::Settings = serde_json::from_str("{}").unwrap();
        assert!(!s.deskpet.on && s.deskpet.pet == "cat");
        assert_eq!(s.deskpet.show, "always");
        let p = Prefs { on: true, pet: "dragon".into(), corner: "middle".into(), show: "sometimes".into() }.tidy();
        assert_eq!((p.pet.as_str(), p.corner.as_str(), p.show.as_str()), ("cat", "bottom-right", "always"));
        let p = Prefs { on: true, pet: "aftey".into(), corner: "top-left".into(), show: "hover".into() }.tidy();
        assert_eq!((p.pet.as_str(), p.corner.as_str(), p.show.as_str()), ("aftey", "top-left", "hover"));
    }

    fn with_pet(corner: &str) -> settings::Settings {
        let mut s = settings::Settings::default();
        s.deskpet = Prefs { on: true, pet: "cat".into(), corner: corner.into(), show: "always".into() };
        s.clock.on = false;
        s.now_playing.on = false;
        s.hover.corners.clear();
        s
    }

    #[test]
    fn the_pet_never_shares_a_corner() {
        // nothing else there: it stays
        let mut s = with_pet("bottom-right");
        assert!(!keep_clear(&mut s));
        assert_eq!(s.deskpet.corner, "bottom-right");
        // the now-playing card is in its corner: across to the other side
        s.now_playing.on = true;
        s.now_playing.corner = "bottom-right".into();
        assert!(keep_clear(&mut s));
        assert_eq!(s.deskpet.corner, "bottom-left");
        // a hover corner there too, and the clock top left: the one corner left
        s.hover.corners.insert("bottom-left".into(), "list".into());
        s.clock.on = true;
        s.clock.corner = "top-left".into();
        assert!(keep_clear(&mut s));
        assert_eq!(s.deskpet.corner, "top-right");
        assert!(!keep_clear(&mut s));
        // every corner taken: the pet is off, and stays where it was
        s.hover.corners.insert("top-right".into(), "quiet".into());
        assert!(keep_clear(&mut s));
        assert!(!s.deskpet.on);
        // a pet that is off is left alone, wherever it is
        let mut off = with_pet("top-right");
        off.deskpet.on = false;
        off.clock.on = true;
        off.clock.corner = "top-right".into();
        assert!(!keep_clear(&mut off));
        assert_eq!(off.deskpet.corner, "top-right");
    }

    #[test]
    fn a_free_corner_is_the_wanted_one_then_across_then_any() {
        let mut taken = BTreeMap::new();
        assert_eq!(free_corner(&taken, "top-left").as_deref(), Some("top-left"));
        taken.insert("top-left".to_string(), "clock".to_string());
        assert_eq!(free_corner(&taken, "top-left").as_deref(), Some("top-right"));
        taken.insert("top-right".to_string(), "playing".to_string());
        assert_eq!(free_corner(&taken, "top-left").as_deref(), Some("bottom-right"));
        // an emptied hover corner holds nothing
        taken.insert("bottom-right".to_string(), String::new());
        assert_eq!(free_corner(&taken, "bottom-right").as_deref(), Some("bottom-right"));
    }
}
