// SPDX-License-Identifier: GPL-3.0-or-later
//! Preview window: shows the virtual display's content in a regular
//! window on the real monitor (own thread, plain Win32/GDI).
//!
//! Moving the mouse over the window shows a toolbar at the bottom:
//! "On top", "50 %" and "100 %". Right-click also toggles "On top".

use crate::ffi::*;
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Topmost,
    Scale(u32),
}

const TOOLBAR_SHOW: Duration = Duration::from_millis(2500);

/// Color for GDI (0x00BBGGRR).
const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

const CLASS: &str = "SteamPlayScreenChangerViewer";
const TIMER_ID: usize = 1;

struct State {
    src: RECT,
    mem_dc: HDC,
    mem_bmp: HBITMAP,
    old_bmp: HGDIOBJ,
    size: (i32, i32),
    topmost: bool,
    toolbar_until: Option<Instant>,
    buttons: Vec<(RECT, Action)>,
    font: HGDIOBJ,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

pub struct Viewer {
    thread_id: u32,
    handle: Option<thread::JoinHandle<()>>,
    alive: std::sync::Arc<AtomicU32>,
    /// The preview window, 0 until it exists
    hwnd: std::sync::Arc<AtomicIsize>,
    /// The screen area it shows
    src: RECT,
}

impl Viewer {
    /// Opens the preview for the screen area `src`, centered on `host` (work area).
    pub fn open(src: RECT, host: RECT, fps: u32) -> Viewer {
        let alive = std::sync::Arc::new(AtomicU32::new(0));
        let alive2 = alive.clone();
        let hwnd = std::sync::Arc::new(AtomicIsize::new(0));
        let hwnd2 = hwnd.clone();
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let handle = thread::Builder::new()
            .name("viewer".into())
            .spawn(move || unsafe { run(src, host, fps, tx, alive2, hwnd2) })
            .ok();
        let thread_id = rx.recv().unwrap_or(0);
        Viewer { thread_id, handle, alive, hwnd, src }
    }

    /// The screen area the preview shows.
    pub fn src(&self) -> RECT {
        self.src
    }

    /// The preview window while it is open.
    pub fn hwnd(&self) -> Option<HWND> {
        let h = self.hwnd.load(Ordering::Relaxed);
        (self.is_open() && h != 0).then_some(h as HWND)
    }

    pub fn is_open(&self) -> bool {
        self.alive.load(Ordering::Relaxed) == 1
    }

    pub fn close(mut self) {
        self.close_inner();
    }

