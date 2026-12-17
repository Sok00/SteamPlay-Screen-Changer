// SPDX-License-Identifier: GPL-3.0-or-later
//! Background thread: watches Steam, applies profiles and restores the display.
//! Runs independently of the UI (also while the window is hidden).

use crate::config::{Config, HomeDisplay, Profile, ProfileMode, RestoreState, VirtualSource};
use crate::display::{self, DisplayInfo, Mode};
use crate::ffi::RECT;
use crate::logger::log;
use crate::parsec::{self, ParsecVdd};
use crate::steam::{GameRef, SteamEvent, SteamWatcher};
use crate::viewer::Viewer;
use crate::winutil;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const TEST_SECONDS: u64 = 20;

pub enum Command {
    Config(Config),
    Test(Profile),
    Restore,
    MoveForeground,
    OpenViewer,
    /// Pause automatic switching (new streams are ignored)
    Pause(bool),
    /// Restore, then acknowledge through the channel
    Exit(Sender<()>),
    /// Quit without restoring: forget the saved restore state (so the next start doesn't
    /// undo it either), then acknowledge
    ExitKeep(Sender<()>),
}

#[derive(Clone, Debug, Default)]
pub struct AppliedInfo {
    pub summary: String,
    /// Key of the applied profile ("dev:…" / "game:…")
    pub profile_key: String,
    pub since: String,
    pub is_virtual: bool,
    pub is_test: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    pub steam_dir: Option<String>,
    pub stream_active: bool,
    pub stream_device: String,
    pub stream_ip: String,
    pub stream_game: Option<String>,
    /// Current output size of the streaming device
    pub client_output: Option<(u32, u32)>,
    /// Last known output size per device (lowercase name)
    pub last_outputs: Vec<(String, (u32, u32))>,
    pub recent_games: Vec<(String, String)>,
    pub paused: bool,
    pub applied: Option<AppliedInfo>,
    pub test_remaining: Option<u64>,
    pub known_devices: Vec<String>,
    pub parsec_installed: bool,
    pub viewer_open: bool,
    pub last_error: Option<String>,
}

pub type Shared = Arc<Mutex<Status>>;

enum Kind {
    Resolution {
        device: String,
        monitor_name: String,
    },
    Virtual {
        vdd: Option<(ParsecVdd, u32)>,
        device: String,
        bounds: RECT,
        host_device: String,
        viewer: Option<Viewer>,
    },
}

struct Active {
    profile: Profile,
    key: String,
    since: String,
    /// Device the profile was applied for (`None` = test)
    for_device: Option<String>,
    summary: String,
    kind: Kind,
}

struct Worker {
    cfg: Config,
    shared: Shared,
    watcher: SteamWatcher,
    active: Option<Active>,
    test_until: Option<Instant>,
    pending_moves: Vec<(Instant, isize)>,
    last_error: Option<String>,
    parsec_installed: bool,
    paused: bool,
}

pub fn spawn(cfg: Config, shared: Shared) -> Sender<Command> {
    let (tx, rx) = channel::<Command>();
    if cfg.hotkey_enabled {
        // Separate channel for the shortcut, forwarded to the control thread
        let (htx, hrx) = channel::<()>();
        winutil::spawn_hotkey_thread(htx, ());
        let fwd = tx.clone();
        let _ = thread::Builder::new().name("hotkey-forward".into()).spawn(move || {
            while hrx.recv().is_ok() {
                if fwd.send(Command::MoveForeground).is_err() {
                    break;
                }
            }
        });
    }
    let _ = thread::Builder::new().name("controller".into()).spawn(move || {
        let worker = Worker {
            cfg,
            shared,
            watcher: SteamWatcher::new(),
            active: None,
            test_until: None,
            pending_moves: Vec::new(),
            last_error: None,
            parsec_installed: parsec::is_installed(),
            paused: false,
        };
        worker.run(rx);
    });
    tx
}

fn wait_for<T>(timeout: Duration, mut f: impl FnMut() -> Option<T>) -> Option<T> {
    let start = Instant::now();
    loop {
        if let Some(v) = f() {
            return Some(v);
        }
        if start.elapsed() > timeout {
            return None;
        }
        thread::sleep(Duration::from_millis(150));
    }
}

