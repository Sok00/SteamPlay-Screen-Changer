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
    let found = find_main_window();
    if !found.is_null() {
        MAIN_HWND.store(found as isize, Ordering::Relaxed);
    }
    found
}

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

pub fn main_visible() -> bool {
    let h = main_hwnd();
    !h.is_null() && unsafe { IsWindowVisible(h) } != 0
}

fn monitor_rect_of_window(hwnd: HWND) -> Option<RECT> {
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

/// Registers Ctrl+Alt+Shift+V and sends `msg` through `tx` on every press.
pub fn spawn_hotkey_thread<T: Send + Clone + 'static>(tx: Sender<T>, msg: T) {
    let _ = thread::Builder::new().name("hotkey".into()).spawn(move || unsafe {
        if RegisterHotKey(null_mut(), 1, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, 0x56) == 0 {
            crate::logger::log(trf!("Tastenkürzel {} konnte nicht registriert werden (schon belegt?).", "Couldn't register the shortcut {} (already in use?).", hotkey_text()));
            return;
        }
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if m.message == WM_HOTKEY && tx.send(msg.clone()).is_err() {
                break;
            }
        }
        UnregisterHotKey(null_mut(), 1);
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
