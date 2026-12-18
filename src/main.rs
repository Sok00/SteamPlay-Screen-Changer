// SPDX-License-Identifier: GPL-3.0-or-later
//
// SteamPlay Screen Changer
// Copyright (C) 2026
//
// This program is free software: you can redistribute it and/or modify it under the
// terms of the GNU General Public License as published by the Free Software
// Foundation, either version 3 of the License, or (at your option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY
// WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A
// PARTICULAR PURPOSE. See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along with this
// program. If not, see <https://www.gnu.org/licenses/>.

#![windows_subsystem = "windows"]

#[macro_use]
mod i18n;
mod config;
mod controller;
mod display;
mod ffi;
mod icon;
mod logger;
mod parsec;
mod programs;
mod steam;
mod ui;
mod update_key;
mod updater;
mod viewer;
mod winutil;

use eframe::egui;
use std::sync::{Arc, Mutex};

fn main() -> eframe::Result<()> {
    unsafe {
        // Real pixel coordinates on every display
        ffi::SetProcessDpiAwarenessContext(ffi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // `--quit` (used by the installer): ask a running instance to restore and exit.
    if std::env::args().any(|a| a == "--quit") {
        let gone = winutil::quit_running_instance(25_000);
        std::process::exit(if gone { 0 } else { 1 });
    }

    // Started by a portable update: ask the old instance to restore and quit first.
    if std::env::args().any(|a| a == "--after-update") {
        winutil::quit_running_instance(25_000);
    }
    std::thread::spawn(updater::cleanup_after_update);

    // Single instance: a second launch brings the existing window to the front.
    // Screenshot mode (SPSC_PAGE) may run next to an installed instance.
    let screenshot_mode = std::env::var_os("SPSC_PAGE").is_some();
    if !screenshot_mode && !winutil::claim_single_instance() {
        winutil::show_window(winutil::find_main_window());
        return Ok(());
    }

    std::panic::set_hook(Box::new(|info| {
        logger::log(trf!("Programmfehler: {info}", "Program error: {info}"));
    }));

    let mut cfg = config::Config::load();
    let start_hidden = std::env::args().any(|a| a == "--tray") || cfg.start_minimized;
    logger::log(trf!("{} {} gestartet.", "{} {} started.", winutil::APP_TITLE, env!("CARGO_PKG_VERSION")));
    // First start: remember the normal display setting to return to after streams.
    if cfg.detect_home() {
        if let Some(h) = &cfg.home {
            logger::log(trf!("Normale Anzeige erkannt: {} auf {}.", "Normal display detected: {} on {}.", h.mode(), h.monitor_name));
        }
        if let Err(e) = cfg.save() {
            logger::log(trf!("Einstellungen konnten nicht gespeichert werden: {e}", "Couldn't save settings: {e}"));
        }
    }

    let shared = Arc::new(Mutex::new(controller::Status::default()));
    let tx = controller::spawn(cfg.clone(), shared.clone());
    let updates = updater::Updater::new(cfg.update_settings(), shared.clone());
    let tx_quit = tx.clone();
    winutil::watch_quit_requests(move || ui::exit_app(&tx_quit));

    let (size, icon_px) = icon::sized(64);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(winutil::APP_TITLE)
            .with_inner_size(initial_window_size())
            .with_min_inner_size([860.0, 560.0])
            // Start in the tray: eframe (patched) then keeps the window hidden.
            .with_visible(!start_hidden)
            .with_icon(egui::IconData { rgba: icon_px, width: size, height: size }),
        // Open in the middle of the screen so the larger window doesn't hang off the bottom.
        centered: true,
        ..Default::default()
    };
    let tx_ui = tx.clone();
    let result = eframe::run_native(
        winutil::APP_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, cfg, shared, tx_ui, updates)))),
    );
    // If the UI ends unexpectedly, still restore cleanly.
    ui::exit_app(&tx);
    #[allow(unreachable_code)]
    result
}

/// Start size: big enough that the welcome page and settings fit without scrolling,
/// but never larger than the screen's work area. Called before the window exists, so
/// the process is not yet DPI aware and the metrics come in logical pixels.
fn initial_window_size() -> [f32; 2] {
    const SM_CXMAXIMIZED: i32 = 61;
    const SM_CYMAXIMIZED: i32 = 62;
    const WANT: [f32; 2] = [1080.0, 880.0];
    let (w, h) = unsafe { (ffi::GetSystemMetrics(SM_CXMAXIMIZED), ffi::GetSystemMetrics(SM_CYMAXIMIZED)) };
    if w <= 0 || h <= 0 {
        return WANT;
    }
    // Leave room for the title bar and the window frame.
    [WANT[0].min(w as f32 - 40.0).max(860.0), WANT[1].min(h as f32 - 80.0).max(560.0)]
}