impl Worker {
    fn run(mut self, rx: Receiver<Command>) {
        match &self.watcher.dir {
            Some(d) => log(trf!("Steam gefunden: {}", "Steam found: {}", d.display())),
            None => log(tr!("Steam wurde nicht gefunden, Streams werden also nicht erkannt.", "Steam wasn't found, so streams can't be detected.")),
        }
        self.recover();
        self.publish();
        let mut first = true;
        let mut last_poll = Instant::now() - Duration::from_secs(5);
        let mut last_parsec_check = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(200)) {
                Ok(cmd) => {
                    if !self.handle(cmd) {
                        break;
                    }
                    self.publish();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.restore();
                    break;
                }
            }
            if last_poll.elapsed() >= Duration::from_secs(1) {
                last_poll = Instant::now();
                let events = self.watcher.poll(first);
                first = false;
                for e in events {
                    self.on_event(e);
                }
                if last_parsec_check.elapsed() > Duration::from_secs(5) {
                    last_parsec_check = Instant::now();
                    self.parsec_installed = parsec::is_installed();
                }
                self.publish();
            }
            self.process_moves();
            if let Some(t) = self.test_until {
                if Instant::now() >= t {
                    log(tr!("Testzeit abgelaufen.", "Test time is up."));
                    self.test_until = None;
                    self.restore();
                    self.publish();
                }
            }
        }
    }

    fn publish(&self) {
        {
            let mut s = self.shared.lock().unwrap();
            s.steam_dir = self.watcher.dir.as_ref().map(|d| d.display().to_string());
            s.stream_active = self.watcher.active;
            s.stream_device = self.watcher.device.clone();
            s.stream_ip = self.watcher.ip.clone();
            s.stream_game = self.watcher.game.as_ref().map(|g| g.name.clone());
            s.client_output = self.watcher.client_output;
            s.last_outputs = self.watcher.last_outputs.iter().map(|(k, v)| (k.clone(), *v)).collect();
            s.recent_games = self.watcher.recent_games.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
            s.paused = self.paused;
            s.known_devices = self.watcher.known_devices.iter().cloned().collect();
            s.parsec_installed = self.parsec_installed;
            s.last_error = self.last_error.clone();
            s.test_remaining = self.test_until.map(|t| t.saturating_duration_since(Instant::now()).as_secs() + 1);
            s.applied = self.active.as_ref().map(|a| AppliedInfo {
                summary: a.summary.clone(),
                profile_key: a.key.clone(),
                since: a.since.clone(),
                is_virtual: matches!(a.kind, Kind::Virtual { .. }),
                is_test: a.for_device.is_none(),
            });
            s.viewer_open = matches!(
                self.active.as_ref().map(|a| &a.kind),
                Some(Kind::Virtual { viewer: Some(v), .. }) if v.is_open()
            );
        }
        crate::logger::repaint();
    }

    /// Returns `false` when the app should quit.
    fn handle(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::Config(c) => {
                self.cfg = c;
            }
            Command::Test(p) => {
                if self.active.as_ref().is_some_and(|a| a.for_device.is_some()) {
                    log(tr!("Test nicht möglich: Gerade ist ein Stream-Profil aktiv.", "Can't test: a stream profile is active right now."));
                    return true;
                }
                self.restore();
                log(trf!("Test: Profil „{}“ gilt jetzt für {TEST_SECONDS} Sekunden.", "Test: profile “{}” applies for {TEST_SECONDS} seconds.", p.title()));
                let key = format!("test:{}", p.device);
                match self.apply(&p, key, None) {
                    Ok(()) => self.test_until = Some(Instant::now() + Duration::from_secs(TEST_SECONDS)),
                    Err(e) => self.fail(e),
                }
            }
            Command::Restore => {
                self.test_until = None;
                if self.active.is_some() {
                    log(tr!("Von Hand zurückgesetzt.", "Restored by hand."));
                }
                self.restore();
            }
            Command::MoveForeground => self.move_foreground(),
            Command::OpenViewer => self.open_viewer(),
            Command::Pause(on) => {
                self.paused = on;
                log(if on { tr!("Pausiert.", "Paused.") } else { tr!("Pause beendet.", "Resumed.") });
            }
            Command::Exit(done) => {
                log(tr!("Programm wird beendet, die alte Anzeige kommt zurück.", "Quitting; restoring the original display."));
                self.test_until = None;
                self.restore();
                let _ = done.send(());
                return false;
            }
            Command::ExitKeep(done) => {
                log(tr!("Programm wird beendet, die Anzeige bleibt, wie sie ist.", "Quitting; the display stays as it is."));
                self.test_until = None;
                RestoreState::clear();
                let _ = done.send(());
                return false;
            }
        }
        true
    }

    fn fail(&mut self, e: String) {
        log(trf!("Fehler: {e}", "Error: {e}"));
        self.last_error = Some(e);
    }

    fn on_event(&mut self, e: SteamEvent) {
        match e {
            SteamEvent::DeviceSeen(d) => log(trf!("Neues Gerät erkannt: {d}", "New device found: {d}")),
            SteamEvent::StreamStarted { device, ip, game } => {
                match &game {
                    Some(g) => log(trf!("Stream gestartet zu „{device}“ ({ip}) mit „{}“.", "Stream started to “{device}” ({ip}) with “{}”.", g.name)),
                    None => log(trf!("Stream gestartet zu „{device}“ ({ip}).", "Stream started to “{device}” ({ip}).")),
                }
                if self.test_until.take().is_some() {
                    self.restore();
                }
                if self.paused {
                    log(tr!("Pausiert, es wird nichts geändert.", "Paused, so nothing changes."));
                    return;
                }
                self.evaluate(&device, game.as_ref());
            }
            SteamEvent::GameChanged(g) => {
                log(trf!("Spiel erkannt: „{}“ (App {}).", "Game detected: “{}” (app {}).", g.name, g.id));
                if self.watcher.active && !self.paused && self.test_until.is_none() {
                    let device = self.watcher.device.clone();
                    self.evaluate(&device, Some(&g));
                }
            }
            SteamEvent::StreamEnded { reason } => {
                log(trf!("Stream beendet ({reason}).", "Stream ended ({reason})."));
                if self.active.as_ref().is_some_and(|a| a.for_device.is_some()) {
                    self.restore();
                }
            }
            SteamEvent::ClientOutput(w, h) => {
                log(trf!("„{}“ gibt jetzt {w} × {h} aus.", "“{}” now outputs {w} × {h}.", self.watcher.device));
                self.follow_client_output(w, h);
            }
            SteamEvent::GameWindow(h) => {
                if let Some(Active { profile, kind: Kind::Virtual { .. }, .. }) = &self.active {
                    if profile.virt_move_windows {
                        let now = Instant::now();
                        self.pending_moves.push((now + Duration::from_millis(1500), h));
                        self.pending_moves.push((now + Duration::from_secs(5), h));
                    }
                }
            }
        }
    }

    /// Applies the effective profile (game before device) if it differs from the active one.
    fn evaluate(&mut self, device: &str, game: Option<&GameRef>) {
        let eff = self.cfg.effective(device, game.map(|g| (g.id.as_str(), g.name.as_str())));
        let current = self.active.as_ref().map(|a| a.key.clone());
        match eff {
            Some((p, key)) => {
                if current.as_deref() == Some(key.as_str()) {
                    return; // schon angewendet
                }
                if self.active.is_some() {
                    log(tr!("Profil wechselt, die vorherige Änderung wird zurückgenommen.", "Profile changes; undoing the previous change."));
                    self.restore();
                }
                let who = if key.starts_with("game:") { format!("Spielprofil „{}“", p.title()) } else { format!("Profil „{}“", p.title()) };
                log(trf!("{who} wird angewendet.", "Applying {who}."));
                self.last_error = None;
                if let Err(e) = self.apply(&p, key, Some(device.to_string())) {
                    self.fail(e);
                }
            }
            None => {
                if self.active.as_ref().is_some_and(|a| a.for_device.is_some()) {
                    log(tr!("Für dieses Spiel oder Gerät gilt kein Profil mehr, also zurück zur alten Anzeige.", "No profile applies to this game or device any more; restoring."));
                    self.restore();
                } else {
                    log(trf!("Kein eingeschaltetes Profil für „{device}“, es wird nichts geändert.", "No active profile for “{device}”, so nothing changes."));
                }
            }
        }
    }

    fn virtual_target(&self) -> Option<(RECT, RECT)> {
        if let Some(Active { kind: Kind::Virtual { bounds, .. }, .. }) = &self.active {
            let cx = bounds.left + bounds.width() / 2;
            let cy = bounds.top + bounds.height() / 2;
            display::work_area_at(cx, cy)
        } else {
            None
        }
    }

    fn process_moves(&mut self) {
        if self.pending_moves.is_empty() {
            return;
        }
        let now = Instant::now();
        let (due, rest): (Vec<_>, Vec<_>) = self.pending_moves.drain(..).partition(|(t, _)| *t <= now);
        self.pending_moves = rest;
        let Some((mon, work)) = self.virtual_target() else {
            self.pending_moves.clear();
            return;
        };
        for (_, h) in due {
            if winutil::move_window_to(h as crate::ffi::HWND, mon, work) {
                log(tr!("Spielfenster auf den virtuellen Bildschirm verschoben.", "Moved the game window to the virtual display."));
            }
        }
    }

    fn move_foreground(&mut self) {
        let Some((mon, work)) = self.virtual_target() else {
            log(tr!("Tastenkürzel: Kein virtueller Bildschirm aktiv.", "Shortcut: no virtual display is active."));
            return;
        };
        let h = winutil::foreground_window();
        if h == winutil::main_hwnd() {
            return;
        }
        if winutil::move_window_to(h, mon, work) {
            log(tr!("Aktives Fenster auf den virtuellen Bildschirm verschoben.", "Moved the active window to the virtual display."));
        }
    }

    // ------------------------------------------------------------------ Anwenden

    /// Adjusts the resolution when the device reports a different output size
    /// (e.g. a Steam Deck docked to a TV).
    fn follow_client_output(&mut self, w: u32, h: u32) {
        let Some(a) = self.active.as_mut() else { return };
        if a.for_device.is_none() || !a.profile.auto_res || a.profile.target_size() == (w, h) {
            return;
        }
        let want_hz = match a.profile.mode {
            ProfileMode::Resolution => a.profile.hz,
            ProfileMode::Virtual => a.profile.virt_hz,
        };
        let want = Mode { width: w, height: h, hz: want_hz };
        let result = match &mut a.kind {
            Kind::Resolution { device, monitor_name } => {
                let mode = display::best_mode(device, want).unwrap_or(want);
                display::set_mode_dynamic(device, mode).map(|_| trf!("{mode} auf {monitor_name}", "{mode} on {monitor_name}"))
            }
            Kind::Virtual { device, bounds, viewer, .. } => {
                let mode = display::best_mode(device, want).unwrap_or(want);
                let r = display::stage(device, Some(mode), None, false).and_then(|_| display::commit());
                if r.is_ok() {
                    thread::sleep(Duration::from_millis(500));
                    if let Some(d) = display::find_display(device) {
                        *bounds = d.rect();
                    }
                    if let Some(v) = viewer.take() {
                        v.close();
                    }
                }
                r.map(|_| trf!("Virtueller Bildschirm {mode}", "Virtual display {mode}"))
            }
        };
        match result {
            Ok(summary) => {
                log(trf!("An die Anzeige des Geräts angepasst: {summary}.", "Matched the device's display: {summary}."));
                match a.profile.mode {
                    ProfileMode::Resolution => {
                        a.profile.width = w;
                        a.profile.height = h;
                    }
                    ProfileMode::Virtual => {
                        a.profile.virt_width = w;
                        a.profile.virt_height = h;
                    }
                }
                a.summary = summary;
                let reopen = a.profile.mode == ProfileMode::Virtual && a.profile.virt_viewer;
                if reopen {
                    self.open_viewer();
                }
            }
            Err(e) => self.fail(e),
        }
    }

    fn apply(&mut self, p: &Profile, key: String, for_device: Option<String>) -> Result<(), String> {
        // Match-device resolution: the device's current or last known output size
        let size = match &for_device {
            Some(d) => self.watcher.client_output.or_else(|| self.watcher.known_output(d)),
            None => self.watcher.known_output(&p.device),
        };
        if p.auto_res {
            match size {
                Some((w, h)) => log(trf!("Auflösung wie das Gerät: {w} × {h}.", "Resolution matches device: {w} × {h}.")),
                None => log(tr!("Ausgabe des Geräts noch unbekannt, vorerst gilt die Ersatz-Auflösung.", "Device output not known yet; using the fallback resolution for now.")),
            }
        }
        let p = &p.with_client_size(size);
        let r = match p.mode {
            ProfileMode::Resolution => self.apply_resolution(p, for_device),
            ProfileMode::Virtual => self.apply_virtual(p, for_device),
        };
        if let Some(a) = self.active.as_mut() {
            a.key = key;
            a.since = crate::logger::clock();
        }
        r
    }

    fn apply_resolution(&mut self, p: &Profile, for_device: Option<String>) -> Result<(), String> {
        let d = display::resolve_display(&p.monitor_id, &p.monitor_device, false)
            .or_else(display::primary_display)
            .ok_or(tr!("Kein Bildschirm gefunden", "No display found"))?;
        let want = Mode { width: p.width, height: p.height, hz: p.hz };
        let mode = display::best_mode(&d.device, want).ok_or(tr!("Der Bildschirm meldet keine Auflösungen", "The display reports no resolutions"))?;
        if mode != want {
            log(trf!("„{}“ bietet {want} nicht an, verwende {mode}.", "“{}” doesn't offer {want}; using {mode}.", d.monitor_name));
        }
        RestoreState::Resolution { device: d.device.clone(), width: d.width, height: d.height, hz: d.hz }.save()?;
        if let Err(e) = display::set_mode_dynamic(&d.device, mode) {
            RestoreState::clear();
            return Err(e);
        }
        let summary = trf!("{} auf {}", "{} on {}", mode, d.monitor_name);
        log(trf!("Auflösung geändert: {summary} (vorher {} × {} @ {} Hz).", "Resolution changed: {summary} (was {} × {} @ {} Hz).", d.width, d.height, d.hz));
        self.active = Some(Active {
            profile: p.clone(),
            key: String::new(),
            since: String::new(),
            for_device,
            summary,
            kind: Kind::Resolution { device: d.device.clone(), monitor_name: d.monitor_name.clone() },
        });
        Ok(())
    }

    fn apply_virtual(&mut self, p: &Profile, for_device: Option<String>) -> Result<(), String> {
        let layout: Vec<DisplayInfo> = display::list_displays(false);
        let host_device = layout.iter().find(|d| d.primary).map(|d| d.device.clone()).unwrap_or_default();
        RestoreState::Virtual { layout: layout.clone(), virtual_device: None, detach_after: false }.save()?;

        let mut vdd: Option<(ParsecVdd, u32)> = None;
        let vdev = match p.virt_source {
            VirtualSource::Parsec => {
                let v = ParsecVdd::open().inspect_err(|_| RestoreState::clear())?;
                let idx = v.add_display().inspect_err(|_| RestoreState::clear())?;
                let found = wait_for(Duration::from_secs(8), || {
                    display::list_displays(true).into_iter().find(|d| {
                        d.is_parsec() && !d.monitor_id.is_empty() && !layout.iter().any(|l| l.device == d.device)
                    })
                });
                match found {
                    Some(d) => {
                        vdd = Some((v, idx));
                        d
                    }
                    None => {
                        let _ = v.remove_display(idx);
                        RestoreState::clear();
                        return Err(tr!("Der virtuelle Bildschirm ist nicht erschienen", "The virtual display didn't show up").into());
                    }
                }
            }
            VirtualSource::Existing => {
                let d = display::resolve_display(&p.virt_monitor_id, &p.virt_monitor_device, true).ok_or_else(|| {
                    RestoreState::clear();
                    tr!("Der gewählte Bildschirm für den virtuellen Modus wurde nicht gefunden", "The display chosen for virtual mode wasn't found").to_string()
                })?;
                if d.device == host_device {
                    RestoreState::clear();
                    return Err(tr!("Der gewählte Bildschirm ist schon der Hauptbildschirm. Bitte einen anderen wählen.", "The chosen display is already the main display. Please pick another one.").into());
                }
                d
            }
        };
        let detach_after = p.virt_source == VirtualSource::Existing && !vdev.attached;
        RestoreState::Virtual { layout: layout.clone(), virtual_device: Some(vdev.device.clone()), detach_after }.save()?;

        let want = Mode { width: p.virt_width, height: p.virt_height, hz: p.virt_hz };
        let mode = display::best_mode(&vdev.device, want).unwrap_or(want);
        if mode != want {
            let hint = if p.virt_source == VirtualSource::Parsec {
                tr!(" Tipp: Im Profil „Im Treiber eintragen“ verwenden.", " Tip: use “Add to driver” in the profile.")
            } else {
                ""
            };
            log(trf!("Der virtuelle Bildschirm bietet {want} nicht an, verwende {mode}.{hint}", "The virtual display doesn't offer {want}; using {mode}.{hint}"));
        }

        let others: Vec<&DisplayInfo> = layout.iter().filter(|d| d.device != vdev.device).collect();
        let right_edge = others.iter().map(|d| d.x + d.width as i32).max().unwrap_or(0);
        let result = (|| -> Result<(), String> {
            if p.virt_primary {
                // Virtual display at (0,0) as the main display, the others to its left
                display::stage(&vdev.device, Some(mode), Some((0, 0)), true)?;
                for d in &others {
                    display::stage(&d.device, None, Some((d.x - right_edge, d.y)), false)?;
                }
            } else {
                display::stage(&vdev.device, Some(mode), Some((right_edge, 0)), false)?;
            }
            display::commit()
        })();
        if let Err(e) = result {
            let _ = display::restore_layout(&layout, Some(&vdev.device));
            if let Some((v, idx)) = vdd {
                let _ = v.remove_display(idx);
            }
            if detach_after {
                let _ = display::stage_detach(&vdev.device).and_then(|_| display::commit());
            }
            RestoreState::clear();
            return Err(e);
        }
        thread::sleep(Duration::from_millis(700));
        let info = display::find_display(&vdev.device).unwrap_or(vdev.clone());
        let bounds = info.rect();
        let summary = trf!(
            "Virtueller Bildschirm {} × {} @ {} Hz{}",
            "Virtual display {} × {} @ {} Hz{}",
            info.width,
            info.height,
            info.hz,
            if p.virt_primary { tr!(" (Hauptbildschirm)", " (main display)") } else { "" }
        );
        log(trf!("{summary} aktiv ({}).", "{summary} active ({}).", info.short_device()));
        self.active = Some(Active {
            profile: p.clone(),
            key: String::new(),
            since: String::new(),
            for_device,
            summary,
            kind: Kind::Virtual { vdd, device: vdev.device.clone(), bounds, host_device, viewer: None },
        });
        if p.virt_viewer {
            self.open_viewer();
        }
        Ok(())
    }

    fn open_viewer(&mut self) {
        let fps = self.cfg.viewer_fps;
        if let Some(Active { kind: Kind::Virtual { bounds, host_device, viewer, .. }, .. }) = &mut self.active {
            if viewer.as_ref().is_some_and(|v| v.is_open()) {
                return;
            }
            if let Some(old) = viewer.take() {
                old.close();
            }
            // Open the preview on the real (previously main) display
            let host_rect = display::find_display(host_device)
                .filter(|d| d.attached)
                .map(|d| d.rect())
                .unwrap_or(*bounds);
            let work = display::work_area_at(host_rect.left + host_rect.width() / 2, host_rect.top + host_rect.height() / 2)
                .map(|(_, w)| w)
                .unwrap_or(host_rect);
            *viewer = Some(Viewer::open(*bounds, work, fps));
        } else {
            log(tr!("Vorschau: Kein virtueller Bildschirm aktiv.", "Preview: no virtual display is active."));
        }
    }

    // ---------------------------------------------------------------- restore

    fn restore(&mut self) {
        self.pending_moves.clear();
        let active = self.active.take();
        let state = RestoreState::load();
        let (mut vdd, mut virt_device) = (None, None);
        if let Some(a) = active {
            if let Kind::Virtual { vdd: v, device, viewer, .. } = a.kind {
                if let Some(viewer) = viewer {
                    viewer.close();
                }
                vdd = v;
                virt_device = Some(device);
            }
        }
        let home = self.cfg.fixed_home().cloned();
        if let Some(st) = state {
            restore_state(st, vdd, virt_device, home.as_ref());
        } else if let Some((v, idx)) = vdd {
            let _ = v.remove_display(idx);
        }
        RestoreState::clear();
        crate::logger::repaint();
    }

    /// On startup: undo changes left behind by a previous run that didn't exit cleanly.
    fn recover(&mut self) {
        if let Some(st) = RestoreState::load() {
            log(tr!("Das Programm wurde zuletzt nicht sauber beendet. Die Änderungen von damals werden zurückgenommen.", "The app didn't shut down cleanly last time; undoing the changes from then."));
            let home = self.cfg.fixed_home().cloned();
            restore_state(st, None, None, home.as_ref());
            RestoreState::clear();
        }
    }
}

