// AfterGlow: live ASCII wallpapers behind the desktop icons.
//
// Layout (each file says more at the top):
//   host.rs      one wallpaper window per monitor, the cursor and pause loops
//   tray.rs      the tray menu (wallpaper, pause, start at login, settings, quit)
//   settings.rs  the saved choices (settings.json) and the Settings window's commands
//   signals.rs   the signal bus: signals in, reactions out to the wallpapers
//   apps.rs      the apps heard from: allowed or blocked, what each one does
//   jobs.rs      long work that says when it's done or needs you
//   claude.rs    Claude Code as a job, through its hooks
//   edge.rs      what's waiting as light at a screen edge, and the tray icon's colour
//   awake.rs     keep the computer awake, by hand or while chosen apps run
//   hover.rs     hover corners (rest in a corner: quiet, all seen, pause, ...) and quiet
//   shortcuts.rs optional global shortcuts: pause the wallpaper, clear the edge and the pet
//   winstate.rs  where the Settings window was last left
//   calendar.rs  your meetings, for the calendar corner (Google, Outlook)
//   nowplaying.rs  what's playing, for the corner card (cover, title, rest to pause)
//   endpoint.rs  the local endpoint for signals (POST 127.0.0.1:47811/signal)
//   connectors/  watchers that turn other apps' activity into signals
//   extras.rs    wallpaper rotation and saving a still as a PNG
//   previews.rs  Settings' wallpaper cards drawn natively (stills, the one under the cursor live)
//   updates.rs   in-app updates: daily check, the tray line, restart to update
//   platform/    the per-OS part of putting a window behind the desktop icons
//   logfile.rs   the log (afterglow.log in the settings folder) and the alog! macro

#[macro_use]
pub mod logfile;
mod apps;
mod awake;
mod calendar;
mod agents;
mod aider;
mod claude;
mod codex;
mod cursor;
mod gemini;
mod opencode;
mod petpop;
mod commands;
mod deskpet;
mod connectors;
mod edge;
mod endpoint;
mod extras;
mod host;
mod hover;
mod nativewall;
mod jobs;
mod nowplaying;
mod platform;
mod previews;
mod screensaver;
/// AfterGlow.scr: Windows' screensaver (main.rs asks it first)
pub mod scr;
mod settings;
mod shortcuts;
mod syswall;
mod signals;
mod tray;
mod updates;
mod winstate;

