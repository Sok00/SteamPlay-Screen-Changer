// SPDX-License-Identifier: GPL-3.0-or-later
//! Update check against the GitHub releases of the project, download of the new
//! setup, SHA-256 check against the release's SHA256SUMS.txt, and start of the setup.
//!
//! The only network access of the app. It can be switched off in Settings.

use crate::controller::Shared;
use crate::ffi::*;
use crate::logger::log;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const API_HOST: &str = "api.github.com";
const API_PATH: &str = "/repos/Sok00/SteamPlay-Screen-Changer/releases/latest";
pub const RELEASES_URL: &str = "https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest";
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(15);
const MAX_SETUP_BYTES: usize = 200 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub page_url: String,
    pub setup_name: String,
    pub setup_url: String,
    pub zip_name: String,
    pub zip_url: String,
    pub sums_url: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Download progress in percent
    Downloading(Release, u8),
    /// Setup started; it closes this instance
    Installing(Release),
    Failed(String),
}

/// Settings the background thread needs (copied from the config by the UI).
#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub check: bool,
    pub auto_install: bool,
    pub skipped: String,
}

/// How this copy was installed: decides how an update is applied.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstallKind {
    /// Setup, all users (Program Files)
    Machine,
    /// Setup, only for this user
    User,
    /// Portable zip: the new zip replaces the program file in place
    Portable,
}

#[derive(Clone)]
pub struct Updater {
    state: Arc<Mutex<State>>,
    settings: Arc<Mutex<Settings>>,
    busy: Arc<Mutex<bool>>,
    shared: Shared,
}

