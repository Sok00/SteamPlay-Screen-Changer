// SPDX-License-Identifier: GPL-3.0-or-later
//! Detects Steam Remote Play sessions from Steam's log files and the
//! streaming port (UDP 27031).
//!
//! Signals (from `logs/streaming_log.txt`):
//! * `Streaming started to <device> at <IP>:<port>`    → stream starts
//! * `Streaming initialized and listening on port <N>` → streaming port
//! * `Switching video stream from X to NONE`           → video stopped (possible end)
//! * `Adding window <HWND> (…) for process <PID>`      → game window
//! * `Game: <name> (<AppID>)`, `Adding process … for gameID <AppID>` → running game
//!
//! The stream counts as ended when the streaming port closes, the video
//! stays at NONE for more than a few seconds, or Steam exits.

use crate::ffi::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const DEFAULT_PORT: u16 = 27031;
const VIDEO_NONE_GRACE: Duration = Duration::from_secs(8);

#[derive(Debug, Clone)]
pub enum SteamEvent {
    StreamStarted { device: String, ip: String, game: Option<GameRef> },
    StreamEnded { reason: String },
    GameChanged(GameRef),
    /// The device now outputs at this size (e.g. 1280×800 handheld, 1920×1080 on a TV)
    ClientOutput(u32, u32),
    GameWindow(isize),
    DeviceSeen(String),
}

struct LogTail {
    path: PathBuf,
    offset: u64,
    partial: String,
}

impl LogTail {
    fn new(path: PathBuf) -> Self {
        Self { path, offset: 0, partial: String::new() }
    }

    /// Reads the last `max_bytes` and moves the read position to the end.
    fn read_tail(&mut self, max_bytes: u64) -> Vec<String> {
        let Ok(mut f) = File::open(&self.path) else { return Vec::new() };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let start = len.saturating_sub(max_bytes);
        let mut buf = Vec::new();
        if f.seek(SeekFrom::Start(start)).is_err() || f.read_to_end(&mut buf).is_err() {
            return Vec::new();
        }
        self.offset = start + buf.len() as u64;
        let text = String::from_utf8_lossy(&buf);
        let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
        if start > 0 && !lines.is_empty() {
            lines.remove(0); // the first line may be cut off
        }
        self.partial.clear();
        lines
    }

    /// Returns new, complete lines.
    fn read_new(&mut self) -> Vec<String> {
        let Ok(mut f) = File::open(&self.path) else { return Vec::new() };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.offset {
            // the file was recreated
            self.offset = 0;
            self.partial.clear();
        }
        if len == self.offset {
            return Vec::new();
        }
        let mut buf = Vec::new();
        if f.seek(SeekFrom::Start(self.offset)).is_err() || f.read_to_end(&mut buf).is_err() {
            return Vec::new();
        }
        self.offset += buf.len() as u64;
        self.partial.push_str(&String::from_utf8_lossy(&buf));
        let mut lines = Vec::new();
        while let Some(pos) = self.partial.find('\n') {
            let line: String = self.partial.drain(..=pos).collect();
            lines.push(line.trim_end_matches(['\r', '\n']).to_string());
        }
        lines
    }
}

/// Strips the timestamps "[2026-12-17 11:27:37][528556.300072] ".
fn strip_prefix(line: &str) -> &str {
    let mut s = line;
    while s.starts_with('[') {
        match s.find(']') {
            Some(p) => s = s[p + 1..].trim_start(),
            None => break,
        }
    }
    s
}

fn parse_started(msg: &str) -> Option<(String, String)> {
    let rest = msg.strip_prefix("Streaming started to ")?;
    let at = rest.rfind(" at ")?;
    let device = rest[..at].trim().to_string();
    let addr = rest[at + 4..].split(',').next().unwrap_or("").trim();
    let ip = match addr.rfind(':') {
        Some(p) => addr[..p].to_string(),
        None => addr.to_string(),
    };
    Some((device, ip))
}