/// tauri.conf.json, as built in (AfterGlow.scr reads its identifier too)
pub(crate) fn context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = context();
    logfile::init(env!("CARGO_PKG_VERSION"), &context.config().identifier);
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(tray::app_menu);
    builder
        // A second launch just opens the settings window of the running one,
        // instead of stacking a second set of wallpapers
        // (not at once: this can arrive while the first one is still starting)
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // AfterGlow.scr /c asks for Settings → screensaver
            tray::show_settings_soon(app, &scr::page_asked(&args).unwrap_or_default());
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(shortcuts::plugin())
        .manage(shortcuts::Shortcuts::default())
        .manage(updates::Updates::default())
        .manage(host::Host::default())
        .manage(awake::Keeper::default())
        .manage(signals::Bus::default())
        .manage(edge::Edges::default())
        .manage(hover::Quiet::default())
        .manage(calendar::Calendar::default())
        .manage(jobs::Jobs::default())
        .manage(petpop::Pops::default())
        .manage(nowplaying::NowPlaying::default())
        .manage(connectors::Connectors::default())
        // what the Settings window and the wallpapers call
        .invoke_handler(tauri::generate_handler![
            settings::get_settings,
            screensaver::screensaver_state,
            screensaver::set_screensaver,
            screensaver::start_screensaver,
            screensaver::open_system_saver_settings,
            screensaver::open_power_settings,
            settings::set_wallpaper,
            settings::set_favourite,
            settings::set_fps,
            settings::set_renderer,
            signals::send_signal,
            apps::apps_state,
            apps::set_app,
            apps::add_app,
            apps::set_new_apps,
            apps::finish_apps_setup,
            apps::finish_setup,
            apps::preview_app,
            extras::set_rotation,
            jobs::jobs_state,
            jobs::set_jobs,
            jobs::set_job_tell,
            jobs::forget_job,
            jobs::try_job,
            claude::connect_claude,
            agents::connect_agent,
            petpop::try_petpop,
            edge::set_edge,
            edge::try_edge,
            hover::hover_state,
            hover::hover_action,
            hover::set_hover,
            hover::set_corner,
            calendar::calendar_state,
            hover::set_quiet_now,
            awake::awake_state,
            awake::awake_apps,
            awake::set_awake,
            awake::set_awake_now,
            host::set_paused,
            host::power_state,
            tray::set_pausing,
            tray::autostart_state,
            tray::set_autostart,
            signals::unread_by_app,
            signals::dismiss_lantern,
            signals::activity_log,
            signals::clear_activity,
            connectors::steam::steam_state,
            connectors::steam::set_steam,
            extras::save_still,
            extras::wall_drawing,
            previews::card_still,
            previews::card_live,
            previews::card_frame,
            previews::card_live_stop,
            previews::clock_styles,
            previews::corners_live,
            previews::corners_event,
            previews::corners_state,
            previews::corners_arrange,
            previews::corners_frame,
            previews::saver_still,
            previews::saver_live,
            previews::saver_is,
            previews::saver_frame,
            previews::saver_places,
            previews::wall_live,
            previews::wall_react,
            previews::wall_frame,
            extras::open_stills_folder,
            extras::open_link,
            extras::set_clock,
            nowplaying::now_playing_state,
            nowplaying::set_now_playing,
            deskpet::set_deskpet,
            nowplaying::now_playing_toggle,
            settings::set_theme,
            shortcuts::shortcuts_state,
            shortcuts::set_shortcut,
            shortcuts::shortcuts_listen,
            syswall::set_system_wallpaper,
            settings::set_oled,
            settings::set_echo,
            updates::update_state,
            updates::check_update,
            updates::install_update,
            updates::set_check_updates,
            logfile::open_log,
            connectors::connectors_state,
            connectors::set_connector,
            connectors::accounts::accounts_state,
            connectors::accounts::set_client,
            connectors::accounts::account_sign_in,
            connectors::accounts::account_sign_out,
        ])
        .setup(|app| {
            // No Dock icon on macOS: AfterGlow lives in the menu bar
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            syswall::init(app.handle());
            host::start(app.handle())?;
            tray::build(app.handle())?;
            awake::start(app.handle());
            edge::start(app.handle());
            jobs::start(app.handle());
            #[cfg(target_os = "macos")]
            petpop::start(app.handle());
            endpoint::start(app.handle());
            connectors::start(app.handle());
            extras::start_rotation(app.handle());
            nowplaying::start(app.handle());
            calendar::start(app.handle());
            updates::start(app.handle());
            shortcuts::start(app.handle());
            // Windows' screensaver setting as it should be; then our own timer
            screensaver::sync_windows(app.handle(), false);
            screensaver::start_loop(app.handle());
            tray::repoint_autostart(app.handle());
            // the first start after installing: Settings opens on the setup
            if !tauri::Manager::state::<host::Host>(app).settings.lock().unwrap().setup_done {
                tray::show_settings_on(app.handle(), "welcome");
            } else if let Some(page) = scr::page_asked(&std::env::args().collect::<Vec<_>>()) {
                tray::show_settings_on(app.handle(), &page);
            }
            tray::READY.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })
        .build(context)
        .expect("error while building afterglow")
        .run(|app, event| match event {
            // Windows closing (Settings, or the wallpapers while monitors are
            // rebuilt) never quits AfterGlow; only Quit in the tray does
            // (that one comes with an exit code)
            tauri::RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
            // macOS: opened again while it runs (Applications, Spotlight, the
            // Dock). No second launch comes of that, as on Windows: the one
            // running is told, and opens Settings just the same
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => tray::show_settings_soon(app, ""),
            // Leave the normal desktop wallpaper behind when quitting
            tauri::RunEvent::Exit => {
                crate::alog!("afterglow: exiting");
                winstate::save(app);
                host::stop(app)
            }
            _ => {}
        });
}