impl Updater {
    pub fn new(settings: Settings, shared: Shared) -> Self {
        let u = Self {
            state: Arc::new(Mutex::new(State::Idle)),
            settings: Arc::new(Mutex::new(settings)),
            busy: Arc::new(Mutex::new(false)),
            shared,
        };
        u.spawn_scheduler();
        u
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn set_settings(&self, s: Settings) {
        *self.settings.lock().unwrap() = s;
    }

    /// Release waiting to be installed (not skipped by the user).
    pub fn available(&self) -> Option<Release> {
        match self.state() {
            State::Available(r) => Some(r),
            _ => None,
        }
    }

    fn set(&self, s: State) {
        *self.state.lock().unwrap() = s;
        crate::logger::repaint();
    }

    /// Runs `f` on a worker thread unless another check or download is running.
    fn run(&self, f: impl FnOnce(&Updater) + Send + 'static) {
        {
            let mut b = self.busy.lock().unwrap();
            if *b {
                return;
            }
            *b = true;
        }
        let me = self.clone();
        let _ = thread::Builder::new().name("updater".into()).spawn(move || {
            f(&me);
            *me.busy.lock().unwrap() = false;
        });
    }

    /// Checks for a new version. `manual` also reports "up to date" and ignores a skipped version.
    pub fn check(&self, manual: bool) {
        self.run(move |u| u.check_now(manual));
    }

    fn check_now(&self, manual: bool) {
        if matches!(self.state(), State::Downloading(..) | State::Installing(_)) {
            return;
        }
        self.set(State::Checking);
        match fetch_latest() {
            Ok(r) if is_newer(&r.version, current_version()) => {
                let skipped = self.settings.lock().unwrap().skipped.clone();
                if !manual && skipped == r.version {
                    self.set(State::UpToDate);
                    return;
                }
                if self.available().as_ref() != Some(&r) {
                    log(trf!("Neue Version {} verfügbar.", "New version {} available.", r.version));
                    if !crate::winutil::main_visible() {
                        notify(
                            tr!("Update verfügbar", "Update available"),
                            &trf!(
                                "SteamPlay Screen Changer {} ist da. Rechtsklick auf das Symbol im Infobereich zum Installieren.",
                                "SteamPlay Screen Changer {} is out. Right-click the icon in the notification area to install it.",
                                r.version
                            ),
                        );
                    }
                }
                self.set(State::Available(r));
            }
            Ok(_) => {
                if manual {
                    log(tr!("Kein Update: Das ist die neueste Version.", "No update: this is the latest version."));
                }
                self.set(State::UpToDate);
            }
            Err(e) => {
                if manual {
                    log(trf!("Update-Prüfung fehlgeschlagen: {e}", "Update check failed: {e}"));
                }
                // An automatic check fails quietly (e.g. no internet); it is retried later.
                self.set(if manual { State::Failed(e) } else { State::Idle });
            }
        }
    }

    /// Downloads and verifies the update, then installs it: setup for installed copies,
    /// in-place replacement of the program file for the portable zip.
    pub fn install(&self, r: Release) {
        if stream_running(&self.shared) {
            log(tr!("Update wartet, bis der Stream beendet ist.", "Update waits until the stream has ended."));
            return;
        }
        self.run(move |u| u.install_now(r));
    }

    fn install_now(&self, r: Release) {
        log(trf!("Update auf {}: Download startet.", "Update to {}: starting download.", r.version));
        if install_kind() == InstallKind::Portable {
            match self.download_and_verify(&r, &r.zip_name, &r.zip_url).and_then(|zip| replace_portable(&zip)) {
                Ok(()) => {
                    log(trf!("Update auf {}: neue Programmdatei bereit, Neustart.", "Update to {}: new program file in place, restarting.", r.version));
                    self.set(State::Installing(r));
                }
                Err(e) => {
                    log(trf!("Update fehlgeschlagen: {e}", "Update failed: {e}"));
                    self.set(State::Failed(e));
                }
            }
            return;
        }
        match self.download_and_verify(&r, &r.setup_name, &r.setup_url) {
            Ok(path) => {
                let args = match install_kind() {
                    InstallKind::Machine => "/SILENT /SUPPRESSMSGBOXES /NORESTART /ALLUSERS /LAUNCH",
                    _ => "/SILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /LAUNCH",
                };
                log(trf!("Update auf {}: Setup startet, das Programm wird dafür beendet.", "Update to {}: starting setup, which closes the app.", r.version));
                let file = wide(&path.to_string_lossy());
                let params = wide(args);
                let open = wide("open");
                let rc = unsafe { ShellExecuteW(null_mut(), open.as_ptr(), file.as_ptr(), params.as_ptr(), null(), 1) } as isize;
                if rc > 32 {
                    self.set(State::Installing(r));
                } else {
                    // e.g. the admin prompt was declined
                    log(tr!("Setup wurde nicht gestartet (Abfrage abgelehnt?).", "Setup didn't start (prompt declined?)."));
                    self.set(State::Available(r));
                }
            }
            Err(e) => {
                log(trf!("Update fehlgeschlagen: {e}", "Update failed: {e}"));
                self.set(State::Failed(e));
            }
        }
    }

    fn download_and_verify(&self, r: &Release, name: &str, url: &str) -> Result<PathBuf, String> {
        if url.is_empty() {
            return Err(tr!("Die Datei fehlt im Release", "The file is missing from the release").into());
        }
        let sums = String::from_utf8_lossy(&http_get(&r.sums_url, 64 * 1024, None)?).to_string();
        let expected = sums
            .lines()
            .filter_map(|l| l.split_once(char::is_whitespace))
            .find(|(_, n)| n.trim().trim_start_matches('*') == name)
            .map(|(h, _)| h.trim().to_ascii_lowercase())
            .ok_or(tr!("Prüfsumme für die Datei fehlt", "Checksum for the file is missing"))?;
        self.set(State::Downloading(r.clone(), 0));
        let me = self.clone();
        let rel = r.clone();
        let mut last = Instant::now();
        let data = http_get(
            url,
            MAX_SETUP_BYTES,
            Some(&mut |done, total| {
                if total > 0 && last.elapsed() > Duration::from_millis(200) {
                    last = Instant::now();
                    me.set(State::Downloading(rel.clone(), (done * 100 / total).min(100) as u8));
                }
            }),
        )?;
        let actual = sha256_hex(&data)?;
        if actual != expected {
            return Err(tr!("Prüfsumme stimmt nicht, Download verworfen", "Checksum mismatch, download discarded").into());
        }
        let dir = std::env::temp_dir().join("SteamPlayScreenChanger-update");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(name);
        std::fs::write(&path, &data).map_err(|e| e.to_string())?;
        Ok(path)
    }

    /// User chose "skip this version".
    pub fn skip(&self) {
        self.set(State::UpToDate);
    }

    /// Checks shortly after start and then once a day; installs on its own if that's switched on.
    fn spawn_scheduler(&self) {
        let me = self.clone();
        let _ = thread::Builder::new().name("update-scheduler".into()).spawn(move || {
            thread::sleep(FIRST_CHECK_AFTER);
            let mut last_check: Option<Instant> = None;
            // Install automatically at most once per version (the admin prompt may be declined).
            let mut auto_tried = String::new();
            loop {
                let s = me.settings.lock().unwrap().clone();
                if s.check && last_check.is_none_or(|t| t.elapsed() >= CHECK_EVERY) {
                    last_check = Some(Instant::now());
                    me.check(false);
                }
                if s.check && s.auto_install {
                    if let Some(r) = me.available() {
                        if !stream_running(&me.shared) && r.version != s.skipped && r.version != auto_tried {
                            auto_tried = r.version.clone();
                            log(tr!("Updates automatisch installieren ist eingeschaltet.", "Install updates automatically is switched on."));
                            me.install(r);
                        }
                    }
                }
                thread::sleep(Duration::from_secs(60));
            }
        });
    }
}

fn stream_running(shared: &Shared) -> bool {
    let s = shared.lock().unwrap();
    s.stream_active || s.applied.is_some()
}

/// The running version. In screenshot mode (`SPSC_PAGE` set), `SPSC_PRETEND_VERSION`
/// can pretend an older one to show the update notice.
pub fn current_version() -> &'static str {
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        std::env::var("SPSC_PRETEND_VERSION")
            .ok()
            .filter(|_| std::env::var_os("SPSC_PAGE").is_some())
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string())
    })
}

