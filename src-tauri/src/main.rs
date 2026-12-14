// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    if let Some(code) = afterglow_lib::scr::main() {
        std::process::exit(code);
    }
    afterglow_lib::run()
}