/// The home display and the mode to give it, if it is connected and switched on.
fn home_target(home: &HomeDisplay) -> Option<(DisplayInfo, Mode)> {
    let d = display::resolve_display(&home.monitor_id, &home.monitor_device, false)?;
    let mode = display::best_mode(&d.device, home.mode()).unwrap_or(home.mode());
    Some((d, mode))
}

/// Puts the home display back to its fixed resolution if it differs.
fn enforce_home(home: &HomeDisplay) {
    let Some((d, mode)) = home_target(home) else {
        log(trf!("„{}“ ist gerade nicht eingeschaltet, die feste Auflösung wird übersprungen.", "“{}” isn't switched on right now; skipping the fixed resolution.", home.monitor_name));
        return;
    };
    if (d.width, d.height, d.hz) == (mode.width, mode.height, mode.hz) {
        return;
    }
    match display::set_mode_dynamic(&d.device, mode) {
        Ok(()) => log(trf!("Feste Auflösung {mode} auf {} wiederhergestellt.", "Restored the fixed resolution {mode} on {}.", d.monitor_name)),
        Err(e) => log(trf!("Fehler: {e}", "Error: {e}")),
    }
}

fn restore_state(st: RestoreState, vdd: Option<(ParsecVdd, u32)>, virt_device: Option<String>, home: Option<&HomeDisplay>) {
    restore_saved(st, vdd, virt_device, home);
    if let Some(h) = home {
        enforce_home(h);
    }
}