/// "v1.2.3" -> [1, 2, 3]; anything after a number's digits is ignored.
fn parse_version(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0))
        .collect()
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    let (mut a, mut b) = (parse_version(candidate), parse_version(current));
    let n = a.len().max(b.len());
    a.resize(n, 0);
    b.resize(n, 0);
    a > b
}

pub fn install_kind() -> InstallKind {
    let Ok(exe) = std::env::current_exe() else { return InstallKind::Portable };
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    if !dir.join("unins000.exe").exists() {
        return InstallKind::Portable;
    }
    let program_files = ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .any(|pf| dir.to_string_lossy().to_lowercase().starts_with(&pf.to_lowercase()));
    if program_files {
        InstallKind::Machine
    } else {
        InstallKind::User
    }
}

pub fn open_url(url: &str) {
    let (op, u) = (wide("open"), wide(url));
    unsafe { ShellExecuteW(null_mut(), op.as_ptr(), u.as_ptr(), null(), null(), 1) };
}

fn fetch_latest() -> Result<Release, String> {
    let body = http_get(&format!("https://{API_HOST}{API_PATH}"), 2 * 1024 * 1024, None)?;
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let version = v["tag_name"].as_str().ok_or("tag_name")?.trim_start_matches(['v', 'V']).to_string();
    let page_url = v["html_url"].as_str().unwrap_or(RELEASES_URL).to_string();
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    let find = |pred: &dyn Fn(&str) -> bool| {
        assets.iter().find_map(|a| {
            let name = a["name"].as_str()?;
            pred(name).then(|| (name.to_string(), a["browser_download_url"].as_str().unwrap_or_default().to_string()))
        })
    };
    let (setup_name, setup_url) = find(&|n| n.ends_with("-Setup.exe")).ok_or(tr!("Kein Setup im Release", "No setup in the release"))?;
    let (zip_name, zip_url) = find(&|n| n.ends_with("-Portable.zip")).unwrap_or_default();
    let (_, sums_url) = find(&|n| n == "SHA256SUMS.txt").ok_or(tr!("Keine Prüfsummen im Release", "No checksums in the release"))?;
    Ok(Release { version, page_url, setup_name, setup_url, zip_name, zip_url, sums_url })
}

const EXE_NAME: &str = "SteamPlayScreenChanger.exe";

/// Portable update: unpacks the verified zip, swaps the program file (a running exe
/// can be renamed but not overwritten) and starts the new one, which then asks this
/// instance to restore the display and quit.
fn replace_portable(zip: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("exe dir")?.to_path_buf();
    let unpack = unpack_zip(zip)?;
    let new_exe = unpack.join(EXE_NAME);
    let old = exe.with_extension("exe.old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| trf!("Programmordner nicht beschreibbar: {e}", "Program folder isn't writable: {e}"))?;
    if let Err(e) = std::fs::copy(&new_exe, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(e.to_string());
    }
    for f in ["LICENSE.txt", "THIRD-PARTY-LICENSES.txt", "README.txt"] {
        let _ = std::fs::copy(unpack.join(f), dir.join(f));
    }
    std::process::Command::new(&exe).arg("--after-update").spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Unpacks a zip with Windows' own tar.exe (Windows 10 1803 and later) next to it.
fn unpack_zip(zip: &Path) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let unpack = zip.with_extension("");
    let _ = std::fs::remove_dir_all(&unpack);
    std::fs::create_dir_all(&unpack).map_err(|e| e.to_string())?;
    let tar = PathBuf::from(std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into())).join("System32").join("tar.exe");
    let ok = std::process::Command::new(tar)
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(&unpack)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok || !unpack.join(EXE_NAME).exists() {
        return Err(tr!("ZIP konnte nicht entpackt werden", "Couldn't unpack the zip").into());
    }
    Ok(unpack)
}

