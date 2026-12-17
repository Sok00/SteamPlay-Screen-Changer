// SPDX-License-Identifier: GPL-3.0-or-later
//! Talks to the separately installed "Parsec Virtual Display Driver" (Parsec VDD).
//!
//! The driver is freeware by Parsec and is NOT part of this program; it is
//! neither shipped nor linked. This module only talks to it through its
//! device interface (DeviceIoControl). The interface description comes
//! from the MIT-licensed project https://github.com/nomi-san/parsec-vdd.
//!
//! Important: the driver removes all virtual displays unless it regularly gets
//! an "update" call. So if this program crashes, the virtual display
//! disappears on its own.

use crate::ffi::*;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const ADAPTER_GUID: GUID = GUID {
    data1: 0x00b4_1627,
    data2: 0x04c4,
    data3: 0x429e,
    data4: [0xa2, 0x6e, 0x02, 0x65, 0xcf, 0x50, 0xc8, 0xfa],
};

const IOCTL_ADD: u32 = 0x0022_e004;
const IOCTL_REMOVE: u32 = 0x0022_a008;
const IOCTL_UPDATE: u32 = 0x0022_a00c;

pub const DOWNLOAD_URL: &str = "https://github.com/nomi-san/parsec-vdd#-parsec-vdd";

struct DeviceHandle(HANDLE);
// SAFETY: a file handle may be used across threads; all access also
// goes through a mutex.
unsafe impl Send for DeviceHandle {}

pub struct ParsecVdd {
    handle: Arc<Mutex<DeviceHandle>>,
    running: Arc<AtomicBool>,
    pinger: Option<thread::JoinHandle<()>>,
}

/// Device interface path, if the driver is installed and running.
pub fn device_path() -> Option<String> {
    unsafe {
        let set = SetupDiGetClassDevsW(&ADAPTER_GUID, null(), null_mut(), DIGCF_PRESENT | DIGCF_DEVICEINTERFACE);
        if set == INVALID_HANDLE_VALUE || set.is_null() {
            return None;
        }
        let mut result = None;
        let mut idx = 0;
        loop {
            let mut data: SP_DEVICE_INTERFACE_DATA = std::mem::zeroed();
            data.cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, null(), &ADAPTER_GUID, idx, &mut data) == 0 {
                break;
            }
            idx += 1;
            let mut required = 0u32;
            SetupDiGetDeviceInterfaceDetailW(set, &data, null_mut(), 0, &mut required, null_mut());
            if required == 0 {
                continue;
            }
            // SP_DEVICE_INTERFACE_DETAIL_DATA_W: DWORD cbSize + WCHAR DevicePath[]
            let mut buf = vec![0u8; required as usize + 8];
            let cb: u32 = if std::mem::size_of::<usize>() == 8 { 8 } else { 6 };
            buf[..4].copy_from_slice(&cb.to_le_bytes());
            if SetupDiGetDeviceInterfaceDetailW(set, &data, buf.as_mut_ptr() as *mut c_void, required, null_mut(), null_mut()) != 0 {
                let chars: Vec<u16> = buf[4..required as usize]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                result = Some(from_wide(&chars));
                break;
            }
        }
        SetupDiDestroyDeviceInfoList(set);
        result
    }
}

pub fn is_installed() -> bool {
    device_path().is_some()
}

fn io_control(handle: HANDLE, code: u32, input: &[u8]) -> Result<u32, String> {
    unsafe {
        let mut in_buf = [0u8; 32];
        let n = input.len().min(32);
        in_buf[..n].copy_from_slice(&input[..n]);
        let mut out: u32 = 0;
        let event = CreateEventW(null(), 1, 0, null());
        if event.is_null() {
            return Err(tr!("CreateEvent fehlgeschlagen", "CreateEvent failed").into());
        }
        let mut ovl = Box::new(OVERLAPPED { Internal: 0, InternalHigh: 0, Offset: 0, OffsetHigh: 0, hEvent: event });
        DeviceIoControl(
            handle,
            code,
            in_buf.as_ptr() as *const c_void,
            in_buf.len() as u32,
            &mut out as *mut u32 as *mut c_void,
            4,
            null_mut(),
            &mut *ovl,
        );
        let mut transferred = 0u32;
        let ok = GetOverlappedResultEx(handle, &mut *ovl, &mut transferred, 5000, 0);
        if ok == 0 {
            // Cancel the request and wait for it before the buffers are freed.
            CancelIoEx(handle, &mut *ovl);
            GetOverlappedResult(handle, &mut *ovl, &mut transferred, 1);
            CloseHandle(event);
            return Err(trf!("Treiber antwortet nicht (IOCTL 0x{code:08x})", "Driver doesn't respond (IOCTL 0x{code:08x})"));
        }
        CloseHandle(event);
        Ok(out)
    }
}

