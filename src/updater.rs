// SPDX-License-Identifier: GPL-3.0-or-later
//! Update check against the GitHub releases of the project, download, verification
//! and installation.
//!
//! The only network access of the app. It can be switched off in Settings.
//!
//! Security model (see also tools/release-key.ps1):
//! - Only `https://`, TLS 1.2 or newer, certificate checks by Windows (never disabled).
//! - Only the hosts in [`ALLOWED_HOSTS`]. Redirects are not followed by WinHTTP; every
//!   hop is checked against the list here, at most [`MAX_REDIRECTS`].
//! - Everything from the GitHub API is untrusted: the tag must be a plain version, the
//!   asset names must be exactly the expected ones, and the download URLs are built
//!   here from the fixed repository path, not taken from the API.
//! - `SHA256SUMS.txt` must be signed (ECDSA P-256) with the release key whose public half
//!   is in `update_key.rs`. The signed file names contain the version, so an old signed
//!   release can't be passed off as a new one. Then the file's SHA-256 must match.
//! - The verified file goes into a fresh folder, is hashed again right before use and
//!   stays open without write sharing while it is used.

use crate::controller::Shared;
use crate::ffi::*;
use crate::logger::log;
use crate::update_key::UPDATE_PUBLIC_KEY;
use std::ffi::c_void;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const REPO: &str = "Sok00/SteamPlay-Screen-Changer";
const API_URL: &str = "https://api.github.com/repos/Sok00/SteamPlay-Screen-Changer/releases/latest";
pub const RELEASES_URL: &str = "https://github.com/Sok00/SteamPlay-Screen-Changer/releases/latest";
/// Hosts the updater may talk to. GitHub serves release files from github.com and
/// redirects them to its asset host.
const ALLOWED_HOSTS: [&str; 4] = ["api.github.com", "github.com", "release-assets.githubusercontent.com", "objects.githubusercontent.com"];
const MAX_REDIRECTS: usize = 5;
const CHECK_EVERY: Duration = Duration::from_secs(24 * 3600);
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(15);
const MAX_SETUP_BYTES: usize = 200 * 1024 * 1024;
const SUMS_NAME: &str = "SHA256SUMS.txt";
const SIG_NAME: &str = "SHA256SUMS.txt.sig";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    tag: String,
    pub page_url: String,
    setup_name: String,
    zip_name: String,
}

impl Release {
    fn url(&self, name: &str) -> String {
        format!("https://github.com/{REPO}/releases/download/{}/{name}", self.tag)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Download progress in percent and the address being downloaded from
    Downloading(Release, u8, String),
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
        let portable = install_kind() == InstallKind::Portable;
        let name = if portable { r.zip_name.clone() } else { r.setup_name.clone() };
        let result = self.download_and_verify(&r, &name).and_then(|(path, lock)| {
            if portable {
                replace_portable(&path, lock)?;
                log(trf!("Update auf {}: neue Programmdatei bereit, Neustart.", "Update to {}: new program file in place, restarting.", r.version));
                Ok(true)
            } else {
                run_setup(&path, lock, &r)
            }
        });
        match result {
            Ok(true) => self.set(State::Installing(r)),
            Ok(false) => self.set(State::Available(r)),
            Err(e) => {
                log(trf!("Update fehlgeschlagen: {e}", "Update failed: {e}"));
                self.set(State::Failed(e));
            }
        }
    }

