//! AfterGlow's wallpapers drawn natively with wgpu, without a webview.
//!
//!   cpu       the CPU renderer's building blocks (no graphics card needed)
//!   gpu       what the renderers share: cells, the glyph atlas, full-screen passes
//!   scenes    the wallpapers, by renderer family
//!   apps      waiting apps, messages and the flash, shared by every wallpaper
//!   offscreen any wallpaper drawn off screen at any size (Settings: stills, previews)
//!   overlay   what sits in a monitor's corners over any wallpaper: the clock, the
//!             hover corners, the now-playing card, OLED care
//!   wall      the windows behind the desktop icons and their thread (wall.rs on
//!             Windows, wall_macos.rs on a Mac: the same API)
//!   edge      the edge light's four looks (what's waiting, along a screen edge)
//!   report    what draws the walls now (graphics card or CPU, and why), for Settings
//!   strips    the edge light's see-through, click-through strip windows (strips.rs
//!             on Windows, strips_macos.rs on a Mac: the same API)
//!   cover     cover mode (the screensaver): the walls above everything until input
//!   mac       (macOS) text by Core Text, the local time for the clocks

pub mod apps;
pub mod cover;
pub mod edge;
pub mod edgejobs;
pub mod report;
#[cfg(windows)]
pub mod strips;
#[cfg(any(windows, target_os = "macos"))]
pub mod petpop;
#[cfg(target_os = "macos")]
#[path = "strips_macos.rs"]
pub mod strips;
pub mod cpu;
pub mod headless;
pub mod motion;
pub mod offscreen;
pub mod noise;
pub mod gpu;
pub mod ink;
pub mod scenes;
pub mod overlay;
pub mod wallcolours;
#[cfg(windows)]
pub mod wall;
#[cfg(target_os = "macos")]
#[path = "wall_macos.rs"]
pub mod wall;
#[cfg(target_os = "macos")]
pub mod mac;