fn restore_saved(st: RestoreState, vdd: Option<(ParsecVdd, u32)>, virt_device: Option<String>, home: Option<&HomeDisplay>) {
    match st {
        RestoreState::Resolution { device, width, height, hz } => {
            // With a fixed home setting for this monitor, use it instead of the mode saved before the stream.
            let fixed = home.and_then(home_target).filter(|(d, _)| d.device.eq_ignore_ascii_case(&device)).map(|(_, m)| m);
            let m = fixed.unwrap_or(Mode { width, height, hz });
            match display::set_mode_dynamic(&device, m) {
                Ok(()) if fixed.is_some() => log(trf!("Feste Auflösung {m} wiederhergestellt.", "Restored the fixed resolution {m}.")),
                Ok(()) => log(trf!("Alte Auflösung {m} wiederhergestellt.", "Restored the original resolution {m}.")),
                Err(e) => {
                    log(trf!("{e}. Setze auf die gespeicherte Windows-Einstellung zurück.", "{e}. Falling back to the saved Windows setting."));
                    if let Err(e) = display::reset_to_registry(&device) {
                        log(trf!("Fehler: {e}", "Error: {e}"));
                    }
                }
            }
        }
        RestoreState::Virtual { layout, virtual_device, detach_after } => {
            let vdev = virt_device.or(virtual_device);
            if let Err(e) = display::restore_layout(&layout, vdev.as_deref()) {
                log(trf!("Fehler beim Wiederherstellen der Anordnung: {e}", "Error restoring the display layout: {e}"));
            }
            if let Some((v, idx)) = vdd {
                if let Err(e) = v.remove_display(idx) {
                    log(trf!("Fehler beim Entfernen des virtuellen Bildschirms: {e}", "Error removing the virtual display: {e}"));
                }
                drop(v);
                if let Some(dev) = &vdev {
                    wait_for(Duration::from_secs(4), || {
                        let gone = !display::list_displays(false).iter().any(|d| &d.device == dev);
                        gone.then_some(())
                    });
                }
                log(tr!("Virtueller Bildschirm entfernt.", "Virtual display removed."));
            }
            if detach_after {
                if let Some(dev) = &vdev {
                    let _ = display::stage_detach(dev).and_then(|_| display::commit());
                }
            }
            if !display::layout_matches(&layout) {
                thread::sleep(Duration::from_millis(500));
                if let Err(e) = display::restore_layout(&layout, None) {
                    log(trf!("Fehler beim Wiederherstellen der Anordnung: {e}", "Error restoring the display layout: {e}"));
                }
            }
            log(tr!("Alte Bildschirmanordnung wiederhergestellt.", "Restored the original display layout."));
        }
    }
}