fn parse_device_from_remote(msg: &str) -> Option<String> {
    // "Received broadcast message from client 680… (steamdeck): …"
    // "Client 680… (steamdeck) connected via direct connection"
    let lower = msg.to_ascii_lowercase();
    let p = lower.find("client ")?;
    let rest = &msg[p + 7..];
    let open = rest.find('(')?;
    let close = rest[open..].find(')')? + open;
    let id = rest[..open].trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let name = rest[open + 1..close].trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

pub fn steam_dir() -> Option<PathBuf> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let k = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam").ok()?;
    let p: String = k.get_value("SteamPath").ok()?;
    let path = PathBuf::from(p.replace('/', "\\"));
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

pub fn steam_running() -> bool {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return true; // when in doubt, assume Steam is running
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = false;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                if from_wide(&pe.szExeFile).eq_ignore_ascii_case("steam.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

/// Is the UDP port open on this PC (IPv4 or IPv6)?
pub fn udp_port_open(port: u16) -> bool {
    fn check(af: u32, row_size: usize, port_offset: usize, port: u16) -> bool {
        unsafe {
            let mut size = 0u32;
            GetExtendedUdpTable(std::ptr::null_mut(), &mut size, 0, af, UDP_TABLE_OWNER_PID, 0);
            if size == 0 {
                return false;
            }
            let mut buf = vec![0u8; size as usize + 256];
            size = buf.len() as u32;
            if GetExtendedUdpTable(buf.as_mut_ptr() as *mut _, &mut size, 0, af, UDP_TABLE_OWNER_PID, 0) != 0 {
                return false;
            }
            let n = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
            for i in 0..n {
                let off = 4 + i * row_size + port_offset;
                if off + 4 > buf.len() {
                    break;
                }
                // the port is in network byte order in the low 16 bits
                let p = u16::from_be_bytes([buf[off], buf[off + 1]]);
                if p == port {
                    return true;
                }
            }
            false
        }
    }
    // MIB_UDPROW_OWNER_PID: addr(4) port(4) pid(4)
    // MIB_UDP6ROW_OWNER_PID: addr(16) scope(4) port(4) pid(4)
    check(AF_INET, 12, 4, port) || check(AF_INET6, 28, 20, port)
}

/// A Steam game or app (app id + name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameRef {
    pub id: String,
    pub name: String,
}

/// "Horizon Zero Dawn™ Remastered (2561580)" -> (name, id)
fn parse_game_line(msg: &str) -> Option<(String, String)> {
    let rest = msg.strip_prefix("Game: ")?;
    let open = rest.rfind('(')?;
    let close = rest.rfind(')')?;
    if close < open {
        return None;
    }
    let id = rest[open + 1..close].trim();
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((rest[..open].trim().to_string(), id.to_string()))
}

/// "CLIENT: Video size: 1920x804, output size: 1280x800, …" -> (1280, 800)
fn parse_client_output(msg: &str) -> Option<(u32, u32)> {
    if !msg.starts_with("CLIENT: Video size:") {
        return None;
    }
    let rest = &msg[msg.find("output size: ")? + 13..];
    let dims = rest.split(',').next()?.trim();
    let (w, h) = dims.split_once('x')?;
    let (w, h) = (w.trim().parse().ok()?, h.trim().parse().ok()?);
    if w >= 320 && h >= 200 {
        Some((w, h))
    } else {
        None
    }
}

/// Most frequent value of a burst; on a tie, the latest one.
fn settle(burst: &[(u32, u32)]) -> Option<(u32, u32)> {
    let mut best: Option<((u32, u32), usize)> = None;
    for v in burst.iter().rev() {
        let n = burst.iter().filter(|x| *x == v).count();
        if best.is_none_or(|(_, bn)| n > bn) {
            best = Some((*v, n));
        }
    }
    best.map(|b| b.0)
}

/// "Adding process 18500 for gameID 2561580" -> "2561580"
fn parse_adding_process(msg: &str) -> Option<String> {
    let rest = msg.strip_prefix("Adding process ")?;
    let id = rest.rsplit("for gameID ").next()?.trim();
    if rest.contains("for gameID ") && !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
        Some(id.to_string())
    } else {
        None
    }
}

fn vdf_value(line: &str, key: &str) -> Option<String> {
    let t = line.trim();
    let quoted = format!("\"{key}\"");
    if !t.to_ascii_lowercase().starts_with(&quoted) {
        return None;
    }
    let rest = t[quoted.len()..].trim();
    let v = rest.strip_prefix('"')?.strip_suffix('"')?;
    Some(v.replace("\\\\", "\\"))
}

/// All installed Steam games (app id, name), sorted by name.
pub fn installed_games(steam: &std::path::Path) -> Vec<(String, String)> {
    let mut libs = vec![steam.to_path_buf()];
    if let Ok(text) = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")) {
        for line in text.lines() {
            if let Some(p) = vdf_value(line, "path") {
                let p = PathBuf::from(p);
                if !libs.iter().any(|l| l.to_string_lossy().eq_ignore_ascii_case(&p.to_string_lossy())) {
                    libs.push(p);
                }
            }
        }
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for lib in libs {
        let Ok(entries) = std::fs::read_dir(lib.join("steamapps")) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            let (mut id, mut title) = (None, None);
            for line in text.lines() {
                if id.is_none() {
                    id = vdf_value(line, "appid");
                }
                if title.is_none() {
                    title = vdf_value(line, "name");
                }
            }
            if let (Some(id), Some(title)) = (id, title) {
                let skip = ["Steamworks Common Redistributables", "Steam Linux Runtime", "Proton"];
                if skip.iter().any(|s| title.starts_with(s)) {
                    continue;
                }
                if !out.iter().any(|(i, _)| *i == id) {
                    out.push((id, title));
                }
            }
        }
    }
    out.sort_by_key(|a| a.1.to_lowercase());
    out
}

