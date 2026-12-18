// SPDX-License-Identifier: GPL-3.0-or-later
//! Moving windows, the global shortcut, showing/hiding the main window.

use crate::ffi::*;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::Sender;
use std::thread;

pub const APP_TITLE: &str = "SteamPlay Screen Changer";

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

pub fn main_hwnd() -> HWND {
    let h = MAIN_HWND.load(Ordering::Relaxed);
    if h != 0 {
        return h as HWND;
    }
    let found = own_main_window();
    if !found.is_null() {
        MAIN_HWND.store(found as isize, Ordering::Relaxed);
    }
    found
}

/// This process's main window. A test copy or another program may have a window
/// with the same title, so the owner is checked too.
fn own_main_window() -> HWND {
    let title = wide(APP_TITLE);
    let me = unsafe { GetCurrentProcessId() };
    let mut h: HWND = null_mut();
    loop {
        h = unsafe { FindWindowExW(null_mut(), h, std::ptr::null(), title.as_ptr()) };
        if h.is_null() {
            return h;
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, &mut pid) };
        if pid == me {
            return h;
        }
    }
}

/// The main window of a running copy (used by a second start to show it).
pub fn find_main_window() -> HWND {
    unsafe { FindWindowW(std::ptr::null(), wide(APP_TITLE).as_ptr()) }
}

pub fn show_window(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

pub fn show_main() {
    show_window(main_hwnd());
}

pub fn hide_main() {
    let h = main_hwnd();
    if !h.is_null() {
        unsafe {
            ShowWindow(h, SW_HIDE);
        }
    }
}

/// Hands the process's memory pages back to Windows (they stay reserved and come
/// back on use). Most of them belong to the graphics driver, which the window
/// needs only while it is shown.
pub fn trim_memory() {
    unsafe {
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

pub fn main_visible() -> bool {
    let h = main_hwnd();
    !h.is_null() && unsafe { IsWindowVisible(h) } != 0
}

pub fn monitor_rect_of_window(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let m = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if m.is_null() || GetMonitorInfoW(m, &mut mi) == 0 {
            return None;
        }
        Some(mi.rcMonitor)
    }
}

/// Moves a window to the target display. Fullscreen/borderless windows are
/// sized to fill it, maximized ones stay maximized, normal ones are centered.
/// Returns `true` if the window was moved.
pub fn move_window_to(hwnd: HWND, target: RECT, work: RECT) -> bool {
    unsafe {
        if hwnd.is_null() || IsWindow(hwnd) == 0 {
            return false;
        }
        let Some(src) = monitor_rect_of_window(hwnd) else { return false };
        if src == target {
            return false; // already there
        }
        let mut wr = RECT::default();
        GetWindowRect(hwnd, &mut wr);
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        let covers = wr.left <= src.left && wr.top <= src.top && wr.right >= src.right && wr.bottom >= src.bottom;
        if IsZoomed(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
            let mut r = RECT::default();
            GetWindowRect(hwnd, &mut r);
            let (w, h) = (r.width().min(work.width()), r.height().min(work.height()));
            SetWindowPos(hwnd, null_mut(), work.left + (work.width() - w) / 2, work.top + (work.height() - h) / 2, w, h, flags);
            ShowWindow(hwnd, SW_MAXIMIZE);
        } else if covers {
            SetWindowPos(hwnd, null_mut(), target.left, target.top, target.width(), target.height(), flags);
        } else {
            let (w, h) = (wr.width().min(work.width()), wr.height().min(work.height()));
            SetWindowPos(hwnd, null_mut(), work.left + (work.width() - w) / 2, work.top + (work.height() - h) / 2, w, h, flags);
        }
        true
    }
}

pub fn foreground_window() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// The global shortcut as shown to the user.
pub fn hotkey_text() -> &'static str {
    tr!("Strg + Alt + Umschalt + V", "Ctrl + Alt + Shift + V")
}

pub fn emergency_hotkey_text() -> &'static str {
    tr!("Strg + Alt + Umschalt + R", "Ctrl + Alt + Shift + R")
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hotkey {
    /// Ctrl+Alt+Shift+V: active window to the virtual display
    MoveWindow,
    /// Ctrl+Alt+Shift+R: undo everything and pause
    Emergency,
}

/// Registers the shortcuts (Ctrl+Alt+Shift+R always, Ctrl+Alt+Shift+V if
/// `move_window`) and sends each press through `tx`.
pub fn spawn_hotkey_thread(tx: Sender<Hotkey>, move_window: bool) {
    const ID_MOVE: i32 = 1;
    const ID_EMERGENCY: i32 = 2;
    let _ = thread::Builder::new().name("hotkey".into()).spawn(move || unsafe {
        let mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        if move_window && RegisterHotKey(null_mut(), ID_MOVE, mods, 0x56) == 0 {
            crate::logger::log(trf!("Tastenkürzel {} konnte nicht registriert werden (schon belegt?).", "Couldn't register the shortcut {} (already in use?).", hotkey_text()));
        }
        if RegisterHotKey(null_mut(), ID_EMERGENCY, mods, 0x52) == 0 {
            crate::logger::log(trf!("Not-Aus {} konnte nicht registriert werden (schon belegt?).", "Couldn't register the emergency stop {} (already in use?).", emergency_hotkey_text()));
        }
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if m.message != WM_HOTKEY {
                continue;
            }
            let key = match m.wParam as i32 {
                ID_MOVE => Hotkey::MoveWindow,
                ID_EMERGENCY => Hotkey::Emergency,
                _ => continue,
            };
            if tx.send(key).is_err() {
                break;
            }
        }
        UnregisterHotKey(null_mut(), ID_MOVE);
        UnregisterHotKey(null_mut(), ID_EMERGENCY);
    });
}