    /// Downloads the signed checksum list and the file, checks both, and stores the file
    /// in a fresh folder. Returns the path and an open handle that blocks writes to it.
    fn download_and_verify(&self, r: &Release, name: &str) -> Result<(PathBuf, File), String> {
        let expected = signed_checksum(r, name)?;
        let url = r.url(name);
        self.set(State::Downloading(r.clone(), 0, display_url(&url)));
        let me = self.clone();
        let rel = r.clone();
        let mut shown = display_url(&url);
        let mut pct = 0u8;
        let mut last = Instant::now();
        let data = http_get(
            &url,
            MAX_SETUP_BYTES,
            Some(&mut |ev| match ev {
                Event::Url(u) => {
                    shown = display_url(u);
                    log(trf!("Update: lade von {}", "Update: downloading from {}", shown));
                    me.set(State::Downloading(rel.clone(), pct, shown.clone()));
                }
                Event::Bytes(done, total) => {
                    if total > 0 && last.elapsed() > Duration::from_millis(200) {
                        last = Instant::now();
                        pct = (done * 100 / total).min(100) as u8;
                        me.set(State::Downloading(rel.clone(), pct, shown.clone()));
                    }
                }
            }),
        )?;
        if sha256_hex(&data)? != expected {
            return Err(tr!("Prüfsumme stimmt nicht, Download verworfen", "Checksum mismatch, download discarded").into());
        }
        let dir = fresh_dir()?;
        let path = dir.join(name);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
        f.write_all(&data).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
        drop(f);
        let lock = open_verified(&path, &expected)?;
        Ok((path, lock))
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

/// Accepts only "1.2.3" or "v1.2.3" (1 to 5 digits per part); returns the bare version.
fn plain_version(tag: &str) -> Option<&str> {
    let v = tag.strip_prefix('v').unwrap_or(tag);
    let parts: Vec<&str> = v.split('.').collect();
    (parts.len() == 3 && parts.iter().all(|p| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))).then_some(v)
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

/// Opens one of the project's fixed web pages in the browser.
pub fn open_url(url: &str) {
    if check_url(url).is_err() {
        return;
    }
    let (op, u) = (wide("open"), wide(url));
    unsafe { ShellExecuteW(null_mut(), op.as_ptr(), u.as_ptr(), null(), null(), 1) };
}

fn fetch_latest() -> Result<Release, String> {
    let body = http_get(API_URL, 2 * 1024 * 1024, None)?;
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    if v["draft"].as_bool() != Some(false) || v["prerelease"].as_bool() != Some(false) {
        return Err(tr!("Release ist keine fertige Version", "Release isn't a final version").into());
    }
    let tag = v["tag_name"].as_str().unwrap_or_default();
    let version = plain_version(tag).ok_or(tr!("Ungültige Versionsnummer im Release", "Invalid version number in the release"))?.to_string();
    let r = Release {
        tag: tag.to_string(),
        page_url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
        setup_name: format!("SteamPlay-Screen-Changer-{version}-Setup.exe"),
        zip_name: format!("SteamPlay-Screen-Changer-{version}-Portable.zip"),
        version,
    };
    // Every file we need must be listed with exactly the URL we would build ourselves.
    let assets = v["assets"].as_array().cloned().unwrap_or_default();
    for name in [r.setup_name.as_str(), r.zip_name.as_str(), SUMS_NAME, SIG_NAME] {
        let listed = assets.iter().any(|a| a["name"].as_str() == Some(name) && a["browser_download_url"].as_str() == Some(r.url(name).as_str()));
        if !listed {
            return Err(if name == SIG_NAME {
                tr!("Release ist nicht signiert, wird nicht angeboten", "Release isn't signed, not offered").to_string()
            } else {
                trf!("{name} fehlt im Release", "{name} is missing from the release")
            });
        }
    }
    Ok(r)
}

/// Downloads SHA256SUMS.txt and its signature, checks the signature and returns the
/// checksum listed for `name`.
fn signed_checksum(r: &Release, name: &str) -> Result<String, String> {
    let sums = http_get(&r.url(SUMS_NAME), 64 * 1024, None)?;
    let sig_text = http_get(&r.url(SIG_NAME), 1024, None)?;
    let sig = parse_hex::<64>(std::str::from_utf8(&sig_text).unwrap_or_default().trim())
        .ok_or(tr!("Signatur hat ein falsches Format", "Signature has a wrong format"))?;
    verify_signature(&sums, &sig)?;
    checksum_for(std::str::from_utf8(&sums).map_err(|e| e.to_string())?, name)
        .ok_or_else(|| tr!("Prüfsumme für die Datei fehlt", "Checksum for the file is missing").to_string())
}

/// Strict parser for "<64 lowercase hex>  <name>" lines.
fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hash, file) = l.trim_end_matches('\r').split_once("  ")?;
        (file == name && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))).then(|| hash.to_string())
    })
}

