// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings, device and game profiles, and the restore state.

use crate::display::DisplayInfo;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Profile name that covers every device without a profile of its own.
pub const FALLBACK: &str = "*";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ProfileMode {
    /// Change the resolution of an existing monitor
    #[default]
    Resolution,
    /// Use a virtual display
    Virtual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VirtualSource {
    /// Parsec VDD creates the display only for the duration of the stream
    #[default]
    Parsec,
    /// Use an existing display (e.g. a virtual one or an HDMI dummy)
    Existing,
}

/// What wins when a Remote Play stream and a program profile both want something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgramPriority {
    Steam,
    Program,
}

/// Which program profile wins when several watched programs run at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProgramOrder {
    /// The one higher up in the list
    List,
    /// The one that was running first
    First,
    /// The one started last
    Last,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Device name as Steam reports it (e.g. "steamdeck") or [`FALLBACK`];
    /// for game profiles, the game's name
    pub device: String,
    /// Steam app id for game profiles (empty for device profiles and custom entries)
    pub app_id: String,
    pub enabled: bool,
    pub mode: ProfileMode,
    /// Follow the device's output size (otherwise use the fixed resolution)
    pub auto_res: bool,

    // "Change resolution" mode
    pub monitor_id: String,
    pub monitor_device: String,
    pub width: u32,
    pub height: u32,
    pub hz: u32,

    // Modus "Virtueller Bildschirm"
    pub virt_source: VirtualSource,
    pub virt_monitor_id: String,
    pub virt_monitor_device: String,
    pub virt_width: u32,
    pub virt_height: u32,
    pub virt_hz: u32,
    pub virt_primary: bool,
    pub virt_move_windows: bool,
    pub virt_viewer: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            device: String::new(),
            app_id: String::new(),
            enabled: false,
            mode: ProfileMode::Resolution,
            auto_res: false,
            monitor_id: String::new(),
            monitor_device: String::new(),
            width: 1920,
            height: 1080,
            hz: 60,
            virt_source: VirtualSource::Parsec,
            virt_monitor_id: String::new(),
            virt_monitor_device: String::new(),
            virt_width: 1280,
            virt_height: 800,
            virt_hz: 60,
            virt_primary: true,
            virt_move_windows: true,
            virt_viewer: true,
        }
    }
}

impl Profile {
    pub fn new(device: &str) -> Self {
        let mut p = Self { device: device.to_string(), ..Default::default() };
        // Sensible default for the Steam Deck (native 1280×800)
        if device.to_lowercase().contains("steamdeck") || device.to_lowercase().contains("steam deck") {
            p.width = 1280;
            p.height = 800;
        }
        p
    }

    /// New program profile (enabled by default): current main display size at 60 Hz.
    pub fn new_program(exe: &str) -> Self {
        let mut p = Self { device: exe.trim().to_string(), enabled: true, ..Default::default() };
        if let Some(d) = crate::display::primary_display().filter(|d| d.width > 0 && !d.is_parsec()) {
            p.width = d.width;
            p.height = d.height;
        }
        p
    }

    /// Unique key of a program profile ("prog:obs64.exe")
    pub fn program_key(&self) -> String {
        format!("prog:{}", self.device.trim().to_lowercase())
    }

    /// New game profile (enabled by default).
    pub fn new_game(app_id: &str, name: &str) -> Self {
        Self { device: name.to_string(), app_id: app_id.to_string(), enabled: true, ..Default::default() }
    }

    /// Unique key ("dev:steamdeck" or "game:2561580")
    pub fn key(&self, is_game: bool) -> String {
        if is_game {
            if self.app_id.is_empty() {
                format!("game:{}", self.device.to_lowercase())
            } else {
                format!("game:{}", self.app_id)
            }
        } else {
            format!("dev:{}", self.device.to_lowercase())
        }
    }