pub struct SteamWatcher {
    pub dir: Option<PathBuf>,
    stream_log: Option<LogTail>,
    remote_log: Option<LogTail>,
    pub active: bool,
    pub device: String,
    pub ip: String,
    /// Game running right now (according to the Steam log)
    pub game: Option<GameRef>,
    port: u16,
    port_seen: bool,
    port_closed: u32,
    video_none_at: Option<Instant>,
    ended_by_video: bool,
    /// Stream started; the event briefly waits for the game line
    pending_start: Option<Instant>,
    pub known_devices: BTreeSet<String>,
    /// Games/apps recently started via Remote Play: id -> name
    pub recent_games: BTreeMap<String, String>,
    names: HashMap<String, String>,
    /// Current output size of the streaming device (debounced)
    pub client_output: Option<(u32, u32)>,
    /// Last known output size per device (lowercase name)
    pub last_outputs: HashMap<String, (u32, u32)>,
    output_burst: Vec<(u32, u32)>,
    output_burst_at: Option<Instant>,
}

const OUTPUT_SETTLE: Duration = Duration::from_millis(1500);

const PENDING_GRACE: Duration = Duration::from_millis(1500);

impl SteamWatcher {
    pub fn new() -> Self {
        let dir = steam_dir();
        let logs = dir.as_ref().map(|d| d.join("logs"));
        let names: HashMap<String, String> =
            dir.as_ref().map(|d| installed_games(d).into_iter().collect()).unwrap_or_default();
        let mut w = Self {
            stream_log: logs.as_ref().map(|l| LogTail::new(l.join("streaming_log.txt"))),
            remote_log: logs.as_ref().map(|l| LogTail::new(l.join("remote_connections.txt"))),
            dir,
            active: false,
            device: String::new(),
            ip: String::new(),
            game: None,
            port: DEFAULT_PORT,
            port_seen: false,
            port_closed: 0,
            video_none_at: None,
            ended_by_video: false,
            pending_start: None,
            known_devices: BTreeSet::new(),
            recent_games: BTreeMap::new(),
            names,
            client_output: None,
            last_outputs: HashMap::new(),
            output_burst: Vec::new(),
            output_burst_at: None,
        };
        w.initial_scan();
        w
    }

