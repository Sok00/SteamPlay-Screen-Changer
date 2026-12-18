// SPDX-License-Identifier: GPL-3.0-or-later
//! List displays, set resolutions, change the layout and the main display.

use crate::ffi::*;
use serde::{Deserialize, Serialize};
use std::ptr::{null, null_mut};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct DisplayInfo {
    /// e.g. `\\.\DISPLAY1` (valid for this session)
    pub device: String,
    /// Graphics adapter name, e.g. "NVIDIA GeForce RTX 3080"
    pub adapter: String,
    /// Monitor display name
    pub monitor_name: String,
    /// stable monitor id (device interface path)
    pub monitor_id: String,
    pub attached: bool,
    pub primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub bpp: u32,
}

impl DisplayInfo {
    pub fn rect(&self) -> RECT {
        RECT {
            left: self.x,
            top: self.y,
            right: self.x + self.width as i32,
            bottom: self.y + self.height as i32,
        }
    }

    pub fn short_device(&self) -> String {
        self.device.trim_start_matches("\\\\.\\").to_string()
    }

    pub fn label(&self) -> String {
        let mut s = format!("{} ({})", self.monitor_name, self.short_device());
        if self.primary {
            s.push_str(tr!(" – Hauptbildschirm", " – main display"));
        }
        s
    }

    pub fn is_parsec(&self) -> bool {
        self.adapter.to_lowercase().contains("parsec")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}×{} @ {} Hz", self.width, self.height, self.hz)
    }
}

fn read_settings(device: &str, mode: u32) -> Option<DEVMODEW> {
    let name = wide(device);
    let mut dm = DEVMODEW::new();
    let ok = unsafe { EnumDisplaySettingsExW(name.as_ptr(), mode, &mut dm, 0) };
    if ok != 0 {
        Some(dm)
    } else {
        None
    }
}

/// All display outputs (without mirror drivers). `include_detached` also includes
/// outputs whose monitor is connected but not active.
pub fn list_displays(include_detached: bool) -> Vec<DisplayInfo> {
    let mut out = Vec::new();
    let mut i = 0u32;
    loop {
        let mut dd = DISPLAY_DEVICEW::new();
        if unsafe { EnumDisplayDevicesW(null(), i, &mut dd, 0) } == 0 {
            break;
        }
        i += 1;
        if dd.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER != 0 {
            continue;
        }
        let device = from_wide(&dd.DeviceName);
        let attached = dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0;

        // Monitor an diesem Ausgang
        let mut mon = DISPLAY_DEVICEW::new();
        let dev_w = wide(&device);
        let has_monitor = unsafe { EnumDisplayDevicesW(dev_w.as_ptr(), 0, &mut mon, EDD_GET_DEVICE_INTERFACE_NAME) } != 0;
        if !attached && (!include_detached || !has_monitor) {
            continue;
        }
        let mut monitor_name = if has_monitor { from_wide(&mon.DeviceString) } else { String::new() };
        // "Generic Monitor (MSI MPG341CQR)" -> "MSI MPG341CQR"
        if let (Some(a), true) = (monitor_name.find('('), monitor_name.ends_with(')')) {
            monitor_name = monitor_name[a + 1..monitor_name.len() - 1].to_string();
        }
        if monitor_name.is_empty() {
            monitor_name = tr!("Unbekannter Bildschirm", "Unknown display").into();
        }
        let monitor_id = if has_monitor { from_wide(&mon.DeviceID) } else { String::new() };

        let mut info = DisplayInfo {
            device: device.clone(),
            adapter: from_wide(&dd.DeviceString),
            monitor_name,
            monitor_id,
            attached,
            primary: dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0,
            ..Default::default()
        };
        let cur = if attached {
            read_settings(&device, ENUM_CURRENT_SETTINGS)
        } else {
            read_settings(&device, ENUM_REGISTRY_SETTINGS)
        };
        if let Some(dm) = cur {
            info.x = dm.dmPositionX;
            info.y = dm.dmPositionY;
            info.width = dm.dmPelsWidth;
            info.height = dm.dmPelsHeight;
            info.hz = dm.dmDisplayFrequency;
            info.bpp = dm.dmBitsPerPel;
        }
        out.push(info);
    }
    out
}

pub fn find_display(device: &str) -> Option<DisplayInfo> {
    list_displays(true).into_iter().find(|d| d.device.eq_ignore_ascii_case(device))
}

/// Finds a display by its stable id first, then by device name.
pub fn resolve_display(monitor_id: &str, device: &str, include_detached: bool) -> Option<DisplayInfo> {
    let all = list_displays(include_detached);
    if !monitor_id.is_empty() {
        if let Some(d) = all.iter().find(|d| d.monitor_id.eq_ignore_ascii_case(monitor_id)) {
            return Some(d.clone());
        }
    }
    if !device.is_empty() {
        if let Some(d) = all.iter().find(|d| d.device.eq_ignore_ascii_case(device)) {
            return Some(d.clone());
        }
    }
    None
}