fn parse_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    if s.len() != N * 2 {
        return None;
    }
    let mut out = [0u8; N];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// ECDSA P-256 with SHA-256 (signature r || s, 64 bytes), checked by Windows CNG.
fn verify_signature(data: &[u8], sig: &[u8; 64]) -> Result<(), String> {
    let hash = sha256(data)?;
    let mut blob = Vec::with_capacity(8 + 64);
    blob.extend_from_slice(&0x3153_4345u32.to_le_bytes()); // BCRYPT_ECDSA_PUBLIC_P256_MAGIC "ECS1"
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(&UPDATE_PUBLIC_KEY);
    let (alg_id, blob_type) = (wide("ECDSA_P256"), wide("ECCPUBLICBLOB"));
    let ok = unsafe {
        let mut alg = null_mut();
        if BCryptOpenAlgorithmProvider(&mut alg, alg_id.as_ptr(), null(), 0) != 0 {
            return Err("BCryptOpenAlgorithmProvider".into());
        }
        let mut key = null_mut();
        let imported = BCryptImportKeyPair(alg, null_mut(), blob_type.as_ptr(), &mut key, blob.as_ptr(), blob.len() as u32, 0) == 0;
        let ok = imported && BCryptVerifySignature(key, null(), hash.as_ptr(), 32, sig.as_ptr(), 64, 0) == 0;
        if !key.is_null() {
            BCryptDestroyKey(key);
        }
        BCryptCloseAlgorithmProvider(alg, 0);
        ok
    };
    if ok {
        Ok(())
    } else {
        Err(tr!("Signatur ungültig, Update verworfen", "Invalid signature, update discarded").into())
    }
}

/// A new, empty folder for one download. Older update folders are removed when possible.
fn fresh_dir() -> Result<PathBuf, String> {
    let base = std::env::temp_dir().join("SteamPlayScreenChanger-update");
    if let Ok(entries) = std::fs::read_dir(&base) {
        for e in entries.flatten() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let _ = std::fs::remove_file(&base); // in case something put a file there
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    for i in 0..100u32 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let dir = base.join(format!("{}-{nanos:x}-{i}", std::process::id()));
        match std::fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("no update folder".into())
}

/// Opens the file so nobody can write to it while the handle lives, then hashes it again.
fn open_verified(path: &Path, expected: &str) -> Result<File, String> {
    let mut f = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    f.read_to_end(&mut data).map_err(|e| e.to_string())?;
    if sha256_hex(&data)? != expected {
        return Err(tr!("Datei wurde nach dem Download verändert", "File was changed after the download").into());
    }
    Ok(f)
}

/// Starts the verified setup silently. `Ok(false)` if it didn't start (prompt declined).
fn run_setup(path: &Path, lock: File, r: &Release) -> Result<bool, String> {
    let args = match install_kind() {
        InstallKind::Machine => "/SILENT /SUPPRESSMSGBOXES /NORESTART /ALLUSERS /LAUNCH",
        _ => "/SILENT /SUPPRESSMSGBOXES /NORESTART /CURRENTUSER /LAUNCH",
    };
    log(trf!("Update auf {}: Setup startet, das Programm wird dafür beendet.", "Update to {}: starting setup, which closes the app.", r.version));
    let (file, params, open) = (wide(&path.to_string_lossy()), wide(args), wide("open"));
    let rc = unsafe { ShellExecuteW(null_mut(), open.as_ptr(), file.as_ptr(), params.as_ptr(), null(), 1) } as isize;
    // Keep writes blocked while the setup loads; this process is closed by the setup anyway.
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(120));
        drop(lock);
    });
    if rc > 32 {
        Ok(true)
    } else {
        log(tr!("Setup wurde nicht gestartet (Abfrage abgelehnt?).", "Setup didn't start (prompt declined?)."));
        Ok(false)
    }
}

const EXE_NAME: &str = "SteamPlayScreenChanger.exe";