    fn game_ref(&self, id: &str) -> GameRef {
        let name = self.names.get(id).cloned().unwrap_or_else(|| format!("App {id}"));
        GameRef { id: id.to_string(), name }
    }

    /// Last known output size of a device.
    pub fn known_output(&self, device: &str) -> Option<(u32, u32)> {
        self.last_outputs.get(&device.to_lowercase()).copied()
    }

    /// Scans the existing log: known devices/games and whether a stream is running.
    fn initial_scan(&mut self) {
        if let Some(r) = self.remote_log.as_mut() {
            for line in r.read_tail(2 * 1024 * 1024) {
                if let Some(d) = parse_device_from_remote(strip_prefix(&line)) {
                    self.known_devices.insert(d);
                }
            }
        }
        let mut running: Option<(String, String)> = None;
        let mut game: Option<String> = None;
        let mut last_device = String::new();
        let mut burst: Vec<(u32, u32)> = Vec::new();
        let lines = self.stream_log.as_mut().map(|s| s.read_tail(4 * 1024 * 1024)).unwrap_or_default();
        for line in lines {
            let msg = strip_prefix(&line);
            if let Some(size) = parse_client_output(msg) {
                burst.push(size);
                continue;
            }
            if !burst.is_empty() && !last_device.is_empty() {
                if let Some(v) = settle(&burst) {
                    self.last_outputs.insert(last_device.to_lowercase(), v);
                }
                burst.clear();
            }
            if let Some((d, ip)) = parse_started(msg) {
                self.known_devices.insert(d.clone());
                last_device = d.clone();
                running = Some((d, ip));
            } else if let Some((name, id)) = parse_game_line(msg) {
                if id != "0" {
                    self.names.insert(id.clone(), name.clone());
                    if running.is_some() {
                        self.recent_games.insert(id.clone(), name);
                    }
                    game = Some(id);
                }
            } else if let Some(id) = parse_adding_process(msg) {
                if id != "0" {
                    game = Some(id);
                }
            } else if msg.starts_with("Game Recording - game stopped") {
                game = None;
            } else if let Some(p) = msg.strip_prefix("Streaming initialized and listening on port ") {
                if let Ok(p) = p.trim().parse() {
                    self.port = p;
                }
            } else if msg.contains("Switching video stream from") && msg.trim_end().ends_with("to NONE") {
                running = None;
            }
        }
        if !burst.is_empty() && !last_device.is_empty() {
            if let Some(v) = settle(&burst) {
                self.last_outputs.insert(last_device.to_lowercase(), v);
            }
        }
        if let Some(id) = &game {
            self.game = Some(self.game_ref(id));
        }
        // Is the stream still running per the log? Only trust that if Steam runs and the port is open.
        if let Some((d, ip)) = running {
            if steam_running() && udp_port_open(self.port) {
                self.active = true;
                self.device = d;
                self.ip = ip;
                self.port_seen = true;
                self.client_output = self.known_output(&self.device.clone());
            }
        }
    }

    fn end(&mut self, reason: &str, events: &mut Vec<SteamEvent>) {
        if self.active {
            self.active = false;
            self.video_none_at = None;
            self.pending_start = None;
            self.game = None;
            self.client_output = None;
            self.output_burst.clear();
            self.output_burst_at = None;
            events.push(SteamEvent::StreamEnded { reason: reason.to_string() });
        }
    }

    fn set_game(&mut self, g: GameRef, events: &mut Vec<SteamEvent>) {
        if self.game.as_ref().is_some_and(|c| c.id == g.id) {
            return;
        }
        self.game = Some(g.clone());
        if self.active {
            self.recent_games.insert(g.id.clone(), g.name.clone());
            if self.pending_start.is_none() {
                events.push(SteamEvent::GameChanged(g));
            }
        }
    }