pub fn primary_display() -> Option<DisplayInfo> {
    list_displays(false).into_iter().find(|d| d.primary)
}

/// All modes the driver offers (32 bit), sorted descending.
pub fn list_modes(device: &str) -> Vec<Mode> {
    let name = wide(device);
    let mut modes: Vec<Mode> = Vec::new();
    let mut i = 0u32;
    loop {
        let mut dm = DEVMODEW::new();
        if unsafe { EnumDisplaySettingsExW(name.as_ptr(), i, &mut dm, 0) } == 0 {
            break;
        }
        i += 1;
        if dm.dmBitsPerPel != 0 && dm.dmBitsPerPel != 32 {
            continue;
        }
        let m = Mode { width: dm.dmPelsWidth, height: dm.dmPelsHeight, hz: dm.dmDisplayFrequency };
        if m.width == 0 || m.height == 0 {
            continue;
        }
        if !modes.contains(&m) {
            modes.push(m);
        }
    }
    modes.sort_by(|a, b| {
        (b.width * b.height, b.width, b.hz).cmp(&(a.width * a.height, a.width, a.hz))
    });
    modes
}

/// The exact mode, else the same resolution with the closest refresh rate,
/// else the most similar resolution.
pub fn best_mode(device: &str, want: Mode) -> Option<Mode> {
    let modes = list_modes(device);
    if modes.is_empty() {
        return None;
    }
    if modes.contains(&want) {
        return Some(want);
    }
    let same_res: Vec<&Mode> = modes.iter().filter(|m| m.width == want.width && m.height == want.height).collect();
    if let Some(m) = same_res.iter().min_by_key(|m| (m.hz as i64 - want.hz as i64).abs()) {
        return Some(**m);
    }
    let want_aspect = want.width as f64 / want.height as f64;
    modes
        .iter()
        .min_by(|a, b| {
            let score = |m: &Mode| {
                let aspect = m.width as f64 / m.height as f64;
                let area = (m.width as f64 * m.height as f64 - want.width as f64 * want.height as f64).abs()
                    / (want.width as f64 * want.height as f64);
                (aspect - want_aspect).abs() * 4.0 + area + (m.hz as f64 - want.hz as f64).abs() / 1000.0
            };
            score(a).partial_cmp(&score(b)).unwrap_or(std::cmp::Ordering::Equal)
        })
        .copied()
}

pub fn result_text(code: i32) -> String {
    match code {
        0 => "erfolgreich".into(),
        1 => tr!("Neustart erforderlich", "restart required").into(),
        -1 => tr!("Treiber hat die Änderung abgelehnt", "the driver rejected the change").into(),
        -2 => tr!("Modus wird nicht unterstützt", "mode not supported").into(),
        -3 => tr!("Registry konnte nicht geschrieben werden", "couldn't write to the registry").into(),
        -4 => tr!("ungültige Flags", "invalid flags").into(),
        -5 => tr!("ungültige Parameter", "invalid parameters").into(),
        -6 => tr!("Grafikkarte im VGA-Modus", "graphics card is in VGA mode").into(),
        c => trf!("Fehlercode {c}", "error code {c}"),
    }
}

fn check(code: i32, what: &str) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("{what}: {}", result_text(code)))
    }
}

/// Sets the resolution right away without saving it permanently.
/// (So a Windows restart always brings the old resolution back.)
pub fn set_mode_dynamic(device: &str, mode: Mode) -> Result<(), String> {
    let name = wide(device);
    let mut dm = DEVMODEW::new();
    dm.dmPelsWidth = mode.width;
    dm.dmPelsHeight = mode.height;
    dm.dmDisplayFrequency = mode.hz;
    dm.dmBitsPerPel = 32;
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_BITSPERPEL;
    let mut code = unsafe { ChangeDisplaySettingsExW(name.as_ptr(), &dm, null_mut(), 0, null()) };
    if code == -2 {
        // ohne Farbtiefe erneut versuchen
        dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
        code = unsafe { ChangeDisplaySettingsExW(name.as_ptr(), &dm, null_mut(), 0, null()) };
    }
    check(code, &trf!("Auflösung {mode} setzen", "Set resolution {mode}"))
}

/// Resets a display to the settings saved in the registry.
pub fn reset_to_registry(device: &str) -> Result<(), String> {
    let name = wide(device);
    let code = unsafe { ChangeDisplaySettingsExW(name.as_ptr(), null(), null_mut(), 0, null()) };
    check(code, tr!("Auf gespeicherte Auflösung zurücksetzen", "Reset to saved resolution"))
}

