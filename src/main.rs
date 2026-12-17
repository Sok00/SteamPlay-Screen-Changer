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
mod steam;
mod ui;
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

    // Single instance: a second launch brings the existing window to the front.
    if !winutil::claim_single_instance() {
        winutil::show_window(winutil::find_main_window());
        return Ok(());
    }

    std::panic::set_hook(Box::new(|info| {
        logger::log(trf!("Programmfehler: {info}", "Program error: {info}"));
    }));

    let cfg = config::Config::load();
    let start_hidden = std::env::args().any(|a| a == "--tray") || cfg.start_minimized;
    logger::log(trf!("{} {} gestartet.", "{} {} started.", winutil::APP_TITLE, env!("CARGO_PKG_VERSION")));

    let shared = Arc::new(Mutex::new(controller::Status::default()));
    let tx = controller::spawn(cfg.clone(), shared.clone());
    let tx_quit = tx.clone();
    winutil::watch_quit_requests(move || ui::exit_app(&tx_quit));

    let (size, icon_px) = icon::sized(64);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(winutil::APP_TITLE)
            .with_inner_size([1000.0, 700.0])
            .with_min_inner_size([860.0, 560.0])
            .with_icon(egui::IconData { rgba: icon_px, width: size, height: size }),
        ..Default::default()
    };
    let tx_ui = tx.clone();
    let result = eframe::run_native(
        winutil::APP_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, cfg, shared, tx_ui, start_hidden)))),
    );
    // If the UI ends unexpectedly, still restore cleanly.
    ui::exit_app(&tx);
    #[allow(unreachable_code)]
    result
}