    /// Call once per second.
    pub fn poll(&mut self, first: bool) -> Vec<SteamEvent> {
        let mut events = Vec::new();
        if first && self.active {
            events.push(SteamEvent::StreamStarted { device: self.device.clone(), ip: self.ip.clone(), game: self.game.clone() });
        }

        if let Some(r) = self.remote_log.as_mut() {
            for line in r.read_new() {
                if let Some(d) = parse_device_from_remote(strip_prefix(&line)) {
                    if self.known_devices.insert(d.clone()) {
                        events.push(SteamEvent::DeviceSeen(d));
                    }
                }
            }
        }

        let lines = self.stream_log.as_mut().map(|s| s.read_new()).unwrap_or_default();
        for line in lines {
            let msg = strip_prefix(&line).to_string();
            if let Some(size) = parse_client_output(&msg) {
                if self.active {
                    self.output_burst.push(size);
                    self.output_burst_at = Some(Instant::now());
                }
                continue;
            }
            if let Some((d, ip)) = parse_started(&msg) {
                if self.known_devices.insert(d.clone()) {
                    events.push(SteamEvent::DeviceSeen(d.clone()));
                }
                if !(self.active && self.device == d) {
                    if self.active {
                        self.end(tr!("neuer Stream", "new stream"), &mut events);
                    }
                    self.active = true;
                    self.device = d;
                    self.ip = ip;
                    self.port_seen = false;
                    self.port_closed = 0;
                    self.video_none_at = None;
                    self.ended_by_video = false;
                    self.client_output = None;
                    self.output_burst.clear();
                    // hold the event back briefly until we know which game runs
                    self.pending_start = Some(Instant::now());
                }
            } else if let Some((name, id)) = parse_game_line(&msg) {
                if id != "0" {
                    self.names.insert(id.clone(), name.clone());
                    self.set_game(GameRef { id, name }, &mut events);
                }
            } else if let Some(id) = parse_adding_process(&msg) {
                if id != "0" {
                    let g = self.game_ref(&id);
                    self.set_game(g, &mut events);
                }
            } else if msg.starts_with("Game Recording - game stopped") {
                // Deliberately no event: the change stays until the stream ends or the next game starts.
                self.game = None;
            } else if let Some(p) = msg.strip_prefix("Streaming initialized and listening on port ") {
                if let Ok(p) = p.trim().parse() {
                    self.port = p;
                }
            } else if msg.starts_with(">>> Switching video stream from") || msg.starts_with("Switching video stream from") {
                if msg.trim_end().ends_with("to NONE") {
                    if self.active {
                        self.video_none_at = Some(Instant::now());
                    }
                } else if msg.contains("from NONE to") {
                    self.video_none_at = None;
                    // video is back although we already reported the end
                    if !self.active && self.ended_by_video && !self.device.is_empty() && udp_port_open(self.port) {
                        self.active = true;
                        self.ended_by_video = false;
                        events.push(SteamEvent::StreamStarted { device: self.device.clone(), ip: self.ip.clone(), game: self.game.clone() });
                    }
                }
            } else if let Some(rest) = msg.strip_prefix("Adding window ") {
                if self.active {
                    if let Some(h) = rest.split_whitespace().next().and_then(|s| s.parse::<isize>().ok()) {
                        events.push(SteamEvent::GameWindow(h));
                    }
                }
            }
        }

        // take the output size only once the burst is over (filters outliers)
        if let Some(t) = self.output_burst_at {
            if t.elapsed() > OUTPUT_SETTLE {
                self.output_burst_at = None;
                if let Some(v) = settle(&self.output_burst) {
                    self.last_outputs.insert(self.device.to_lowercase(), v);
                    if self.client_output != Some(v) {
                        self.client_output = Some(v);
                        if self.active && self.pending_start.is_none() {
                            events.push(SteamEvent::ClientOutput(v.0, v.1));
                        }
                    }
                }
                self.output_burst.clear();
            }
        }

        if let Some(t) = self.pending_start {
            if self.game.is_some() || t.elapsed() > PENDING_GRACE {
                self.pending_start = None;
                if let Some(g) = &self.game {
                    self.recent_games.insert(g.id.clone(), g.name.clone());
                }
                events.push(SteamEvent::StreamStarted { device: self.device.clone(), ip: self.ip.clone(), game: self.game.clone() });
            }
        }

        if self.active && self.pending_start.is_none() {
            if !steam_running() {
                self.end(tr!("Steam wurde beendet", "Steam was closed"), &mut events);
            } else if udp_port_open(self.port) {
                self.port_seen = true;
                self.port_closed = 0;
            } else if self.port_seen {
                self.port_closed += 1;
                if self.port_closed >= 2 {
                    self.end(tr!("Streaming-Verbindung geschlossen", "streaming connection closed"), &mut events);
                }
            }
            if let Some(t) = self.video_none_at {
                if t.elapsed() > VIDEO_NONE_GRACE {
                    self.end(tr!("Videostream beendet", "video stream stopped"), &mut events);
                    self.ended_by_video = true;
                }
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_start_line() {
        let l = "[2026-12-17 11:27:37][528556.300072] Streaming started to steamdeck at 192.168.1.50:33373, audio channels = 2, MTU = 1468";
        let (d, ip) = parse_started(strip_prefix(l)).unwrap();
        assert_eq!(d, "steamdeck");
        assert_eq!(ip, "192.168.1.50");
    }

    #[test]
    fn parses_device_names() {
        let a = "[2026-12-17 11:24:02] Received broadcast message from client 1234567890123456789 (steamdeck): 192.168.1.50:27036";
        let b = "[2026-12-17 11:24:02] Client 1234567890123456789 (Living Room PC) connected via direct connection";
        let c = "[2026-12-10 23:01:16] Loaded client id: 9876543210987654321";
        assert_eq!(parse_device_from_remote(strip_prefix(a)).as_deref(), Some("steamdeck"));
        assert_eq!(parse_device_from_remote(strip_prefix(b)).as_deref(), Some("Living Room PC"));
        assert_eq!(parse_device_from_remote(strip_prefix(c)), None);
    }

    #[test]
    fn parses_game_lines() {
        let g = "[2026-12-17 11:27:37][528556.300618] Game: Horizon Zero Dawn™ Remastered (2561580)";
        assert_eq!(parse_game_line(strip_prefix(g)), Some(("Horizon Zero Dawn™ Remastered".into(), "2561580".into())));
        let u = "[2026-10-10 22:35:54][5343.526154] Game: UNKNOWN (0)";
        assert_eq!(parse_game_line(strip_prefix(u)).map(|x| x.1), Some("0".into()));
        let a = "[2026-12-17 11:27:35][528554.200732] Adding process 18500 for gameID 2561580";
        assert_eq!(parse_adding_process(strip_prefix(a)).as_deref(), Some("2561580"));
        assert_eq!(parse_adding_process("Adding window 394748 (1) for process 18500 and gameID 2561580"), None);
    }

    #[test]
    fn parses_client_output() {
        let l = "[2026-12-17 11:27:42][528561.144097] CLIENT: Video size: 1920x804, output size: 1280x800, overlay size: 1280x800";
        assert_eq!(parse_client_output(strip_prefix(l)), Some((1280, 800)));
        assert_eq!(parse_client_output("CLIENT: Video rect: 1280x800 at 0,0"), None);
        // the 1422x800 outlier during a format switch is outvoted
        assert_eq!(settle(&[(1280, 800), (1422, 800), (1280, 800)]), Some((1280, 800)));
        assert_eq!(settle(&[(1920, 1080)]), Some((1920, 1080)));
    }

    #[test]
    fn reads_vdf_values() {
        assert_eq!(vdf_value("\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"", "path").as_deref(), Some("C:\\Program Files (x86)\\Steam"));
        assert_eq!(vdf_value("\t\"name\"\t\t\"Cyberpunk 2077\"", "name").as_deref(), Some("Cyberpunk 2077"));
    }

    #[test]
    fn port_open_does_not_panic() {
        let _ = udp_port_open(27036);
    }
}