    fn close_inner(&mut self) {
        if self.thread_id != 0 {
            unsafe {
                PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
            }
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.close_inner();
    }
}

unsafe fn run(src: RECT, host: RECT, fps: u32, tx: std::sync::mpsc::Sender<u32>, alive: std::sync::Arc<AtomicU32>, hwnd_out: std::sync::Arc<AtomicIsize>) {
    let _ = tx.send(GetCurrentThreadId());
    let hinst = GetModuleHandleW(null());
    let class = wide(CLASS);
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_DBLCLKS,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: null_mut(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
        hbrBackground: GetStockObject(BLACK_BRUSH),
        lpszMenuName: null(),
        lpszClassName: class.as_ptr(),
        hIconSm: null_mut(),
    };
    RegisterClassExW(&wc); // fails the second time, which just means the class exists

    // Window size: the source's aspect ratio, at most 60 % of the work area
    let (sw, sh) = (src.width().max(1) as f64, src.height().max(1) as f64);
    let scale = (host.width() as f64 * 0.6 / sw).min(host.height() as f64 * 0.6 / sh).min(1.0);
    let (cw, ch) = ((sw * scale) as i32, (sh * scale) as i32);
    let mut r = RECT { left: 0, top: 0, right: cw, bottom: ch };
    AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
    let (ww, wh) = (r.width(), r.height());
    let x = host.left + (host.width() - ww) / 2;
    let y = host.top + (host.height() - wh) / 2;

    STATE.with(|s| {
        *s.borrow_mut() = Some(State {
            src,
            mem_dc: null_mut(),
            mem_bmp: null_mut(),
            old_bmp: null_mut(),
            size: (0, 0),
            topmost: false,
            toolbar_until: Some(Instant::now() + Duration::from_secs(4)),
            buttons: Vec::new(),
            font: CreateFontW(-15, 0, 0, 0, FW_SEMIBOLD, 0, 0, 0, 1, 0, 0, CLEARTYPE_QUALITY, 0, wide("Segoe UI").as_ptr()),
        })
    });

    let title = wide(&trf!(
        "Vorschau: virtueller Bildschirm {} × {} (wird gestreamt)",
        "Preview: virtual display {} × {} (being streamed)",
        src.width(),
        src.height()
    ));
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        title.as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        x,
        y,
        ww,
        wh,
        null_mut(),
        null_mut(),
        hinst,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    hwnd_out.store(hwnd as isize, Ordering::Relaxed);
    alive.store(1, Ordering::Relaxed);
    SetTimer(hwnd, TIMER_ID, 1000 / fps.clamp(5, 60), null());

    let mut msg: MSG = std::mem::zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    alive.store(0, Ordering::Relaxed);
    if IsWindow(hwnd) != 0 {
        KillTimer(hwnd, TIMER_ID);
        DestroyWindow(hwnd);
    }
    STATE.with(|s| {
        if let Some(st) = s.borrow_mut().take() {
            free_backbuffer(&st);
            if !st.font.is_null() {
                DeleteObject(st.font);
            }
        }
    });
}

/// Draws the floating toolbar at the bottom center and remembers the buttons.
unsafe fn draw_toolbar(dc: HDC, st: &mut State, cw: i32, ch: i32) {
    st.buttons.clear();
    if !st.toolbar_until.is_some_and(|t| Instant::now() < t) {
        return;
    }
    let items: [(&str, i32, Action); 3] =
        [(tr!("Im Vordergrund", "On top"), 150, Action::Topmost), ("50 %", 66, Action::Scale(50)), ("100 %", 74, Action::Scale(100))];
    let (pad, gap, bh) = (5, 4, 34);
    let total: i32 = items.iter().map(|i| i.1).sum::<i32>() + gap * (items.len() as i32 - 1) + pad * 2;
    let bar = RECT { left: (cw - total) / 2, top: ch - bh - pad * 2 - 18, right: (cw + total) / 2, bottom: ch - 18 };
    if bar.left < 4 || bar.top < 4 {
        return; // window too small
    }
    let null_pen = GetStockObject(NULL_PEN);
    let old_pen = SelectObject(dc, null_pen);
    let bar_brush = CreateSolidBrush(rgb(28, 28, 30));
    let old_brush = SelectObject(dc, bar_brush);
    RoundRect(dc, bar.left, bar.top, bar.right + 1, bar.bottom + 1, 24, 24);
    SetBkMode(dc, TRANSPARENT);
    let old_font = SelectObject(dc, st.font);
    let mut x = bar.left + pad;
    for (label, w, action) in items {
        let mut r = RECT { left: x, top: bar.top + pad, right: x + w, bottom: bar.top + pad + bh };
        let active = action == Action::Topmost && st.topmost;
        if active {
            let b = CreateSolidBrush(rgb(18, 52, 90));
            SelectObject(dc, b);
            RoundRect(dc, r.left, r.top, r.right + 1, r.bottom + 1, 16, 16);
            SelectObject(dc, bar_brush);
            DeleteObject(b);
            SetTextColor(dc, rgb(140, 196, 255));
        } else {
            SetTextColor(dc, rgb(245, 245, 247));
        }
        let text = wide(label);
        DrawTextW(dc, text.as_ptr(), -1, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        st.buttons.push((r, action));
        x += w + gap;
    }
    SelectObject(dc, old_font);
    SelectObject(dc, old_brush);
    SelectObject(dc, old_pen);
    DeleteObject(bar_brush);
}

unsafe fn set_topmost(hwnd: HWND, top: bool) {
    SetWindowPos(hwnd, if top { HWND_TOPMOST } else { HWND_NOTOPMOST }, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
}

unsafe fn free_backbuffer(st: &State) {
    if !st.mem_dc.is_null() {
        SelectObject(st.mem_dc, st.old_bmp);
        DeleteObject(st.mem_bmp);
        DeleteDC(st.mem_dc);
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = std::mem::zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client);
    let (cw, ch) = (client.width().max(1), client.height().max(1));

    STATE.with(|s| {
        let mut guard = s.borrow_mut();
        let Some(st) = guard.as_mut() else { return };
        if st.size != (cw, ch) || st.mem_dc.is_null() {
            free_backbuffer(st);
            st.mem_dc = CreateCompatibleDC(hdc);
            st.mem_bmp = CreateCompatibleBitmap(hdc, cw, ch);
            st.old_bmp = SelectObject(st.mem_dc, st.mem_bmp);
            st.size = (cw, ch);
        }
        let mem = st.mem_dc;
        FillRect(mem, &client, GetStockObject(BLACK_BRUSH));

        // target area with the same aspect ratio
        let (sw, sh) = (st.src.width().max(1) as f64, st.src.height().max(1) as f64);
        let scale = (cw as f64 / sw).min(ch as f64 / sh);
        let (dw, dh) = ((sw * scale) as i32, (sh * scale) as i32);
        let (dx, dy) = ((cw - dw) / 2, (ch - dh) / 2);

        let screen = GetDC(null_mut());
        SetStretchBltMode(mem, HALFTONE);
        SetBrushOrgEx(mem, 0, 0, null_mut());
        StretchBlt(mem, dx, dy, dw, dh, screen, st.src.left, st.src.top, st.src.width(), st.src.height(), SRCCOPY);
        ReleaseDC(null_mut(), screen);

        // draw the mouse cursor
        let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, flags: 0, hCursor: null_mut(), ptScreenPos: POINT::default() };
        if GetCursorInfo(&mut ci) != 0 && ci.flags & CURSOR_SHOWING != 0 && st.src.contains(ci.ptScreenPos.x, ci.ptScreenPos.y) {
            let mut ii: ICONINFO = std::mem::zeroed();
            let (mut hx, mut hy) = (0, 0);
            if GetIconInfo(ci.hCursor, &mut ii) != 0 {
                hx = ii.xHotspot as i32;
                hy = ii.yHotspot as i32;
                if !ii.hbmMask.is_null() {
                    DeleteObject(ii.hbmMask);
                }
                if !ii.hbmColor.is_null() {
                    DeleteObject(ii.hbmColor);
                }
            }
            let px = dx + ((ci.ptScreenPos.x - st.src.left) as f64 * scale) as i32 - hx;
            let py = dy + ((ci.ptScreenPos.y - st.src.top) as f64 * scale) as i32 - hy;
            DrawIconEx(mem, px, py, ci.hCursor, 0, 0, 0, null_mut(), DI_NORMAL | DI_DEFAULTSIZE);
        }

        draw_toolbar(mem, st, cw, ch);
        BitBlt(hdc, 0, 0, cw, ch, mem, 0, 0, SRCCOPY);
    });
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_TIMER => {
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_PAINT => {
            paint(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEMOVE => {
            STATE.with(|s| {
                if let Some(st) = s.borrow_mut().as_mut() {
                    st.toolbar_until = Some(Instant::now() + TOOLBAR_SHOW);
                }
            });
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            let hit = STATE.with(|s| {
                let g = s.borrow();
                g.as_ref().and_then(|st| st.buttons.iter().find(|(r, _)| r.contains(x, y)).map(|(_, a)| (*a, st.src)))
            });
            match hit {
                Some((Action::Topmost, _)) => {
                    let top = STATE.with(|s| {
                        let mut g = s.borrow_mut();
                        g.as_mut().map(|st| {
                            st.topmost = !st.topmost;
                            st.topmost
                        })
                    });
                    set_topmost(hwnd, top.unwrap_or(false));
                }
                Some((Action::Scale(pct), src)) => {
                    let mut r = RECT { left: 0, top: 0, right: src.width() * pct as i32 / 100, bottom: src.height() * pct as i32 / 100 };
                    AdjustWindowRectEx(&mut r, WS_OVERLAPPEDWINDOW, 0, 0);
                    SetWindowPos(hwnd, null_mut(), 0, 0, r.width(), r.height(), SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                }
                None => {}
            }
            0
        }
        WM_RBUTTONUP | WM_LBUTTONDBLCLK => {
            let top = STATE.with(|s| {
                let mut g = s.borrow_mut();
                match g.as_mut() {
                    Some(st) => {
                        st.topmost = !st.topmost;
                        st.topmost
                    }
                    None => false,
                }
            });
            set_topmost(hwnd, top);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