/// Portable update: unpacks the verified zip, swaps the program file (a running exe
/// can be renamed but not overwritten) and starts the new one, which then asks this
/// instance to restore the display and quit.
fn replace_portable(zip: &Path, zip_lock: File) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("exe dir")?.to_path_buf();
    let unpack = unpack_zip(zip)?;
    drop(zip_lock);
    // Read the new program file through a handle that blocks writes, and write exactly those bytes.
    let mut new_exe = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(unpack.join(EXE_NAME))
        .map_err(|e| e.to_string())?;
    let old = exe.with_extension("exe.old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old).map_err(|e| trf!("Programmordner nicht beschreibbar: {e}", "Program folder isn't writable: {e}"))?;
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&exe)
        .and_then(|mut out| std::io::copy(&mut new_exe, &mut out).and_then(|_| out.sync_all()));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&exe);
        let _ = std::fs::rename(&old, &exe);
        return Err(e.to_string());
    }
    drop(new_exe);
    for f in ["LICENSE.txt", "THIRD-PARTY-LICENSES.txt", "README.txt"] {
        let _ = std::fs::copy(unpack.join(f), dir.join(f));
    }
    std::process::Command::new(&exe).arg("--after-update").spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Unpacks a zip with Windows' own tar.exe (Windows 10 1803 and later) into a new folder next to it.
fn unpack_zip(zip: &Path) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let unpack = zip.with_extension("");
    std::fs::create_dir(&unpack).map_err(|e| e.to_string())?;
    let system = std::env::var("SystemRoot").ok().filter(|s| Path::new(s).is_absolute()).unwrap_or_else(|| "C:\\Windows".into());
    let tar = PathBuf::from(system).join("System32").join("tar.exe");
    let ok = std::process::Command::new(tar)
        .arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(&unpack)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok || !unpack.join(EXE_NAME).is_file() {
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

fn sha256(data: &[u8]) -> Result<[u8; 32], String> {
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    if st != 0 {
        return Err(format!("BCryptHash 0x{st:08x}"));
    }
    Ok(out)
}

fn sha256_hex(data: &[u8]) -> Result<String, String> {
    Ok(sha256(data)?.iter().map(|b| format!("{b:02x}")).collect())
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

/// Splits an URL into host and path if it is https and the host is allowed.
fn check_url(url: &str) -> Result<(String, String), String> {
    let blocked = || trf!("Adresse nicht erlaubt: {}", "Address not allowed: {}", display_url(url));
    let rest = url.strip_prefix("https://").ok_or_else(blocked)?;
    let (host, path) = rest.split_once('/').ok_or_else(blocked)?;
    let host = host.to_ascii_lowercase();
    if !ALLOWED_HOSTS.contains(&host.as_str()) || path.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return Err(blocked());
    }
    Ok((host, format!("/{path}")))
}

/// The address without query string (GitHub's asset links carry long access tokens).
fn display_url(url: &str) -> String {
    let u = url.split(['?', '#']).next().unwrap_or_default();
    u.chars().filter(|c| !c.is_control()).take(200).collect()
}

enum Event<'a> {
    /// About to connect to this address (first request and every redirect)
    Url(&'a str),
    /// Bytes received, total size (0 if unknown)
    Bytes(usize, usize),
}

enum Reply {
    Body(Vec<u8>),
    Redirect(String),
}

/// HTTPS GET. Redirects are handled here, not by WinHTTP, so every hop is checked.
fn http_get(url: &str, max_bytes: usize, mut on: Option<&mut dyn FnMut(Event)>) -> Result<Vec<u8>, String> {
    let agent = wide(&format!("SteamPlayScreenChanger/{}", current_version()));
    let session = Handle(unsafe { WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0) });
    if session.0.is_null() {
        return Err(last_error("WinHttpOpen"));
    }
    unsafe {
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        if WinHttpSetOption(session.0, WINHTTP_OPTION_REDIRECT_POLICY, &never as *const u32 as *const c_void, 4) == 0 {
            return Err(last_error("redirect policy"));
        }
        // TLS 1.2 and 1.3; older Windows versions without TLS 1.3 support get TLS 1.2 only.
        let set_tls = |p: u32| WinHttpSetOption(session.0, WINHTTP_OPTION_SECURE_PROTOCOLS, &p as *const u32 as *const c_void, 4) != 0;
        if !set_tls(WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3) && !set_tls(WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2) {
            return Err(last_error("TLS"));
        }
    }
    let mut url = url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        let (host, path) = check_url(&url)?;
        if let Some(f) = on.as_mut() {
            f(Event::Url(&url));
        }
        match unsafe { request(session.0, &host, &path, max_bytes, &mut on)? } {
            Reply::Body(b) => return Ok(b),
            Reply::Redirect(next) => url = next,
        }
    }
    Err(tr!("Zu viele Weiterleitungen", "Too many redirects").into())
}