    /// Copy with the size the device currently outputs (if auto_res is on and the size is known).
    pub fn with_client_size(&self, size: Option<(u32, u32)>) -> Profile {
        let mut p = self.clone();
        if let (true, Some((w, h))) = (p.auto_res, size) {
            match p.mode {
                ProfileMode::Resolution => {
                    p.width = w;
                    p.height = h;
                }
                ProfileMode::Virtual => {
                    p.virt_width = w;
                    p.virt_height = h;
                }
            }
        }
        p
    }

    /// Target size of this profile (width, height).
    pub fn target_size(&self) -> (u32, u32) {
        match self.mode {
            ProfileMode::Resolution => (self.width, self.height),
            ProfileMode::Virtual => (self.virt_width, self.virt_height),
        }
    }

    pub fn is_fallback(&self) -> bool {
        self.device == FALLBACK
    }

    pub fn title(&self) -> String {
        if self.is_fallback() {
            tr!("Alle anderen Geräte", "All other devices").into()
        } else {
            self.device.clone()
        }
    }

    pub fn summary(&self) -> String {
        if !self.enabled {
            return tr!("Aus", "Off").into();
        }
        match (self.mode, self.auto_res) {
            (ProfileMode::Resolution, true) => tr!("Auflösung wie das Gerät", "Resolution matches device").into(),
            (ProfileMode::Virtual, true) => tr!("Virtuell, wie das Gerät", "Virtual, matches device").into(),
            (ProfileMode::Resolution, false) => trf!("Auflösung {} × {}", "Resolution {} × {}", self.width, self.height),
            (ProfileMode::Virtual, false) => trf!("Virtuell {} × {}", "Virtual {} × {}", self.virt_width, self.virt_height),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub profiles: Vec<Profile>,
    /// Game profiles: take priority over device profiles
    pub games: Vec<Profile>,
    /// Program profiles: `device` holds the .exe file name; always "change resolution"
    pub programs: Vec<Profile>,
    /// Stream or program first, when both want something
    pub program_priority: ProgramPriority,
    /// Which program wins when several run at once
    pub program_order: ProgramOrder,
    pub start_minimized: bool,
    pub viewer_fps: u32,
    pub hotkey_enabled: bool,
    /// Welcome screen already shown
    pub onboarded: bool,
    /// The owner's normal display setting, detected once on first start
    pub home: Option<HomeDisplay>,
    /// After a stream, always return to `home` instead of the mode saved before the stream
    pub home_fixed: bool,
    /// Look for new versions on GitHub (once a day)
    pub update_check: bool,
    /// Install new versions without asking (never during a stream)
    pub update_auto_install: bool,
    /// Version the user chose to skip
    pub update_skipped: String,
    /// Windows notifications (new version, after an update)
    pub notify_toast: bool,
    /// Green dot on the tray icon while an update is waiting
    pub notify_tray_dot: bool,
    /// Notices in the window (banner, status card, dot at Settings)
    pub notify_in_app: bool,
    /// Version that ran last time; a lower one means we were just updated
    pub last_version: String,
    /// First start (Unix seconds, 0 = not known yet)
    pub first_start: u64,
    /// The one-time "buy me a coffee" question was answered
    pub coffee_asked: bool,
    /// Keep a Parsec virtual display while the app runs (not only during streams)
    pub standby_virtual: bool,
    pub standby_width: u32,
    pub standby_height: u32,
    pub standby_hz: u32,
    /// The standby display becomes the main display while the real monitor is off
    pub standby_primary_when_off: bool,
}

/// Fixed resolution the monitor returns to after every stream.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeDisplay {
    pub monitor_id: String,
    pub monitor_device: String,
    pub monitor_name: String,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

impl HomeDisplay {
    pub fn from_display(d: &crate::display::DisplayInfo) -> Self {
        Self {
            monitor_id: d.monitor_id.clone(),
            monitor_device: d.device.clone(),
            monitor_name: d.monitor_name.clone(),
            width: d.width,
            height: d.height,
            hz: d.hz,
        }
    }

    pub fn mode(&self) -> crate::display::Mode {
        crate::display::Mode { width: self.width, height: self.height, hz: self.hz }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            profiles: vec![Profile::new(FALLBACK)],
            games: Vec::new(),
            programs: Vec::new(),
            program_priority: ProgramPriority::Steam,
            program_order: ProgramOrder::List,
            start_minimized: false,
            viewer_fps: 30,
            hotkey_enabled: true,
            onboarded: false,
            home: None,
            home_fixed: true,
            update_check: true,
            update_auto_install: true,
            update_skipped: String::new(),
            notify_toast: true,
            notify_tray_dot: true,
            notify_in_app: true,
            last_version: String::new(),
            first_start: 0,
            coffee_asked: false,
            standby_virtual: false,
            standby_width: 1920,
            standby_height: 1080,
            standby_hz: 60,
            standby_primary_when_off: true,
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let mut cfg: Config = fs::read_to_string(config_path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if !cfg.profiles.iter().any(|p| p.is_fallback()) {
            cfg.profiles.insert(0, Profile::new(FALLBACK));
        }
        cfg.viewer_fps = cfg.viewer_fps.clamp(5, 60);
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&config_path(), &s)
    }

    /// Effective profile: an enabled game profile first, then the device profile,
    /// then "All other devices". Returns the profile and its key.
    pub fn effective(&self, device: &str, game: Option<(&str, &str)>) -> Option<(Profile, String)> {
        if let Some((id, name)) = game {
            let hit = self.games.iter().find(|g| {
                g.enabled
                    && ((!g.app_id.is_empty() && g.app_id == id)
                        || (g.app_id.is_empty() && g.device.eq_ignore_ascii_case(name)))
            });
            if let Some(g) = hit {
                return Some((g.clone(), g.key(true)));
            }
        }
        self.profile_for(device).map(|p| (p.clone(), p.key(false)))
    }

    /// Profile of the running program that wins, by the chosen rule. `running` maps the
    /// lowercase .exe name to the order it was first seen in (higher = started later).
    pub fn program_profile(&self, running: &std::collections::HashMap<String, u64>) -> Option<(Profile, String)> {
        let mut live = self
            .programs
            .iter()
            .enumerate()
            .filter(|(_, p)| p.enabled && p.mode == ProfileMode::Resolution)
            .filter_map(|(i, p)| running.get(&p.device.trim().to_lowercase()).map(|seen| (i, *seen, p)));
        let hit = match self.program_order {
            ProgramOrder::List => live.next(),
            ProgramOrder::First => live.min_by_key(|(i, seen, _)| (*seen, *i)),
            ProgramOrder::Last => live.max_by_key(|(i, seen, _)| (*seen, std::cmp::Reverse(*i))),
        };
        hit.map(|(_, _, p)| (p.clone(), p.program_key()))
    }

    pub fn has_program(&self, exe: &str) -> bool {
        self.programs.iter().any(|p| p.device.trim().eq_ignore_ascii_case(exe.trim()))
    }

    pub fn has_game(&self, app_id: &str, name: &str) -> bool {
        self.games.iter().any(|g| {
            (!app_id.is_empty() && g.app_id == app_id) || (app_id.is_empty() && g.device.eq_ignore_ascii_case(name))
        })
    }

    /// Matching enabled profile for a device (name compared case-insensitively).
    pub fn profile_for(&self, device: &str) -> Option<&Profile> {
        if let Some(p) = self.profiles.iter().find(|p| !p.is_fallback() && p.device.eq_ignore_ascii_case(device)) {
            return if p.enabled { Some(p) } else { None };
        }
        self.profiles.iter().find(|p| p.is_fallback() && p.enabled)
    }

    /// The fixed display setting to restore, if that option is on.
    pub fn fixed_home(&self) -> Option<&HomeDisplay> {
        self.home.as_ref().filter(|_| self.home_fixed)
    }

    /// Records the current main display as the normal setting (first start only).
    /// Returns `true` when something was recorded.
    pub fn detect_home(&mut self) -> bool {
        if self.home.is_some() || RestoreState::load().is_some() {
            return false;
        }
        match crate::display::primary_display() {
            Some(d) if d.width > 0 && !d.is_parsec() => {
                self.home = Some(HomeDisplay::from_display(&d));
                true
            }
            _ => false,
        }
    }

    pub fn update_settings(&self) -> crate::updater::Settings {
        crate::updater::Settings {
            check: self.update_check,
            auto_install: self.update_auto_install,
            skipped: self.update_skipped.clone(),
            toast: self.notify_toast,
            tray_dot: self.notify_tray_dot,
        }
    }

    pub fn has_device(&self, device: &str) -> bool {
        self.profiles.iter().any(|p| p.device.eq_ignore_ascii_case(device))
    }
}

/// What has to be undone on restore. Written to disk before every change
/// so the app can still restore cleanly after a crash or restart.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RestoreState {
    Resolution {
        device: String,
        width: u32,
        height: u32,
        hz: u32,
    },
    Virtual {
        layout: Vec<DisplayInfo>,
        /// Device name of the virtual display, once known
        virtual_device: Option<String>,
        /// The display was off before and gets switched off again afterwards
        detach_after: bool,
    },
}

impl RestoreState {
    pub fn load() -> Option<Self> {
        fs::read_to_string(state_path()).ok().and_then(|s| serde_json::from_str(&s).ok())
    }