impl ParsecVdd {
    /// Opens the driver and starts the periodic "update" (keep-alive).
    pub fn open() -> Result<Self, String> {
        let path = device_path().ok_or_else(|| tr!("Parsec Virtual Display Driver ist nicht installiert", "Parsec Virtual Display Driver isn't installed").to_string())?;
        let w = wide(&path);
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_NO_BUFFERING | FILE_FLAG_OVERLAPPED | FILE_FLAG_WRITE_THROUGH,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            return Err(trf!("Parsec-Treiber kann nicht geöffnet werden ({})", "Can't open the Parsec driver ({})", std::io::Error::last_os_error()));
        }
        let handle = Arc::new(Mutex::new(DeviceHandle(h)));
        let running = Arc::new(AtomicBool::new(true));
        let (h2, r2) = (handle.clone(), running.clone());
        let pinger = thread::Builder::new()
            .name("parsec-keepalive".into())
            .spawn(move || {
                while r2.load(Ordering::Relaxed) {
                    {
                        let g = h2.lock().unwrap();
                        let _ = io_control(g.0, IOCTL_UPDATE, &[]);
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { handle, running, pinger: Some(pinger) })
    }

    /// Adds a virtual display and returns its index.
    pub fn add_display(&self) -> Result<u32, String> {
        let g = self.handle.lock().unwrap();
        let idx = io_control(g.0, IOCTL_ADD, &[])?;
        let _ = io_control(g.0, IOCTL_UPDATE, &[]);
        Ok(idx)
    }

    pub fn remove_display(&self, index: u32) -> Result<(), String> {
        let g = self.handle.lock().unwrap();
        // Index as a 16-bit big-endian value
        let data = [((index >> 8) & 0xFF) as u8, (index & 0xFF) as u8];
        io_control(g.0, IOCTL_REMOVE, &data)?;
        let _ = io_control(g.0, IOCTL_UPDATE, &[]);
        Ok(())
    }
}

impl Drop for ParsecVdd {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        if let Some(t) = self.pinger.take() {
            let _ = t.join();
        }
        let g = self.handle.lock().unwrap();
        unsafe {
            CloseHandle(g.0);
        }
    }
}

/// Reads the custom resolutions stored for the driver (HKLM\SOFTWARE\Parsec\vdd\0..4).
pub fn custom_resolutions() -> Vec<(u32, u32, u32, u32)> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;
    let mut out = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for slot in 0..5u32 {
        if let Ok(k) = hklm.open_subkey(format!("SOFTWARE\\Parsec\\vdd\\{slot}")) {
            let w: u32 = k.get_value("width").unwrap_or(0);
            let h: u32 = k.get_value("height").unwrap_or(0);
            let hz: u32 = k.get_value("hz").unwrap_or(0);
            if w > 0 && h > 0 {
                out.push((slot, w, h, hz));
            }
        }
    }
    out
}

/// Adds a custom resolution to the driver (asks for admin rights)
/// and restarts the driver so it picks it up.
pub fn register_custom_resolution(width: u32, height: u32, hz: u32) -> Result<String, String> {
    let existing = custom_resolutions();
    if existing.iter().any(|&(_, w, h, z)| w == width && h == height && z == hz) {
        return Ok(tr!("Diese Auflösung steht schon im Treiber.", "This resolution is already in the driver.").into());
    }
    let slot = (0..5u32).find(|s| !existing.iter().any(|e| e.0 == *s)).unwrap_or(4);
    let script = format!(
        "$p='HKLM:\\SOFTWARE\\Parsec\\vdd\\{slot}'; New-Item -Path $p -Force | Out-Null; \
         New-ItemProperty -Path $p -Name width -Value {width} -PropertyType DWord -Force | Out-Null; \
         New-ItemProperty -Path $p -Name height -Value {height} -PropertyType DWord -Force | Out-Null; \
         New-ItemProperty -Path $p -Name hz -Value {hz} -PropertyType DWord -Force | Out-Null; \
         Get-PnpDevice -FriendlyName 'Parsec Virtual Display Adapter' -ErrorAction SilentlyContinue | \
         ForEach-Object {{ pnputil /restart-device $_.InstanceId | Out-Null }}"
    );
    let params = format!("-NoProfile -WindowStyle Hidden -Command \"{script}\"");
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("runas").as_ptr(),
            wide("powershell.exe").as_ptr(),
            wide(&params).as_ptr(),
            null(),
            0,
        )
    };
    if (r as isize) > 32 {
        Ok(trf!("Auflösung {width} × {height} @ {hz} Hz kommt in Platz {slot}. Danach das Profil einmal testen.", "Resolution {width} × {height} @ {hz} Hz goes into slot {slot}. Test the profile once afterwards."))
    } else {
        Err(tr!("Eintragen abgebrochen oder fehlgeschlagen (Administratorrechte nötig).", "Cancelled or failed (needs admin rights).").into())
    }
}
