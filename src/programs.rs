//! Program profiles: finds running programs by the file name of their .exe.
//!
//! Only the name is compared (e.g. `obs64.exe`), never a path, so updates or a
//! different install folder don't matter. Process names come from Windows and are
//! only ever compared, never run or opened.

use crate::ffi::*;
use std::collections::BTreeSet;

/// Longest file name Windows allows.
const MAX_NAME: usize = 255;

/// A plain .exe file name: no folders, no characters Windows forbids in names.
pub fn valid_exe_name(s: &str) -> bool {
    let s = s.trim();
    s.len() > 4
        && s.len() <= MAX_NAME
        && s.to_ascii_lowercase().ends_with(".exe")
        && !s.starts_with('.')
        && !s.chars().any(|c| c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
}

/// Lowercase file name of every running process, `None` if Windows won't say.
pub fn running() -> Option<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for_each_process(|_, name| {
        out.insert(name.to_lowercase());
    })?;
    Some(out)
}

/// Programs that have a visible main window right now (for picking one to add),
/// sorted by name, without this app and parts of Windows.
pub fn windowed() -> Vec<String> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: isize) -> BOOL {
        const GW_OWNER: u32 = 4;
        let pids = unsafe { &mut *(lparam as *mut BTreeSet<u32>) };
        let shown = unsafe { IsWindowVisible(hwnd) != 0 && GetWindow(hwnd, GW_OWNER).is_null() && GetWindowTextLengthW(hwnd) > 0 };
        if shown {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            pids.insert(pid);
        }
        1
    }
    let mut pids: BTreeSet<u32> = BTreeSet::new();
    unsafe { EnumWindows(collect, &mut pids as *mut _ as isize) };
    let me = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase())).unwrap_or_default();
    const SKIP: [&str; 6] = ["explorer.exe", "applicationframehost.exe", "textinputhost.exe", "systemsettings.exe", "shellexperiencehost.exe", "searchhost.exe"];
    let mut names: Vec<String> = Vec::new();
    let _ = for_each_process(|pid, name| {
        let lower = name.to_lowercase();
        if pids.contains(&pid) && valid_exe_name(&name) && lower != me && !SKIP.contains(&lower.as_str()) && !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    });
    names.sort_by_key(|n| n.to_lowercase());
    names
}

fn for_each_process(mut f: impl FnMut(u32, String)) -> Option<()> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut pe: PROCESSENTRY32W = std::mem::zeroed();
        pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut pe) != 0 {
            loop {
                f(pe.th32ProcessID, from_wide(&pe.szExeFile));
                if Process32NextW(snap, &mut pe) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exe_names() {
        for ok in ["obs64.exe", "Discord.EXE", "my game.exe", "a.b-c_d.exe"] {
            assert!(valid_exe_name(ok), "{ok}");
        }
        for bad in ["", ".exe", "obs64", "obs64.exe.lnk", "C:\\Tools\\obs64.exe", "..\\x.exe", "a/b.exe", "x?.exe", "a\u{0}.exe", ".hidden.exe"] {
            assert!(!valid_exe_name(bad), "{bad:?}");
        }
        assert!(!valid_exe_name(&format!("{}.exe", "a".repeat(260))));
    }

    #[test]
    fn this_process_is_found() {
        let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(running().unwrap().contains(&me));
    }
}