/// Stages a change (takes effect with [`commit`]).
pub fn stage(device: &str, mode: Option<Mode>, pos: Option<(i32, i32)>, primary: bool) -> Result<(), String> {
    let name = wide(device);
    let mut dm = DEVMODEW::new();
    if let Some(m) = mode {
        dm.dmPelsWidth = m.width;
        dm.dmPelsHeight = m.height;
        dm.dmDisplayFrequency = m.hz;
        dm.dmFields |= DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY;
    }
    if let Some((x, y)) = pos {
        dm.dmPositionX = x;
        dm.dmPositionY = y;
        dm.dmFields |= DM_POSITION;
    }
    let mut flags = CDS_UPDATEREGISTRY | CDS_NORESET;
    if primary {
        flags |= CDS_SET_PRIMARY;
    }
    let code = unsafe { ChangeDisplaySettingsExW(name.as_ptr(), &dm, null_mut(), flags, null()) };
    check(code, &format!("{} vorbereiten", device.trim_start_matches("\\\\.\\")))
}

/// Detaches a display from the desktop (takes effect with [`commit`]).
pub fn stage_detach(device: &str) -> Result<(), String> {
    let name = wide(device);
    let mut dm = DEVMODEW::new();
    dm.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_POSITION;
    let code = unsafe {
        ChangeDisplaySettingsExW(name.as_ptr(), &dm, null_mut(), CDS_UPDATEREGISTRY | CDS_NORESET, null())
    };
    check(code, tr!("Bildschirm deaktivieren", "Turn off display"))
}

/// Applies all staged changes.
pub fn commit() -> Result<(), String> {
    let code = unsafe { ChangeDisplaySettingsExW(null(), null(), null_mut(), 0, null()) };
    check(code, tr!("Bildschirmanordnung anwenden", "Apply display layout"))
}

/// Restores a saved layout (positions, resolutions, main display).
/// `park` = another display to move off to the right (e.g. the virtual one).
pub fn restore_layout(saved: &[DisplayInfo], park: Option<&str>) -> Result<(), String> {
    let current = list_displays(true);
    let mut right_edge = 0;
    let mut errors = Vec::new();
    // The former main display first, so Windows reliably takes it as primary.
    let mut ordered: Vec<&DisplayInfo> = saved.iter().collect();
    ordered.sort_by_key(|d| !d.primary);
    for d in ordered {
        if !current.iter().any(|c| c.device.eq_ignore_ascii_case(&d.device)) {
            continue; // display no longer exists
        }
        if d.monitor_id.is_empty() {
            continue; // placeholder Windows kept while every monitor was off
        }
        right_edge = right_edge.max(d.x + d.width as i32);
        let mode = if d.width > 0 { Some(Mode { width: d.width, height: d.height, hz: d.hz }) } else { None };
        if let Err(e) = stage(&d.device, mode, Some((d.x, d.y)), d.primary) {
            errors.push(e);
        }
    }
    if let Some(p) = park {
        if current.iter().any(|c| c.device.eq_ignore_ascii_case(p) && c.attached)
            && !saved.iter().any(|s| s.device.eq_ignore_ascii_case(p))
        {
            if let Err(e) = stage(p, None, Some((right_edge, 0)), false) {
                errors.push(e);
            }
        }
    }
    commit()?;
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

/// Checks whether the current layout matches the saved one.
pub fn layout_matches(saved: &[DisplayInfo]) -> bool {
    let current = list_displays(false);
    saved.iter().all(|s| {
        current.iter().any(|c| {
            c.device.eq_ignore_ascii_case(&s.device)
                && c.x == s.x
                && c.y == s.y
                && c.primary == s.primary
                && c.width == s.width
                && c.height == s.height
        })
    })
}

/// Work area (without taskbar) of the monitor at a point.
pub fn work_area_at(x: i32, y: i32) -> Option<(RECT, RECT)> {
    unsafe {
        let mon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return None;
        }
        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return None;
        }
        Some((mi.rcMonitor, mi.rcWork))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read-only: nothing about the display is changed.
    #[test]
    fn enumerates_current_setup() {
        let all = list_displays(false);
        assert!(!all.is_empty(), "mindestens ein aktiver Bildschirm");
        let primary = all.iter().find(|d| d.primary).expect("primary display");
        assert_eq!((primary.x, primary.y), (0, 0));
        let modes = list_modes(&primary.device);
        let cur = Mode { width: primary.width, height: primary.height, hz: primary.hz };
        // A virtual display (e.g. Parsec VDD while the monitor is off) may run a
        // mode it doesn't list, so the mode check only applies to real monitors.
        if !primary.is_parsec() {
            assert!(modes.contains(&cur), "current mode {cur} is missing from the mode list");
            assert_eq!(best_mode(&primary.device, cur), Some(cur));
        }
        println!("{} | {} Modi | aktuell {cur}", primary.label(), modes.len());
    }
}