/// Opens a file, URL or folder with its default program.
pub fn shell_open(target: &str) {
    unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(target).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOW,
        );
    }
}

// --- Quit from outside (installer / uninstaller) ----------------------------------

const INSTANCE_MUTEX: &str = "Local\\SteamPlayScreenChanger";
const QUIT_EVENT: &str = "Local\\SteamPlayScreenChanger.Quit";

/// Claims the single-instance mutex. Returns `false` if another instance already runs.
pub fn claim_single_instance() -> bool {
    let name = wide(INSTANCE_MUTEX);
    // The handle stays open for the lifetime of the process on purpose.
    let _mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    unsafe { GetLastError() != ERROR_ALREADY_EXISTS }
}

/// `--quit`: asks a running instance to restore the display and exit, then waits
/// (up to `timeout_ms`) until it is gone. Returns `true` if no instance is left.
pub fn quit_running_instance(timeout_ms: u32) -> bool {
    unsafe {
        let ev = OpenEventW(EVENT_MODIFY_STATE, 0, wide(QUIT_EVENT).as_ptr());
        if !ev.is_null() {
            SetEvent(ev);
            CloseHandle(ev);
        }
        let m = OpenMutexW(SYNCHRONIZE, 0, wide(INSTANCE_MUTEX).as_ptr());
        if m.is_null() {
            return true;
        }
        // Nobody owns the mutex; it exists as long as the instance holds a handle.
        // So poll until it can no longer be opened.
        CloseHandle(m);
        let mut waited = 0;
        while waited < timeout_ms {
            thread::sleep(std::time::Duration::from_millis(200));
            waited += 200;
            let m = OpenMutexW(SYNCHRONIZE, 0, wide(INSTANCE_MUTEX).as_ptr());
            if m.is_null() {
                return true;
            }
            CloseHandle(m);
        }
        false
    }
}

/// Runs `on_quit` on a background thread as soon as another process calls `--quit`.
pub fn watch_quit_requests(on_quit: impl FnOnce() + Send + 'static) {
    let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, wide(QUIT_EVENT).as_ptr()) };
    if ev.is_null() {
        return;
    }
    // A quit request from before this start was meant for an older instance
    // (installer or portable update); don't act on it.
    unsafe { ResetEvent(ev) };
    let ev = ev as isize;
    thread::spawn(move || {
        unsafe { WaitForSingleObject(ev as HANDLE, INFINITE) };
        hide_tray_icon();
        on_quit();
    });
}