unsafe fn request(session: HINTERNET, host: &str, path: &str, max_bytes: usize, on: &mut Option<&mut dyn FnMut(Event)>) -> Result<Reply, String> {
    let host_w = wide(host);
    let conn = Handle(WinHttpConnect(session, host_w.as_ptr(), 443, 0));
    if conn.0.is_null() {
        return Err(last_error("WinHttpConnect"));
    }
    let (verb, path_w) = (wide("GET"), wide(path));
    let req = Handle(WinHttpOpenRequest(conn.0, verb.as_ptr(), path_w.as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE));
    if req.0.is_null() {
        return Err(last_error("WinHttpOpenRequest"));
    }
    let headers = wide("Accept: application/vnd.github+json, application/octet-stream, */*\r\n");
    if WinHttpSendRequest(req.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0 || WinHttpReceiveResponse(req.0, null_mut()) == 0 {
        return Err(last_error(tr!("Keine sichere Verbindung zu GitHub", "No secure connection to GitHub")));
    }
    let query_num = |level: u32| -> Option<u32> {
        let mut v: u32 = 0;
        let mut len: u32 = 4;
        (WinHttpQueryHeaders(req.0, level | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut v as *mut u32 as *mut c_void, &mut len, null_mut()) != 0).then_some(v)
    };
    let status = query_num(WINHTTP_QUERY_STATUS_CODE).unwrap_or(0);
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        let mut buf = vec![0u16; 4096];
        let mut len = (buf.len() * 2) as u32;
        if WinHttpQueryHeaders(req.0, WINHTTP_QUERY_LOCATION, null(), buf.as_mut_ptr() as *mut c_void, &mut len, null_mut()) == 0 {
            return Err(tr!("Weiterleitung ohne Ziel", "Redirect without target").into());
        }
        return Ok(Reply::Redirect(String::from_utf16_lossy(&buf[..(len as usize / 2).min(buf.len())])));
    }
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let total = query_num(WINHTTP_QUERY_CONTENT_LENGTH).unwrap_or(0) as usize;
    if total > max_bytes {
        return Err(tr!("Antwort zu groß", "Response too large").into());
    }
    let mut out = Vec::with_capacity(total);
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
        if let Some(f) = on.as_mut() {
            f(Event::Bytes(out.len(), total));
        }
    }
    if total > 0 && out.len() != total {
        return Err(tr!("Download unvollständig", "Download incomplete").into());
    }
    Ok(Reply::Body(out))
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

    #[test]
    fn only_plain_version_tags() {
        assert_eq!(plain_version("v0.1.2"), Some("0.1.2"));
        assert_eq!(plain_version("1.20.300"), Some("1.20.300"));
        for bad in ["", "v", "0.1", "0.1.2.3", "v0.1.2-beta", "0.1.2/../x", "v0..1", "V0.1.2", "0.1.123456", " 0.1.2", "0.1.2%2f"] {
            assert_eq!(plain_version(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_allowed_https_hosts() {
        assert!(check_url("https://github.com/Sok00/x").is_ok());
        assert!(check_url("https://API.GITHUB.COM/repos").is_ok());
        assert!(check_url("https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r").is_ok());
        for bad in [
            "http://github.com/x",
            "https://github.com",
            "https://evil.com/x",
            "https://github.com.evil.com/x",
            "https://evil.com\\@github.com/x",
            "https://user@github.com/x",
            "https://github.com:8443/x",
            "https://github.com./x",
            "https://gist.githubusercontent.com/x",
            "https://github.com/x y",
            "https://github.com/x\r\nHost: evil.com",
            "//github.com/x",
            "/relative/path",
            "file:///C:/x",
        ] {
            assert!(check_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn display_url_drops_tokens() {
        assert_eq!(display_url("https://release-assets.githubusercontent.com/a/b?sig=secret&x=1"), "https://release-assets.githubusercontent.com/a/b");
    }

    #[test]
    fn strict_checksum_lines() {
        let h = "a".repeat(64);
        let sums = format!("{h}  SteamPlay-Screen-Changer-0.1.2-Setup.exe\r\n{}  other.zip\n", "b".repeat(64));
        assert_eq!(checksum_for(&sums, "SteamPlay-Screen-Changer-0.1.2-Setup.exe"), Some(h.clone()));
        assert_eq!(checksum_for(&sums, "other.zip"), Some("b".repeat(64)));
        assert_eq!(checksum_for(&sums, "missing.exe"), None);
        assert_eq!(checksum_for(&format!("{}  x.exe", "A".repeat(64)), "x.exe"), None);
        assert_eq!(checksum_for(&format!("{}  x.exe", "a".repeat(63)), "x.exe"), None);
        assert_eq!(checksum_for(&format!("{h} *x.exe"), "x.exe"), None);
    }

    /// Test vector signed once with the release key (tools/release-key.ps1 -Sign).
    /// If the key is ever replaced, sign the same text again and update SIG.
    #[test]
    fn signature_check() {
        const DATA: &[u8] = b"abc123  test.exe\n";
        const SIG: &str = "8ec3e99b3db8bc38289f0a81395f53bcf487d1725c53f5981d37369fc3551b05966bfd1ec87a213a68b9e275216527fff9c0e3be6400bb3902ced1af059da801";
        let sig = parse_hex::<64>(SIG).unwrap();
        assert!(verify_signature(DATA, &sig).is_ok());
        assert!(verify_signature(b"abc124  test.exe\n", &sig).is_err(), "changed data must fail");
        let mut bad = sig;
        bad[10] ^= 1;
        assert!(verify_signature(DATA, &bad).is_err(), "changed signature must fail");
        assert!(verify_signature(DATA, &[0u8; 64]).is_err());
        assert_eq!(parse_hex::<64>(&SIG[2..]), None);
        assert_eq!(parse_hex::<2>("zz00"), None);
    }

    #[test]
    fn sha256_known_value() {
        assert_eq!(sha256_hex(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn locked_file_rejects_changes() {
        let dir = fresh_dir().unwrap();
        let p = dir.join("f.bin");
        std::fs::write(&p, b"abc").unwrap();
        let good = sha256_hex(b"abc").unwrap();
        let lock = open_verified(&p, &good).unwrap();
        assert!(std::fs::OpenOptions::new().write(true).open(&p).is_err(), "write must be blocked while locked");
        drop(lock);
        std::fs::write(&p, b"abd").unwrap();
        assert!(open_verified(&p, &good).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Needs internet: `cargo test --release -- --ignored`
    #[test]
    #[ignore]
    fn live_github() {
        // Redirect from github.com to the asset host is followed and checked hop by hop.
        let mut hops = Vec::new();
        let data = http_get(
            "https://github.com/Sok00/SteamPlay-Screen-Changer/releases/download/v0.1.1/SHA256SUMS.txt",
            64 * 1024,
            Some(&mut |e| {
                if let Event::Url(u) = e {
                    hops.push(display_url(u))
                }
            }),
        )
        .unwrap();
        assert!(String::from_utf8_lossy(&data).contains("-Setup.exe"));
        println!("hops: {hops:?}");
        assert!(hops.len() >= 2);
        match fetch_latest() {
            Ok(r) => {
                println!("latest {} is signed", r.version);
                let expected = signed_checksum(&r, &r.zip_name).unwrap();
                let zip = http_get(&r.url(&r.zip_name), MAX_SETUP_BYTES, None).unwrap();
                assert_eq!(sha256_hex(&zip).unwrap(), expected);
            }
            // Releases before 0.1.2 carry no signature and must not be offered.
            Err(e) => {
                println!("latest rejected: {e}");
                assert!(e.contains("sign"), "{e}");
            }
        }
    }
}