/// Removes the previous program file left behind by a portable update.
pub fn cleanup_after_update() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("exe.old");
        if old.exists() {
            // The old instance may still be shutting down; try a few times.
            for _ in 0..20 {
                if std::fs::remove_file(&old).is_ok() {
                    break;
                }
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

fn sha256_hex(data: &[u8]) -> Result<String, String> {
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    if st != 0 {
        return Err(format!("BCryptHash 0x{st:08x}"));
    }
    Ok(out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Closes a WinHTTP handle when dropped.
struct Handle(HINTERNET);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

fn last_error(what: &str) -> String {
    format!("{what}: {}", std::io::Error::last_os_error())
}

/// HTTPS GET with redirects (GitHub downloads redirect to another host).
fn http_get(url: &str, max_bytes: usize, mut progress: Option<&mut dyn FnMut(usize, usize)>) -> Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("only https")?;
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
    let agent = wide(&format!("SteamPlayScreenChanger/{}", current_version()));
    unsafe {
        let session = Handle(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0));
        if session.0.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let host_w = wide(host);
        let conn = Handle(WinHttpConnect(session.0, host_w.as_ptr(), 443, 0));
        if conn.0.is_null() {
            return Err(last_error("WinHttpConnect"));
        }
        let (verb, path_w) = (wide("GET"), wide(&path));
        let req = Handle(WinHttpOpenRequest(conn.0, verb.as_ptr(), path_w.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE));
        if req.0.is_null() {
            return Err(last_error("WinHttpOpenRequest"));
        }
        let headers = wide("Accept: application/vnd.github+json, application/octet-stream, */*\r\n");
        if WinHttpSendRequest(req.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(req.0, null_mut()) == 0 {
            return Err(last_error(tr!("Keine Verbindung zu GitHub", "Couldn't reach GitHub")));
        }
        let query_num = |level: u32| -> Option<u32> {
            let mut v: u32 = 0;
            let mut len: u32 = 4;
            (WinHttpQueryHeaders(req.0, level | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut v as *mut u32 as *mut c_void, &mut len, null_mut()) != 0).then_some(v)
        };
        let status = query_num(WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let total = query_num(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0) as usize;
        let mut out = Vec::with_capacity(total.min(max_bytes));
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read: u32 = 0;
            if WinHttpReadData(req.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read) == 0 {
                return Err(last_error("WinHttpReadData"));
            }
            if read == 0 {
                break;
            }
            out.extend_from_slice(&buf[..read as usize]);
            if out.len() > max_bytes {
                return Err(tr!("Antwort zu groß", "Response too large").into());
            }
            if let Some(p) = progress.as_mut() {
                p(out.len(), total);
            }
        }
        if total > 0 && out.len() != total {
            return Err(tr!("Download unvollständig", "Download incomplete").into());
        }
        Ok(out)
    }
}

/// Shows a notification at our tray icon (respects quiet hours and full-screen games).
/// tray-icon registers its icon with an internal id; we try the first few ids, and
/// Windows only accepts the one that exists.
pub fn notify(title: &str, text: &str) {
    let Some(hwnd) = crate::winutil::tray_window() else { return };
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
    let copy = |dst: &mut [u16], s: &str| {
        let max = dst.len() - 1;
        for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(max)) {
            *d = c;
        }
    };
    copy(&mut nid.szInfoTitle, title);
    copy(&mut nid.szInfo, text);
    for id in 0..16 {
        nid.uID = id;
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) } != 0 {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_order() {
        assert!(is_newer("v0.2.0", "0.1.1"));
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("v0.1.1", "0.1.1"));
        assert!(!is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("0.1", "0.1.0"));
    }

    /// Needs internet: `cargo test --release -- --ignored`
    #[test]
    #[ignore]
    fn live_github_release() {
        let r = fetch_latest().expect("latest release");
        assert!(r.setup_name.ends_with("-Setup.exe"));
        let sums = String::from_utf8(http_get(&r.sums_url, 64 * 1024, None).unwrap()).unwrap();
        let mut calls = 0;
        let data = http_get(&r.setup_url, MAX_SETUP_BYTES, Some(&mut |_, _| calls += 1)).unwrap();
        let hash = sha256_hex(&data).unwrap();
        assert!(sums.contains(&format!("{hash}  {}", r.setup_name)), "checksum of {} not in SHA256SUMS.txt", r.setup_name);
        assert!(calls > 1);
        println!("latest {} ({} bytes, sha256 {hash})", r.version, data.len());

        // Portable zip: same check, then unpack with Windows' tar.exe.
        let zip_data = http_get(&r.zip_url, MAX_SETUP_BYTES, None).unwrap();
        let zip_hash = sha256_hex(&zip_data).unwrap();
        assert!(sums.contains(&format!("{zip_hash}  {}", r.zip_name)));
        let dir = std::env::temp_dir().join("spsc-update-test");
        let _ = std::fs::create_dir_all(&dir);
        let zip = dir.join(&r.zip_name);
        std::fs::write(&zip, &zip_data).unwrap();
        let out = unpack_zip(&zip).unwrap();
        assert!(out.join(EXE_NAME).metadata().unwrap().len() > 1_000_000);
        println!("unpacked {}", out.display());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sha256_known_value() {
        assert_eq!(sha256_hex(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
