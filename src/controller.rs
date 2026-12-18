// SPDX-License-Identifier: GPL-3.0-or-later
//! Background thread: watches Steam, applies profiles and restores the display.
//! Runs independently of the UI (also while the window is hidden).

use crate::config::{Config, HomeDisplay, Profile, ProfileMode, ProgramPriority, RestoreState, VirtualSource};
use crate::display::{self, DisplayInfo, Mode};
use crate::ffi::RECT;
use crate::logger::log;
use crate::parsec::{self, ParsecVdd};
use crate::steam::{GameRef, SteamEvent, SteamWatcher};
use crate::viewer::Viewer;
use crate::winutil;
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Paused, as the controller sees it (the tray menu reads it for its check mark).
pub static PAUSED: AtomicBool = AtomicBool::new(false);
use std::thread;
use std::time::{Duration, Instant};

pub const TEST_SECONDS: u64 = 20;

pub enum Command {
    Config(Config),
    Test(Profile),
    Restore,
    MoveForeground,
    OpenViewer,
    CloseViewer,
    /// Pause automatic switching (new streams are ignored)
    Pause(bool),
    /// Emergency stop: undo everything right now and pause
    Emergency,
    /// Restore, then acknowledge through the channel
    Exit(Sender<()>),
    /// Quit without restoring: forget the saved restore state (so the next start doesn't
    /// undo it either), then acknowledge
    ExitKeep(Sender<()>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AppliedInfo {
    pub summary: String,
    /// Key of the applied profile ("dev:…" / "game:…")
    pub profile_key: String,
    pub since: String,
    pub is_virtual: bool,
    pub is_test: bool,
    /// .exe name when a program profile is applied
    pub program: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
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
    /// Watched programs running now (lowercase .exe names)
    pub programs_running: Vec<String>,
    pub test_remaining: Option<u64>,
    pub known_devices: Vec<String>,
    pub parsec_installed: bool,
    pub viewer_open: bool,
    /// A virtual display exists right now (stream or standby), so the preview can open
    pub virtual_available: bool,
    /// The standby virtual display, e.g. "1920 × 1080 @ 60 Hz (DISPLAY7)"
    pub standby_info: Option<String>,
    /// The standby display is the main display right now (monitor off)
    pub standby_primary: bool,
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
    },
}

struct Active {
    profile: Profile,
    key: String,
    since: String,
    /// Device the profile was applied for (`None` = test or program)
    for_device: Option<String>,
    /// Program the profile was applied for
    program: Option<String>,
    summary: String,
    kind: Kind,
}

impl Active {
    /// Key, start time and program are filled in by the caller once it worked.
    fn new(profile: &Profile, for_device: Option<String>, summary: String, kind: Kind) -> Self {
        Active { profile: profile.clone(), key: String::new(), since: String::new(), for_device, program: None, summary, kind }
    }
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
    /// Current stream (device, game), set from Steam's events
    stream: Option<(String, Option<GameRef>)>,
    /// Watched programs that run now: lowercase .exe name → order first seen
    running: HashMap<String, u64>,
    seen_counter: u64,
    scanner: crate::programs::Scanner,
    /// Don't apply this profile again on its own (it failed, or was undone by hand)
    /// until something else is wanted
    hold_key: Option<String>,
    /// Preview window and whether a profile opened it (then it closes with the stream)
    viewer: Option<Viewer>,
    viewer_auto: bool,
    /// Virtual display kept while the app runs (setting "standby_virtual")
    standby: Option<Standby>,
    /// Settings (size, Hz) for which creating the standby display failed; no retry until they change
    standby_failed: Option<(u32, u32, u32)>,
}

/// The standby virtual display.
struct Standby {
    vdd: ParsecVdd,
    idx: u32,
    device: String,
    mode: Mode,
    /// Last layout seen while the real monitor was on, to go back to after "monitor off"
    on_layout: Option<Vec<DisplayInfo>>,
    /// The standby display was made the main display because the monitor is off
    primary: bool,
    /// Checks in a row that saw the monitor in the other state (debounce)
    flips: u32,
    /// Listing the displays takes about 1 ms, so the monitor is checked every 2 s.
    next_check: Instant,
}

/// What should be applied right now.
struct Want {
    profile: Profile,
    key: String,
    device: Option<String>,
    program: Option<String>,
}

pub fn spawn(cfg: Config, shared: Shared) -> Sender<Command> {
    let (tx, rx) = channel::<Command>();
    {
        // Shortcuts on their own channel, forwarded to the control thread.
        // The emergency stop is always on; the window shortcut only if wanted.
        let (htx, hrx) = channel::<winutil::Hotkey>();
        winutil::spawn_hotkey_thread(htx, cfg.hotkey_enabled);
        let fwd = tx.clone();
        let _ = thread::Builder::new().name("hotkey-forward".into()).spawn(move || {
            while let Ok(k) = hrx.recv() {
                let cmd = match k {
                    winutil::Hotkey::MoveWindow => Command::MoveForeground,
                    winutil::Hotkey::Emergency => Command::Emergency,
                };
                if fwd.send(cmd).is_err() {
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
            stream: None,
            running: HashMap::new(),
            seen_counter: 0,
            scanner: Default::default(),
            hold_key: None,
            viewer: None,
            viewer_auto: false,
            standby: None,
            standby_failed: None,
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
        self.sync_standby();
        self.publish();
        let mut first = true;
        let mut last_poll = Instant::now() - Duration::from_secs(5);
        let mut last_parsec_check = Instant::now();
        // When the window went to the tray, and whether memory was handed back since.
        let mut hidden_since: Option<Instant> = None;
        let mut trimmed = false;
        loop {
            // Sleep until the next thing is due: the 1 s poll, a window move or the end of a test.
            let mut next = last_poll + Duration::from_secs(1);
            for t in self.pending_moves.iter().map(|(t, _)| *t).chain(self.test_until) {
                next = next.min(t);
            }
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(cmd) => {
                    if !self.handle(cmd) {
                        break;
                    }
                    self.publish();
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.restore();
                    self.remove_standby();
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
                self.scan_programs();
                self.reconcile();
                self.follow_monitor();
                self.sync_viewer();
                let visible = winutil::main_visible();
                if visible {
                    hidden_since = None;
                    trimmed = false;
                } else if !trimmed && hidden_since.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(5) {
                    winutil::trim_memory();
                    trimmed = true;
                }
                // Only the window shows whether the driver is installed.
                if visible && last_parsec_check.elapsed() > Duration::from_secs(5) {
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

    /// Copies the state to the UI and wakes it only when something changed, so an
    /// idle app doesn't redraw its window every second.
    fn publish(&self) {
        let changed = {
            let mut s = self.shared.lock().unwrap();
            let before = s.clone();
            s.steam_dir = self.watcher.dir.as_ref().map(|d| d.display().to_string());
            s.stream_active = self.watcher.active;
            s.stream_device = self.watcher.device.clone();
            s.stream_ip = self.watcher.ip.clone();
            s.stream_game = self.watcher.game.as_ref().map(|g| g.name.clone());
            s.client_output = self.watcher.client_output;
            s.last_outputs = self.watcher.last_outputs.iter().map(|(k, v)| (k.clone(), *v)).collect();
            s.last_outputs.sort();
            s.recent_games = self.watcher.recent_games.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
            s.paused = self.paused;
            s.programs_running = self.running.keys().cloned().collect();
            s.programs_running.sort();
            s.known_devices = self.watcher.known_devices.iter().cloned().collect();
            s.parsec_installed = self.parsec_installed;
            s.last_error = self.last_error.clone();
            s.test_remaining = self.test_until.map(|t| t.saturating_duration_since(Instant::now()).as_secs() + 1);
            s.applied = self.active.as_ref().map(|a| AppliedInfo {
                summary: a.summary.clone(),
                profile_key: a.key.clone(),
                since: a.since.clone(),
                is_virtual: matches!(a.kind, Kind::Virtual { .. }),
                is_test: a.for_device.is_none() && a.program.is_none(),
                program: a.program.clone(),
            });
            s.viewer_open = self.viewer.as_ref().is_some_and(|v| v.is_open());
            // Without listing the displays: publish runs every second.
            s.virtual_available = self.standby.is_some() || matches!(self.active, Some(Active { kind: Kind::Virtual { .. }, .. }));
            s.standby_info = self.standby.as_ref().map(|sb| format!("{} ({})", sb.mode, sb.device.trim_start_matches("\\\\.\\")));
            s.standby_primary = self.standby.as_ref().is_some_and(|sb| sb.primary);
            // Screenshot mode never adds a display; show made-up values instead.
            if self.cfg.standby_virtual && std::env::var_os("SPSC_PAGE").is_some() {
                s.standby_info = Some(format!("{} (DISPLAY7)", Mode { width: self.cfg.standby_width, height: self.cfg.standby_height, hz: self.cfg.standby_hz }));
                s.virtual_available = true;
            }
            *s != before
        };
        if changed {
            crate::logger::repaint();
        }
    }

    /// Returns `false` when the app should quit.
    fn handle(&mut self, cmd: Command) -> bool {
        match cmd {
            Command::Config(c) => {
                // A saved change to the program profile in use applies right away.
                let changed = self.active.as_ref().filter(|a| a.program.is_some()).is_some_and(|a| {
                    c.programs.iter().find(|p| p.program_key() == a.key).is_none_or(|p| p.enabled && *p != a.profile)
                });
                self.cfg = c;
                if changed {
                    log(tr!("Programmprofil gespeichert, es wird neu angewendet.", "Program profile saved; applying it again."));
                    self.restore();
                    self.hold_key = None;
                }
                self.sync_standby();
            }
            Command::Test(p) => {
                // Never during a stream; a program profile steps aside for the test.
                if self.active.as_ref().is_some_and(|a| a.for_device.is_some()) {
                    log(tr!("Test nicht möglich: Gerade läuft ein Stream.", "Can't test: a stream is running right now."));
                    return true;
                }
                self.restore();
                log(trf!("Test: Profil „{}“ gilt jetzt für {TEST_SECONDS} Sekunden.", "Test: profile “{}” applies for {TEST_SECONDS} seconds.", p.title()));
                let key = format!("test:{}", p.device);
                match self.apply(&p, key, None) {
                    Ok(()) => {
                        self.test_until = Some(Instant::now() + Duration::from_secs(TEST_SECONDS));
                        if self.cfg.has_program(&p.device) {
                            self.move_program_windows(&p.device);
                        }
                    }
                    Err(e) => self.fail(e),
                }
            }
            Command::Restore => {
                self.test_until = None;
                if let Some(a) = &self.active {
                    log(tr!("Von Hand zurückgesetzt.", "Restored by hand."));
                    // Stays undone until the stream or program changes.
                    if a.for_device.is_some() || a.program.is_some() {
                        self.hold_key = Some(a.key.clone());
                    }
                }
                self.restore();
            }
            Command::MoveForeground => self.move_foreground(),
            Command::OpenViewer => {
                self.viewer_auto = false;
                self.open_viewer();
            }
            Command::CloseViewer => self.close_viewer(),
            Command::Pause(on) => {
                self.paused = on;
                PAUSED.store(on, Ordering::Relaxed);
                log(if on { tr!("Pausiert.", "Paused.") } else { tr!("Pause beendet.", "Resumed.") });
                self.sync_standby();
            }
            Command::Emergency => {
                log(tr!(
                    "Not-Aus: Alles wird zurückgesetzt, das Programm pausiert. Fortsetzen über das Tray-Menü oder das Programmfenster.",
                    "Emergency stop: undoing everything, the app is paused. Resume from the tray menu or the app window."
                ));
                self.paused = true;
                PAUSED.store(true, Ordering::Relaxed);
                self.test_until = None;
                self.hold_key = None;
                self.pending_moves.clear();
                self.close_viewer();
                self.restore();
                self.remove_standby();
            }
            Command::Exit(done) => {
                log(tr!("Programm wird beendet, die alte Anzeige kommt zurück.", "Quitting; restoring the original display."));
                self.test_until = None;
                self.restore();
                self.remove_standby();
                let _ = done.send(());
                return false;
            }
            Command::ExitKeep(done) => {
                log(tr!("Programm wird beendet, die Anzeige bleibt, wie sie ist.", "Quitting; the display stays as it is."));
                self.test_until = None;
                RestoreState::clear();
                // A Parsec display can't outlive the app (it needs the keep-alive).
                self.remove_standby();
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
                self.stream = Some((device.clone(), game.clone()));
                if self.paused {
                    log(tr!("Pausiert, es wird nichts geändert.", "Paused, so nothing changes."));
                    return;
                }
                if self.cfg.effective(&device, game.as_ref().map(|g| (g.id.as_str(), g.name.as_str()))).is_none() {
                    log(trf!("Kein eingeschaltetes Profil für „{device}“, es wird nichts geändert.", "No active profile for “{device}”, so nothing changes."));
                } else if let (ProgramPriority::Program, Some((p, _))) = (self.cfg.program_priority, self.cfg.program_profile(&self.running)) {
                    log(trf!("„{}“ läuft und hat Vorrang, der Stream ändert nichts.", "“{}” is running and comes first, so the stream changes nothing.", p.device));
                }
                self.reconcile();
            }
            SteamEvent::GameChanged(g) => {
                log(trf!("Spiel erkannt: „{}“ (App {}).", "Game detected: “{}” (app {}).", g.name, g.id));
                if let Some((_, game)) = self.stream.as_mut() {
                    *game = Some(g);
                }
                self.reconcile();
            }
            SteamEvent::StreamEnded { reason } => {
                log(trf!("Stream beendet ({reason}).", "Stream ended ({reason})."));
                self.stream = None;
                if self.active.as_ref().is_some_and(|a| a.for_device.is_some()) {
                    self.restore();
                }
                self.reconcile();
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

    /// Notes which watched programs run (only when program profiles exist).
    fn scan_programs(&mut self) {
        if !self.cfg.programs.iter().any(|p| p.enabled) {
            self.running.clear();
            return;
        }
        let Some(now) = self.scanner.running().cloned() else { return };
        let watched: Vec<String> = self.cfg.programs.iter().map(|p| p.device.trim().to_lowercase()).collect();
        let gone: Vec<String> = self.running.keys().filter(|n| !now.contains(*n)).cloned().collect();
        self.running.retain(|name, _| now.contains(name) && watched.contains(name));
        for name in watched {
            if now.contains(&name) && !self.running.contains_key(&name) {
                self.seen_counter += 1;
                self.running.insert(name.clone(), self.seen_counter);
                log(trf!("Programm gestartet: {name}", "Program started: {name}"));
            }
        }
        for name in gone {
            log(trf!("Programm beendet: {name}", "Program quit: {name}"));
        }
    }

    /// What should apply now: the stream's profile (game before device) or the
    /// profile of a running program, in the order chosen in the settings.
    fn wanted(&self) -> Option<Want> {
        let stream = self.stream.as_ref().and_then(|(device, game)| {
            self.cfg
                .effective(device, game.as_ref().map(|g| (g.id.as_str(), g.name.as_str())))
                .map(|(profile, key)| Want { profile, key, device: Some(device.clone()), program: None })
        });
        let program = self
            .cfg
            .program_profile(&self.running)
            .map(|(profile, key)| Want { program: Some(profile.device.trim().to_string()), profile, key, device: None });
        match self.cfg.program_priority {
            ProgramPriority::Steam => stream.or(program),
            ProgramPriority::Program => program.or(stream),
        }
    }

    /// Brings the display in line with `wanted()`. Paused: only undoes, never applies.
    /// A running test is left alone.
    fn reconcile(&mut self) {
        if self.test_until.is_some() {
            return;
        }
        let want = self.wanted();
        if want.as_ref().map(|w| &w.key) != self.hold_key.as_ref() {
            self.hold_key = None;
        }
        let current = self.active.as_ref().map(|a| a.key.clone());
        if current.is_some() && current.as_ref() == want.as_ref().map(|w| &w.key) {
            return;
        }
        let Some(w) = want.filter(|w| !self.paused && self.hold_key.as_ref() != Some(&w.key)) else {
            if self.active.is_some() && self.hold_key.is_none() {
                log(tr!("Kein Profil gilt mehr, die alte Anzeige kommt zurück.", "No profile applies any more; restoring the display."));
                self.restore();
            }
            return;
        };
        if self.active.is_some() {
            log(tr!("Profil wechselt, die vorherige Änderung wird zurückgenommen.", "Profile changes; undoing the previous change."));
            self.restore();
        }
        let who = if let Some(prog) = &w.program {
            trf!("Programmprofil „{prog}“", "program profile “{prog}”")
        } else if w.key.starts_with("game:") {
            trf!("Spielprofil „{}“", "game profile “{}”", w.profile.title())
        } else {
            trf!("Profil „{}“", "profile “{}”", w.profile.title())
        };
        log(trf!("{who} wird angewendet.", "Applying {who}."));
        self.last_error = None;
        let key = w.key.clone();
        match self.apply(&w.profile, w.key, w.device) {
            Ok(()) => {
                if let Some(exe) = &w.program {
                    self.move_program_windows(exe);
                }
                if let Some(a) = self.active.as_mut() {
                    a.program = w.program;
                }
            }
            Err(e) => {
                // Don't retry every second; try again once something else is wanted.
                self.hold_key = Some(key);
                self.fail(e);
            }
        }
    }

    /// Monitor and work area of the virtual display (stream or standby).
    fn virtual_target(&self) -> Option<(RECT, RECT)> {
        let bounds = match &self.active {
            Some(Active { kind: Kind::Virtual { bounds, .. }, .. }) => *bounds,
            _ => display::find_display(&self.standby.as_ref()?.device).filter(|d| d.attached)?.rect(),
        };
        display::work_area_at(bounds.left + bounds.width() / 2, bounds.top + bounds.height() / 2)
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
                log(tr!("Fenster auf den virtuellen Bildschirm verschoben.", "Moved a window to the virtual display."));
            }
        }
    }

    /// Virtual display with "move windows": the program's open windows go there.
    fn move_program_windows(&mut self, exe: &str) {
        let wants = matches!(&self.active, Some(Active { profile, kind: Kind::Virtual { .. }, .. }) if profile.virt_move_windows);
        if !wants {
            return;
        }
        let now = Instant::now();
        for h in crate::programs::windows_of(exe) {
            self.pending_moves.push((now + Duration::from_millis(800), h));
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
            Kind::Virtual { device, bounds, .. } => {
                let mode = display::best_mode(device, want).unwrap_or(want);
                let r = display::stage(device, Some(mode), None, false).and_then(|_| display::commit());
                if r.is_ok() {
                    thread::sleep(Duration::from_millis(500));
                    if let Some(d) = display::find_display(device) {
                        *bounds = d.rect();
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
                // An open preview follows the new size on the next poll (`sync_viewer`).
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
        self.active = Some(Active::new(p, for_device, summary, Kind::Resolution { device: d.device.clone(), monitor_name: d.monitor_name.clone() }));
        Ok(())
    }

    fn apply_virtual(&mut self, p: &Profile, for_device: Option<String>) -> Result<(), String> {
        let layout: Vec<DisplayInfo> = display::list_displays(false);
        let host_device = layout.iter().find(|d| d.primary).map(|d| d.device.clone()).unwrap_or_default();
        RestoreState::Virtual { layout: layout.clone(), virtual_device: None, detach_after: false }.save()?;

        let mut vdd: Option<(ParsecVdd, u32)> = None;
        let vdev = match p.virt_source {
            VirtualSource::Parsec => match self.standby_display() {
                // The standby display is already there: use it, and leave it in place afterwards.
                Some(d) => d,
                None => {
                    let (v, idx, d) = add_parsec_display(&layout).inspect_err(|_| RestoreState::clear())?;
                    vdd = Some((v, idx));
                    d
                }
            },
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

        // Read the displays again: a monitor switched off a moment ago is gone by now,
        // and Windows rejects any change to it.
        let others: Vec<DisplayInfo> = display::list_displays(false)
            .into_iter()
            .filter(|d| d.width > 0 && !d.device.eq_ignore_ascii_case(&vdev.device))
            .collect();
        let right_edge = others.iter().map(|d| d.x + d.width as i32).max().unwrap_or(0);
        let result = (|| -> Result<(), String> {
            if p.virt_primary {
                // Virtual display at (0,0) as the main display, the others to its left.
                // A real monitor Windows won't move (switching off right now) is skipped:
                // the virtual display is what matters.
                display::stage(&vdev.device, Some(mode), Some((0, 0)), true)?;
                for d in &others {
                    if let Err(e) = display::stage(&d.device, None, Some((d.x - right_edge, d.y)), false) {
                        log(trf!("{} übersprungen: {e}", "Skipped {}: {e}", d.short_device()));
                    }
                }
            } else {
                display::stage(&vdev.device, Some(mode), Some((right_edge, 0)), false)?;
            }
            display::commit()
        })();
        if let Err(e) = result {
            let _ = display::restore_layout(&layout, Some(&vdev.device));
            if let Some((v, idx)) = vdd {
                if let Err(e) = v.remove_display(idx) {
                    log(trf!("Fehler beim Entfernen des virtuellen Bildschirms: {e}", "Error removing the virtual display: {e}"));
                }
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
        self.active = Some(Active::new(p, for_device, summary, Kind::Virtual { vdd, device: vdev.device.clone(), bounds, host_device }));
        if p.virt_viewer && self.viewer.is_none() {
            self.viewer_auto = true;
            self.open_viewer();
        }
        Ok(())
    }

    /// The display the preview shows: the stream's virtual display, else the
    /// standby one. Returns its device, current rectangle and the display the
    /// preview belongs on.
    fn viewer_target(&self) -> Option<(String, RECT, String)> {
        if let Some(Active { kind: Kind::Virtual { device, bounds, host_device, .. }, .. }) = &self.active {
            return Some((device.clone(), *bounds, host_device.clone()));
        }
        let sb = self.standby.as_ref()?;
        let home = self.cfg.home.as_ref().map(|h| h.monitor_device.clone()).unwrap_or_default();
        let d = display::find_display(&sb.device).filter(|d| d.attached)?;
        Some((sb.device.clone(), d.rect(), home))
    }

    fn open_viewer(&mut self) {
        let Some((device, rect, host_device)) = self.viewer_target() else {
            log(tr!("Vorschau: Kein virtueller Bildschirm aktiv.", "Preview: no virtual display is active."));
            return;
        };
        if self.viewer.as_ref().is_some_and(|v| v.is_open() && v.src() == rect) {
            return;
        }
        self.close_viewer_window();
        // Open the preview on the real (previously main) display. If that is
        // switched off, `sync_viewer` moves it there once it is back.
        let host = viewer_host(&host_device, &device).unwrap_or(rect);
        let work = display::work_area_at(host.left + host.width() / 2, host.top + host.height() / 2).map(|(_, w)| w).unwrap_or(host);
        self.viewer = Some(Viewer::open(rect, work, self.cfg.viewer_fps));
    }

    fn close_viewer_window(&mut self) {
        if let Some(v) = self.viewer.take() {
            v.close();
        }
    }

    fn close_viewer(&mut self) {
        self.close_viewer_window();
        self.viewer_auto = false;
    }

    /// Once a second while the preview is open: close it when its display is
    /// gone, reopen it when the display moved or changed size, and get it off the
    /// streamed display (only the remote device shows that, e.g. when the real
    /// monitor was off while the preview opened).
    fn sync_viewer(&mut self) {
        let Some(v) = &self.viewer else { return };
        if !v.is_open() {
            self.close_viewer(); // closed by the user
            return;
        }
        let Some((device, rect, host_device)) = self.viewer_target() else {
            self.close_viewer();
            return;
        };
        if v.src() != rect {
            self.open_viewer();
            return;
        }
        let Some(hwnd) = v.hwnd() else { return };
        if winutil::monitor_rect_of_window(hwnd) != Some(rect) {
            return;
        }
        if let Some(host) = viewer_host(&host_device, &device) {
            let work = display::work_area_at(host.left + host.width() / 2, host.top + host.height() / 2).map(|(_, w)| w).unwrap_or(host);
            if winutil::move_window_to(hwnd, host, work) {
                log(tr!("Vorschau auf den echten Bildschirm verschoben.", "Moved the preview to the real display."));
            }
        }
    }

    // ------------------------------------------------------------- standby

    /// The standby display, if it exists and is switched on.
    fn standby_display(&self) -> Option<DisplayInfo> {
        display::find_display(&self.standby.as_ref()?.device).filter(|d| d.attached)
    }

    fn standby_in_use(&self) -> bool {
        match (&self.standby, &self.active) {
            (Some(sb), Some(Active { kind: Kind::Virtual { device, .. }, .. })) => device.eq_ignore_ascii_case(&sb.device),
            _ => false,
        }
    }

    /// Creates, changes or removes the standby display to match the settings.
    /// Leaves it alone while a stream uses it; `restore` calls this again.
    fn sync_standby(&mut self) {
        // Screenshot/test copies must never add a display to the real PC.
        let test_copy = std::env::var_os("SPSC_PAGE").is_some();
        let want = self.cfg.standby_virtual && !test_copy && !self.paused;
        if self.standby_in_use() {
            return;
        }
        let mode = Mode { width: self.cfg.standby_width, height: self.cfg.standby_height, hz: self.cfg.standby_hz };
        match &mut self.standby {
            Some(_) if !want => self.remove_standby(),
            Some(sb) if sb.mode != mode => {
                let m = display::best_mode(&sb.device, mode).unwrap_or(mode);
                match display::stage(&sb.device, Some(m), None, false).and_then(|_| display::commit()) {
                    Ok(()) => {
                        sb.mode = mode;
                        log(trf!("Virtueller Bildschirm im Leerlauf: jetzt {m}.", "Standby virtual display: now {m}."));
                    }
                    Err(e) => log(trf!("Virtueller Bildschirm im Leerlauf: {e}", "Standby virtual display: {e}")),
                }
            }
            Some(_) => {}
            None if want && self.standby_failed != Some((mode.width, mode.height, mode.hz)) => {
                if !parsec::is_installed() {
                    log(tr!("Virtueller Bildschirm im Leerlauf: Der Treiber Parsec VDD fehlt.", "Standby virtual display: the Parsec VDD driver is missing."));
                    self.standby_failed = Some((mode.width, mode.height, mode.hz));
                    return;
                }
                match create_standby(mode) {
                    Ok(sb) => {
                        self.standby_failed = None;
                        log(trf!("Virtueller Bildschirm im Leerlauf angelegt: {} ({}).", "Standby virtual display added: {} ({}).", sb.mode, sb.device.trim_start_matches("\\\\.\\")));
                        self.standby = Some(sb);
                    }
                    Err(e) => {
                        self.standby_failed = Some((mode.width, mode.height, mode.hz));
                        log(trf!("Virtueller Bildschirm im Leerlauf: {e}", "Standby virtual display: {e}"));
                    }
                }
            }
            None => {}
        }
    }

    fn remove_standby(&mut self) {
        let Some(sb) = self.standby.take() else { return };
        if self.viewer.is_some() && self.active.is_none() {
            self.close_viewer();
        }
        // Back to the normal layout first if the standby display was the main one.
        if let (true, Some(layout)) = (sb.primary, &sb.on_layout) {
            let _ = display::restore_layout(layout, None);
        }
        if let Err(e) = sb.vdd.remove_display(sb.idx) {
            log(trf!("Fehler beim Entfernen des virtuellen Bildschirms: {e}", "Error removing the virtual display: {e}"));
        }
        log(tr!("Virtueller Bildschirm im Leerlauf entfernt.", "Standby virtual display removed."));
    }

    /// While idle: the standby display becomes the main display when the real
    /// monitor is switched off, and gives that role back when it is on again.
    /// Needs the same answer twice in a row (about 4 s), so a monitor waking up
    /// slowly doesn't make the layout flip back and forth.
    fn follow_monitor(&mut self) {
        if self.active.is_some() || !self.cfg.standby_primary_when_off {
            return;
        }
        match &mut self.standby {
            Some(sb) if Instant::now() >= sb.next_check => sb.next_check = Instant::now() + Duration::from_secs(2),
            _ => return,
        }
        let displays = display::list_displays(false);
        let home_id = self.cfg.home.as_ref().map(|h| h.monitor_id.as_str()).filter(|id| !id.is_empty());
        let monitor_on = displays.iter().any(|d| {
            !d.is_parsec() && d.width > 0 && match home_id {
                Some(id) => d.monitor_id == id,
                None => !d.monitor_id.is_empty(),
            }
        });
        let sb = self.standby.as_mut().expect("checked above");
        if monitor_on && !sb.primary {
            sb.on_layout = Some(displays); // normal state: remember it
            sb.flips = 0;
            return;
        }
        if !monitor_on && sb.primary {
            sb.flips = 0;
            return;
        }
        sb.flips += 1;
        if sb.flips < 2 {
            return;
        }
        sb.flips = 0;
        if !monitor_on {
            let others: Vec<&DisplayInfo> = displays.iter().filter(|d| d.width > 0 && !d.device.eq_ignore_ascii_case(&sb.device)).collect();
            let right_edge = others.iter().map(|d| d.x + d.width as i32).max().unwrap_or(0);
            let result = (|| -> Result<(), String> {
                display::stage(&sb.device, None, Some((0, 0)), true)?;
                for d in &others {
                    // The monitor that just went off may refuse; the virtual display matters.
                    let _ = display::stage(&d.device, None, Some((d.x - right_edge, d.y)), false);
                }
                display::commit()
            })();
            match result {
                Ok(()) => {
                    sb.primary = true;
                    log(tr!("Monitor aus: Der virtuelle Bildschirm ist jetzt Hauptbildschirm.", "Monitor off: the virtual display is now the main display."));
                }
                Err(e) => log(trf!("Monitor aus, Umstellen fehlgeschlagen: {e}", "Monitor off, couldn't switch: {e}")),
            }
        } else {
            sb.primary = false;
            let result = match &sb.on_layout {
                Some(layout) => display::restore_layout(layout, None),
                None => Ok(()),
            };
            match result {
                Ok(()) => log(tr!("Monitor wieder an: Er ist wieder Hauptbildschirm.", "Monitor on again: it is the main display again.")),
                Err(e) => log(trf!("Monitor wieder an, Umstellen fehlgeschlagen: {e}", "Monitor on again, couldn't switch back: {e}")),
            }
        }
    }

    // ---------------------------------------------------------------- restore

    fn restore(&mut self) {
        self.pending_moves.clear();
        let active = self.active.take();
        let state = RestoreState::load();
        let (mut vdd, mut virt_device) = (None, None);
        if let Some(a) = active {
            if let Kind::Virtual { vdd: v, device, .. } = a.kind {
                // A preview the profile opened ends with the stream; one opened
                // by hand stays while the standby display is there.
                if self.viewer_auto || self.standby.is_none() {
                    self.close_viewer();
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
        // Settings may have changed while the stream used the standby display.
        self.sync_standby();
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

/// Where the preview belongs: the display that was the main one before, or else
/// any other switched-on display that isn't virtual. `None` if there is none.
fn viewer_host(host_device: &str, virtual_device: &str) -> Option<RECT> {
    let displays: Vec<DisplayInfo> = display::list_displays(true)
        .into_iter()
        .filter(|d| d.attached && d.width > 0 && !d.device.eq_ignore_ascii_case(virtual_device))
        .collect();
    displays
        .iter()
        .find(|d| d.device.eq_ignore_ascii_case(host_device) && !d.is_parsec())
        .or_else(|| displays.iter().find(|d| !d.is_parsec()))
        .map(|d| d.rect())
}

/// Adds a Parsec virtual display and waits until Windows shows it.
/// With every monitor off, Windows keeps the desktop on an output without a
/// monitor (shown as "Unknown display"). The new Parsec display can take over
/// exactly that output, so an output only counts as taken if it has a monitor.
fn add_parsec_display(layout: &[DisplayInfo]) -> Result<(ParsecVdd, u32, DisplayInfo), String> {
    let v = ParsecVdd::open()?;
    let idx = v.add_display()?;
    let found = wait_for(Duration::from_secs(8), || {
        display::list_displays(true)
            .into_iter()
            .find(|d| d.is_parsec() && !d.monitor_id.is_empty() && !layout.iter().any(|l| l.device == d.device && !l.monitor_id.is_empty()))
    });
    match found {
        Some(d) => Ok((v, idx, d)),
        None => {
            let _ = v.remove_display(idx);
            Err(tr!("Der virtuelle Bildschirm ist nicht erschienen", "The virtual display didn't show up").into())
        }
    }
}

/// The standby display: added as an extra display to the right of the others.
fn create_standby(want: Mode) -> Result<Standby, String> {
    let layout = display::list_displays(false);
    let (vdd, idx, d) = add_parsec_display(&layout)?;
    let mode = display::best_mode(&d.device, want).unwrap_or(want);
    let right_edge = layout.iter().filter(|l| l.width > 0).map(|l| l.x + l.width as i32).max().unwrap_or(0);
    if let Err(e) = display::stage(&d.device, Some(mode), Some((right_edge, 0)), false).and_then(|_| display::commit()) {
        let _ = vdd.remove_display(idx);
        return Err(e);
    }
    Ok(Standby { vdd, idx, device: d.device, mode: want, on_layout: None, primary: false, flips: 0, next_check: Instant::now() })
}