/// Removes our notification-area icon from a background thread. tray-icon keeps its
/// icon in a hidden window of class "tray_icon_app" and removes it on message 6006
/// (WM_USER_HIDE_TRAYICON). Without this, the icon would linger after the exit.
pub fn hide_tray_icon() {
    const WM_USER_HIDE_TRAYICON: u32 = 6006;
    if let Some(hwnd) = tray_window() {
        let mut result = 0;
        unsafe { SendMessageTimeoutW(hwnd, WM_USER_HIDE_TRAYICON, 0, 0, SMTO_ABORTIFHUNG, 2000, &mut result) };
    }
}

/// The hidden window that owns our notification-area icon (created by tray-icon).
pub fn tray_window() -> Option<HWND> {
    let class = wide("tray_icon_app");
    let me = unsafe { GetCurrentProcessId() };
    let mut after: HWND = null_mut();
    loop {
        let hwnd = unsafe { FindWindowExW(null_mut(), after, class.as_ptr(), std::ptr::null()) };
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == me {
            return Some(hwnd);
        }
        after = hwnd;
    }
}

/// Shows or hides a small green dot on the tray icon (update waiting). Goes through
/// Shell_NotifyIcon directly, so it also works while the window is hidden.
pub fn set_tray_badge(on: bool) {
    use std::sync::OnceLock;
    // (plain icon, icon with dot), created once; kept for the life of the process.
    static ICONS: OnceLock<(usize, usize)> = OnceLock::new();
    let (plain, badge) = *ICONS.get_or_init(|| {
        let (size, px) = crate::icon::sized(crate::icon::small_icon_size());
        let with_dot = add_dot(size, &px);
        (make_icon(size, &px) as usize, make_icon(size, &with_dot) as usize)
    });
    let icon = if on { badge } else { plain };
    let Some(hwnd) = tray_window() else { return };
    if icon == 0 {
        return;
    }
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uFlags = NIF_ICON;
    nid.hIcon = icon as HICON;
    // tray-icon registers its icon with an internal id; Windows accepts only the real one.
    for id in 0..16 {
        nid.uID = id;
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) } != 0 {
            return;
        }
    }
}

/// RGBA icon pixels with a green dot (dark rim) in the lower right corner.
fn add_dot(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    let s = size as f32;
    let r = s * 0.24;
    let (cx, cy) = (s - r - 0.5, s - r - 0.5);
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
            let rim = (r + 1.0 - d).clamp(0.0, 1.0); // dark rim, 1 px wider
            let dot = (r - d).clamp(0.0, 1.0);
            if rim <= 0.0 {
                continue;
            }
            let i = ((y * size + x) * 4) as usize;
            let blend = |dst: &mut [u8], c: [u8; 3], a: f32| {
                for k in 0..3 {
                    dst[k] = (dst[k] as f32 * (1.0 - a) + c[k] as f32 * a).round() as u8;
                }
                dst[3] = (dst[3] as f32 + (255.0 - dst[3] as f32) * a).round() as u8;
            };
            blend(&mut out[i..i + 4], [20, 20, 22], rim);
            blend(&mut out[i..i + 4], [48, 209, 88], dot);
        }
    }
    out
}

/// HICON from RGBA pixels (32-bit with alpha; the AND mask is unused then).
fn make_icon(size: u32, rgba: &[u8]) -> HICON {
    let bgra: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    let mask = vec![0u8; (size * size / 8) as usize];
    unsafe { CreateIcon(std::ptr::null_mut(), size as i32, size as i32, 1, 32, mask.as_ptr(), bgra.as_ptr()) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tray_dot_is_drawn_in_the_corner() {
        let size = 32u32;
        let plain = vec![0u8; (size * size * 4) as usize];
        let out = super::add_dot(size, &plain);
        let px = |x: u32, y: u32| {
            let i = ((y * size + x) * 4) as usize;
            [out[i], out[i + 1], out[i + 2], out[i + 3]]
        };
        let c = (size as f32 - size as f32 * 0.24 - 0.5) as u32;
        let p = px(c, c);
        assert!(p[1] > 180 && p[0] < 80 && p[3] == 255, "green, opaque in the dot: {p:?}");
        assert_eq!(px(2, 2), [0, 0, 0, 0], "rest of the icon unchanged");
    }
}