    pub fn save(&self) -> Result<(), String> {
        let s = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&state_path(), &s)
    }

    pub fn clear() {
        let _ = fs::remove_file(state_path());
    }
}

pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("SteamPlay Screen Changer");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.json")
}

pub fn state_path() -> PathBuf {
    app_dir().join("restore_state.json")
}

pub fn log_path() -> PathBuf {
    app_dir().join("log.txt")
}

fn write_atomic(path: &PathBuf, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

// --- Autostart (HKCU\...\Run) --------------------------------------------------------

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "SteamPlay Screen Changer";

pub fn autostart_enabled() -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .and_then(|k| k.get_value::<String, _>(RUN_VALUE))
        .is_ok()
}

pub fn set_autostart(on: bool) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)
        .map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_value(RUN_VALUE, &format!("\"{}\" --tray", exe.display())).map_err(|e| e.to_string())
    } else {
        match key.delete_value(RUN_VALUE) {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod program_tests {
    use super::*;
    use std::collections::HashMap;

    fn cfg(order: ProgramOrder) -> Config {
        let mut c = Config { program_order: order, ..Default::default() };
        for name in ["obs64.exe", "Game.exe", "off.exe"] {
            let mut p = Profile { device: name.into(), enabled: true, ..Default::default() };
            p.hz = 60;
            c.programs.push(p);
        }
        c.programs[2].enabled = false;
        c
    }

    #[test]
    fn program_rules() {
        // game.exe started first, obs64.exe second; off.exe runs but is switched off
        let running: HashMap<String, u64> = [("game.exe".into(), 1), ("obs64.exe".into(), 2), ("off.exe".into(), 3)].into();
        let pick = |o| cfg(o).program_profile(&running).map(|(_, k)| k);
        assert_eq!(pick(ProgramOrder::List).as_deref(), Some("prog:obs64.exe"));
        assert_eq!(pick(ProgramOrder::First).as_deref(), Some("prog:game.exe"));
        assert_eq!(pick(ProgramOrder::Last).as_deref(), Some("prog:obs64.exe"));
        let only_off: HashMap<String, u64> = [("off.exe".into(), 1)].into();
        assert_eq!(cfg(ProgramOrder::List).program_profile(&only_off), None);
        assert_eq!(cfg(ProgramOrder::List).program_profile(&HashMap::new()), None);
    }

    #[test]
    fn old_config_gets_program_defaults() {
        let c: Config = serde_json::from_str("{}").unwrap();
        assert!(c.programs.is_empty());
        assert_eq!(c.program_priority, ProgramPriority::Steam);
        assert_eq!(c.program_order, ProgramOrder::List);
        // The standby display is opt-in.
        assert!(!c.standby_virtual);
        assert_eq!((c.standby_width, c.standby_height, c.standby_hz), (1920, 1080, 60));
        assert!(c.standby_primary_when_off);
    }
}
