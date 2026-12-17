// SPDX-License-Identifier: GPL-3.0-or-later
//! Simple event log: kept in memory (for the UI) and appended to log.txt.

use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

const MAX_LINES: usize = 500;
const MAX_FILE: u64 = 1024 * 1024;

static LINES: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
static REPAINT: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

fn lines() -> &'static Mutex<VecDeque<String>> {
    LINES.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn set_repaint(f: Box<dyn Fn() + Send + Sync>) {
    let _ = REPAINT.set(f);
}

pub fn repaint() {
    if let Some(f) = REPAINT.get() {
        f();
    }
}

/// Local time without an extra crate (via the Windows time zone).
fn local_time() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SYSTEMTIME {
        y: u16,
        m: u16,
        dow: u16,
        d: u16,
        h: u16,
        min: u16,
        s: u16,
        ms: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(st: *mut SYSTEMTIME);
    }
    let mut st = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut st) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", st.y, st.m, st.d, st.h, st.min, st.s)
}

/// Time as "HH:MM" for the UI.
pub fn clock() -> String {
    local_time()[11..16].to_string()
}

pub fn log(msg: impl AsRef<str>) {
    let line = format!("[{}] {}", local_time(), msg.as_ref());
    {
        let mut l = lines().lock().unwrap();
        l.push_back(line.clone());
        while l.len() > MAX_LINES {
            l.pop_front();
        }
    }
    let path = crate::config::log_path();
    if std::fs::metadata(&path).map(|m| m.len() > MAX_FILE).unwrap_or(false) {
        let _ = std::fs::rename(&path, path.with_extension("old.txt"));
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
    repaint();
}

pub fn snapshot() -> Vec<String> {
    lines().lock().unwrap().iter().cloned().collect()
}
