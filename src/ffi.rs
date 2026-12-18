// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal hand-written Win32 bindings (only what the app needs).
#![allow(non_snake_case, non_camel_case_types, dead_code, clippy::upper_case_acronyms)]

use std::ffi::c_void;

pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type HDC = *mut c_void;
pub type HMONITOR = *mut c_void;
pub type HICON = *mut c_void;
pub type HBITMAP = *mut c_void;
pub type HGDIOBJ = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HCURSOR = *mut c_void;
pub type BOOL = i32;

pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl RECT {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DEVMODEW {
    pub dmDeviceName: [u16; 32],
    pub dmSpecVersion: u16,
    pub dmDriverVersion: u16,
    pub dmSize: u16,
    pub dmDriverExtra: u16,
    pub dmFields: u32,
    pub dmPositionX: i32,
    pub dmPositionY: i32,
    pub dmDisplayOrientation: u32,
    pub dmDisplayFixedOutput: u32,
    pub dmColor: i16,
    pub dmDuplex: i16,
    pub dmYResolution: i16,
    pub dmTTOption: i16,
    pub dmCollate: i16,
    pub dmFormName: [u16; 32],
    pub dmLogPixels: u16,
    pub dmBitsPerPel: u32,
    pub dmPelsWidth: u32,
    pub dmPelsHeight: u32,
    pub dmDisplayFlags: u32,
    pub dmDisplayFrequency: u32,
    pub dmICMMethod: u32,
    pub dmICMIntent: u32,
    pub dmMediaType: u32,
    pub dmDitherType: u32,
    pub dmReserved1: u32,
    pub dmReserved2: u32,
    pub dmPanningWidth: u32,
    pub dmPanningHeight: u32,
}

impl DEVMODEW {
    pub fn new() -> Self {
        // SAFETY: plain data struct; all-zero is a valid value.
        let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        dm
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DISPLAY_DEVICEW {
    pub cb: u32,
    pub DeviceName: [u16; 32],
    pub DeviceString: [u16; 128],
    pub StateFlags: u32,
    pub DeviceID: [u16; 128],
    pub DeviceKey: [u16; 128],
}

impl DISPLAY_DEVICEW {
    pub fn new() -> Self {
        let mut d: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        d.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        d
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MONITORINFO {
    pub cbSize: u32,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: u32,
}

#[repr(C)]
pub struct CURSORINFO {
    pub cbSize: u32,
    pub flags: u32,
    pub hCursor: HCURSOR,
    pub ptScreenPos: POINT,
}

#[repr(C)]
pub struct ICONINFO {
    pub fIcon: BOOL,
    pub xHotspot: u32,
    pub yHotspot: u32,
    pub hbmMask: HBITMAP,
    pub hbmColor: HBITMAP,
}

pub type WNDPROC = unsafe extern "system" fn(HWND, u32, usize, isize) -> isize;

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: u32,
    pub style: u32,
    pub lpfnWndProc: Option<WNDPROC>,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: HICON,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: u32,
    pub wParam: usize,
    pub lParam: isize,
    pub time: u32,
    pub pt: POINT,
}

#[repr(C)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub fErase: BOOL,
    pub rcPaint: RECT,
    pub fRestore: BOOL,
    pub fIncUpdate: BOOL,
    pub rgbReserved: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GUID {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

#[repr(C)]
pub struct SP_DEVICE_INTERFACE_DATA {
    pub cbSize: u32,
    pub InterfaceClassGuid: GUID,
    pub Flags: u32,
    pub Reserved: usize,
}

#[repr(C)]
pub struct OVERLAPPED {
    pub Internal: usize,
    pub InternalHigh: usize,
    pub Offset: u32,
    pub OffsetHigh: u32,
    pub hEvent: HANDLE,
}

#[repr(C)]
pub struct PROCESSENTRY32W {
    pub dwSize: u32,
    pub cntUsage: u32,
    pub th32ProcessID: u32,
    pub th32DefaultHeapID: usize,
    pub th32ModuleID: u32,
    pub cntThreads: u32,
    pub th32ParentProcessID: u32,
    pub pcPriClassBase: i32,
    pub dwFlags: u32,
    pub szExeFile: [u16; 260],
}

// --- constants ----------------------------------------------------------------
pub const ENUM_CURRENT_SETTINGS: u32 = 0xFFFF_FFFF;
pub const ENUM_REGISTRY_SETTINGS: u32 = 0xFFFF_FFFE;
pub const DM_POSITION: u32 = 0x20;
pub const DM_BITSPERPEL: u32 = 0x40000;
pub const DM_PELSWIDTH: u32 = 0x80000;
pub const DM_PELSHEIGHT: u32 = 0x100000;
pub const DM_DISPLAYFREQUENCY: u32 = 0x400000;
pub const CDS_UPDATEREGISTRY: u32 = 0x1;
pub const CDS_SET_PRIMARY: u32 = 0x10;
pub const CDS_NORESET: u32 = 0x1000_0000;
pub const DISPLAY_DEVICE_ATTACHED_TO_DESKTOP: u32 = 0x1;
pub const DISPLAY_DEVICE_PRIMARY_DEVICE: u32 = 0x4;
pub const DISPLAY_DEVICE_MIRRORING_DRIVER: u32 = 0x8;
pub const EDD_GET_DEVICE_INTERFACE_NAME: u32 = 0x1;

pub const MONITOR_DEFAULTTONEAREST: u32 = 2;
pub const SW_HIDE: i32 = 0;
pub const SW_SHOW: i32 = 5;
pub const SW_RESTORE: i32 = 9;
pub const SW_MAXIMIZE: i32 = 3;
pub const SWP_NOSIZE: u32 = 0x1;
pub const SWP_NOMOVE: u32 = 0x2;
pub const SWP_NOZORDER: u32 = 0x4;
pub const SWP_NOACTIVATE: u32 = 0x10;
pub const HWND_TOPMOST: HWND = -1isize as HWND;
pub const HWND_NOTOPMOST: HWND = -2isize as HWND;

pub const WM_DESTROY: u32 = 0x0002;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_QUIT: u32 = 0x0012;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_HOTKEY: u32 = 0x0312;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const TRANSPARENT: i32 = 1;
pub const NULL_PEN: i32 = 8;
pub const DT_CENTER: u32 = 0x1;
pub const DT_VCENTER: u32 = 0x4;
pub const DT_SINGLELINE: u32 = 0x20;
pub const FW_SEMIBOLD: i32 = 600;
pub const CLEARTYPE_QUALITY: u32 = 5;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_USER: u32 = 0x0400;

pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
pub const WS_VISIBLE: u32 = 0x1000_0000;
pub const CS_DBLCLKS: u32 = 0x8;
pub const IDC_ARROW: usize = 32512;
pub const SRCCOPY: u32 = 0x00CC_0020;
pub const HALFTONE: i32 = 4;
pub const BLACK_BRUSH: i32 = 4;
pub const CURSOR_SHOWING: u32 = 1;
pub const DI_NORMAL: u32 = 3;
pub const DI_DEFAULTSIZE: u32 = 8;

pub const MOD_ALT: u32 = 0x1;
pub const MOD_CONTROL: u32 = 0x2;
pub const MOD_SHIFT: u32 = 0x4;
pub const MOD_NOREPEAT: u32 = 0x4000;

pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 1;
pub const FILE_SHARE_WRITE: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
pub const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
pub const FILE_FLAG_OVERLAPPED: u32 = 0x4000_0000;
pub const FILE_FLAG_WRITE_THROUGH: u32 = 0x8000_0000;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const EVENT_MODIFY_STATE: u32 = 0x0002;
pub const SYNCHRONIZE: u32 = 0x0010_0000;
pub const INFINITE: u32 = 0xFFFF_FFFF;
pub const SMTO_ABORTIFHUNG: u32 = 0x0002;

pub const DIGCF_PRESENT: u32 = 0x2;
pub const DIGCF_DEVICEINTERFACE: u32 = 0x10;
pub const TH32CS_SNAPPROCESS: u32 = 0x2;
pub const AF_INET: u32 = 2;
pub const AF_INET6: u32 = 23;
pub const UDP_TABLE_OWNER_PID: i32 = 1;

pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

#[link(name = "user32")]
extern "system" {
    pub fn GetSystemMetrics(nIndex: i32) -> i32;
    pub fn CreateIcon(hInstance: HINSTANCE, nWidth: i32, nHeight: i32, cPlanes: u8, cBitsPixel: u8, lpbANDbits: *const u8, lpbXORbits: *const u8) -> HICON;
    pub fn FindWindowExW(hWndParent: HWND, hWndChildAfter: HWND, lpszClass: *const u16, lpszWindow: *const u16) -> HWND;
    pub fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut u32) -> u32;
    pub fn SendMessageTimeoutW(hWnd: HWND, Msg: u32, wParam: usize, lParam: isize, fuFlags: u32, uTimeout: u32, lpdwResult: *mut usize) -> isize;
    pub fn EnumDisplayDevicesW(lpDevice: *const u16, iDevNum: u32, lpDisplayDevice: *mut DISPLAY_DEVICEW, dwFlags: u32) -> BOOL;
    pub fn EnumDisplaySettingsExW(lpszDeviceName: *const u16, iModeNum: u32, lpDevMode: *mut DEVMODEW, dwFlags: u32) -> BOOL;
    pub fn ChangeDisplaySettingsExW(lpszDeviceName: *const u16, lpDevMode: *const DEVMODEW, hwnd: HWND, dwflags: u32, lParam: *const c_void) -> i32;
    pub fn SetProcessDpiAwarenessContext(value: isize) -> BOOL;

    pub fn GetWindowRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn GetClientRect(hWnd: HWND, lpRect: *mut RECT) -> BOOL;
    pub fn SetWindowPos(hWnd: HWND, hWndInsertAfter: HWND, X: i32, Y: i32, cx: i32, cy: i32, uFlags: u32) -> BOOL;
    pub fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    pub fn IsZoomed(hWnd: HWND) -> BOOL;
    pub fn IsIconic(hWnd: HWND) -> BOOL;
    pub fn IsWindow(hWnd: HWND) -> BOOL;
    pub fn IsWindowVisible(hWnd: HWND) -> BOOL;
    pub fn EnumWindows(lpEnumFunc: unsafe extern "system" fn(HWND, isize) -> BOOL, lParam: isize) -> BOOL;
    pub fn GetWindow(hWnd: HWND, uCmd: u32) -> HWND;
    pub fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    pub fn GetForegroundWindow() -> HWND;
    pub fn SetForegroundWindow(hWnd: HWND) -> BOOL;
    pub fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> HWND;
    pub fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> BOOL;
    pub fn MonitorFromWindow(hwnd: HWND, dwFlags: u32) -> HMONITOR;
    pub fn MonitorFromPoint(pt: POINT, dwFlags: u32) -> HMONITOR;
    pub fn GetMonitorInfoW(hMonitor: HMONITOR, lpmi: *mut MONITORINFO) -> BOOL;
    pub fn AdjustWindowRectEx(lpRect: *mut RECT, dwStyle: u32, bMenu: BOOL, dwExStyle: u32) -> BOOL;

    pub fn GetDC(hWnd: HWND) -> HDC;
    pub fn ReleaseDC(hWnd: HWND, hDC: HDC) -> i32;
    pub fn FillRect(hDC: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    pub fn DrawTextW(hdc: HDC, lpchText: *const u16, cchText: i32, lprc: *mut RECT, format: u32) -> i32;
    pub fn GetCursorInfo(pci: *mut CURSORINFO) -> BOOL;
    pub fn GetIconInfo(hIcon: HICON, piconinfo: *mut ICONINFO) -> BOOL;
    pub fn DrawIconEx(hdc: HDC, xLeft: i32, yTop: i32, hIcon: HICON, cxWidth: i32, cyWidth: i32, istepIfAniCur: u32, hbrFlickerFreeDraw: HBRUSH, diFlags: u32) -> BOOL;

    pub fn RegisterHotKey(hWnd: HWND, id: i32, fsModifiers: u32, vk: u32) -> BOOL;
    pub fn UnregisterHotKey(hWnd: HWND, id: i32) -> BOOL;
    pub fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: u32, wMsgFilterMax: u32) -> BOOL;
    pub fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lpMsg: *const MSG) -> isize;
    pub fn PostThreadMessageW(idThread: u32, Msg: u32, wParam: usize, lParam: isize) -> BOOL;
    pub fn PostMessageW(hWnd: HWND, Msg: u32, wParam: usize, lParam: isize) -> BOOL;
    pub fn DefWindowProcW(hWnd: HWND, Msg: u32, wParam: usize, lParam: isize) -> isize;
    pub fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(dwExStyle: u32, lpClassName: *const u16, lpWindowName: *const u16, dwStyle: u32, X: i32, Y: i32, nWidth: i32, nHeight: i32, hWndParent: HWND, hMenu: *mut c_void, hInstance: HINSTANCE, lpParam: *const c_void) -> HWND;
    pub fn DestroyWindow(hWnd: HWND) -> BOOL;
    pub fn PostQuitMessage(nExitCode: i32);
    pub fn SetTimer(hWnd: HWND, nIDEvent: usize, uElapse: u32, lpTimerFunc: *const c_void) -> usize;
    pub fn KillTimer(hWnd: HWND, uIDEvent: usize) -> BOOL;
    pub fn InvalidateRect(hWnd: HWND, lpRect: *const RECT, bErase: BOOL) -> BOOL;
    pub fn BeginPaint(hWnd: HWND, lpPaint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hWnd: HWND, lpPaint: *const PAINTSTRUCT) -> BOOL;
    pub fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> HCURSOR;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn StretchBlt(hdcDest: HDC, xDest: i32, yDest: i32, wDest: i32, hDest: i32, hdcSrc: HDC, xSrc: i32, ySrc: i32, wSrc: i32, hSrc: i32, rop: u32) -> BOOL;
    pub fn BitBlt(hdc: HDC, x: i32, y: i32, cx: i32, cy: i32, hdcSrc: HDC, x1: i32, y1: i32, rop: u32) -> BOOL;
    pub fn SetStretchBltMode(hdc: HDC, mode: i32) -> i32;
    pub fn SetBrushOrgEx(hdc: HDC, x: i32, y: i32, lppt: *mut POINT) -> BOOL;
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn CreateCompatibleBitmap(hdc: HDC, cx: i32, cy: i32) -> HBITMAP;
    pub fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    pub fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn GetStockObject(i: i32) -> HGDIOBJ;
    pub fn CreateSolidBrush(color: u32) -> HBRUSH;
    pub fn RoundRect(hdc: HDC, left: i32, top: i32, right: i32, bottom: i32, width: i32, height: i32) -> BOOL;
    pub fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    pub fn SetTextColor(hdc: HDC, color: u32) -> u32;
    pub fn CreateFontW(cHeight: i32, cWidth: i32, cEscapement: i32, cOrientation: i32, cWeight: i32, bItalic: u32, bUnderline: u32, bStrikeOut: u32, iCharSet: u32, iOutPrecision: u32, iClipPrecision: u32, iQuality: u32, iPitchAndFamily: u32, pszFaceName: *const u16) -> HGDIOBJ;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn CreateFileW(lpFileName: *const u16, dwDesiredAccess: u32, dwShareMode: u32, lpSecurityAttributes: *const c_void, dwCreationDisposition: u32, dwFlagsAndAttributes: u32, hTemplateFile: HANDLE) -> HANDLE;
    pub fn DeviceIoControl(hDevice: HANDLE, dwIoControlCode: u32, lpInBuffer: *const c_void, nInBufferSize: u32, lpOutBuffer: *mut c_void, nOutBufferSize: u32, lpBytesReturned: *mut u32, lpOverlapped: *mut OVERLAPPED) -> BOOL;
    pub fn GetOverlappedResultEx(hFile: HANDLE, lpOverlapped: *mut OVERLAPPED, lpNumberOfBytesTransferred: *mut u32, dwMilliseconds: u32, bAlertable: BOOL) -> BOOL;
    pub fn GetOverlappedResult(hFile: HANDLE, lpOverlapped: *mut OVERLAPPED, lpNumberOfBytesTransferred: *mut u32, bWait: BOOL) -> BOOL;
    pub fn CancelIoEx(hFile: HANDLE, lpOverlapped: *mut OVERLAPPED) -> BOOL;
    pub fn CreateEventW(lpEventAttributes: *const c_void, bManualReset: BOOL, bInitialState: BOOL, lpName: *const u16) -> HANDLE;
    pub fn OpenEventW(dwDesiredAccess: u32, bInheritHandle: BOOL, lpName: *const u16) -> HANDLE;
    pub fn SetEvent(hEvent: HANDLE) -> BOOL;
    pub fn ResetEvent(hEvent: HANDLE) -> BOOL;
    pub fn OpenMutexW(dwDesiredAccess: u32, bInheritHandle: BOOL, lpName: *const u16) -> HANDLE;
    pub fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: u32) -> u32;
    pub fn GetCurrentProcessId() -> u32;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn SetProcessWorkingSetSize(hProcess: HANDLE, dwMinimumWorkingSetSize: usize, dwMaximumWorkingSetSize: usize) -> BOOL;
    pub fn CreateMutexW(lpMutexAttributes: *const c_void, bInitialOwner: BOOL, lpName: *const u16) -> HANDLE;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn GetLastError() -> u32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetModuleHandleW(lpModuleName: *const u16) -> HINSTANCE;
    pub fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> HANDLE;
    pub fn K32EnumProcesses(lpidProcess: *mut u32, cb: u32, lpcbNeeded: *mut u32) -> BOOL;
    pub fn Process32FirstW(hSnapshot: HANDLE, lppe: *mut PROCESSENTRY32W) -> BOOL;
    pub fn Process32NextW(hSnapshot: HANDLE, lppe: *mut PROCESSENTRY32W) -> BOOL;
}

#[link(name = "iphlpapi")]
extern "system" {
    pub fn GetExtendedUdpTable(pUdpTable: *mut c_void, pdwSize: *mut u32, bOrder: BOOL, ulAf: u32, TableClass: i32, Reserved: u32) -> u32;
}

#[link(name = "setupapi")]
extern "system" {
    pub fn SetupDiGetClassDevsW(ClassGuid: *const GUID, Enumerator: *const u16, hwndParent: HWND, Flags: u32) -> HANDLE;
    pub fn SetupDiEnumDeviceInterfaces(DeviceInfoSet: HANDLE, DeviceInfoData: *const c_void, InterfaceClassGuid: *const GUID, MemberIndex: u32, DeviceInterfaceData: *mut SP_DEVICE_INTERFACE_DATA) -> BOOL;
    pub fn SetupDiGetDeviceInterfaceDetailW(DeviceInfoSet: HANDLE, DeviceInterfaceData: *const SP_DEVICE_INTERFACE_DATA, DeviceInterfaceDetailData: *mut c_void, DeviceInterfaceDetailDataSize: u32, RequiredSize: *mut u32, DeviceInfoData: *mut c_void) -> BOOL;
    pub fn SetupDiDestroyDeviceInfoList(DeviceInfoSet: HANDLE) -> BOOL;
}

pub const NIM_MODIFY: u32 = 1;
pub const NIF_INFO: u32 = 0x10;
pub const NIF_ICON: u32 = 0x02;
pub const NIIF_INFO: u32 = 1;
pub const NIIF_RESPECT_QUIET_TIME: u32 = 0x80;

#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: u32,
    pub hWnd: HWND,
    pub uID: u32,
    pub uFlags: u32,
    pub uCallbackMessage: u32,
    pub hIcon: HICON,
    pub szTip: [u16; 128],
    pub dwState: u32,
    pub dwStateMask: u32,
    pub szInfo: [u16; 256],
    pub uVersion: u32,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: u32,
    pub guidItem: GUID,
    pub hBalloonIcon: HICON,
}

#[link(name = "shell32")]
extern "system" {
    pub fn ShellExecuteW(hwnd: HWND, lpOperation: *const u16, lpFile: *const u16, lpParameters: *const u16, lpDirectory: *const u16, nShowCmd: i32) -> HINSTANCE;
    pub fn Shell_NotifyIconW(dwMessage: u32, lpData: *const NOTIFYICONDATAW) -> BOOL;
}

// --- WinHTTP (update check and download) ----------------------------------------------

pub type HINTERNET = *mut c_void;
pub const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
pub const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
pub const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
pub const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
pub const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
pub const WINHTTP_QUERY_LOCATION: u32 = 33;
pub const WINHTTP_OPTION_SECURE_PROTOCOLS: u32 = 84;
pub const WINHTTP_OPTION_REDIRECT_POLICY: u32 = 88;
pub const WINHTTP_OPTION_REDIRECT_POLICY_NEVER: u32 = 0;
pub const WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2: u32 = 0x800;
pub const WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3: u32 = 0x2000;

#[link(name = "winhttp")]
extern "system" {
    pub fn WinHttpOpen(agent: *const u16, access_type: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> HINTERNET;
    pub fn WinHttpSetTimeouts(h: HINTERNET, resolve: i32, connect: i32, send: i32, receive: i32) -> BOOL;
    pub fn WinHttpConnect(session: HINTERNET, server: *const u16, port: u16, reserved: u32) -> HINTERNET;
    pub fn WinHttpOpenRequest(connect: HINTERNET, verb: *const u16, object: *const u16, version: *const u16, referrer: *const u16, accept_types: *const *const u16, flags: u32) -> HINTERNET;
    pub fn WinHttpSendRequest(request: HINTERNET, headers: *const u16, headers_len: u32, optional: *const c_void, optional_len: u32, total_len: u32, context: usize) -> BOOL;
    pub fn WinHttpReceiveResponse(request: HINTERNET, reserved: *mut c_void) -> BOOL;
    pub fn WinHttpQueryHeaders(request: HINTERNET, info_level: u32, name: *const u16, buffer: *mut c_void, buffer_len: *mut u32, index: *mut u32) -> BOOL;
    pub fn WinHttpReadData(request: HINTERNET, buffer: *mut c_void, to_read: u32, read: *mut u32) -> BOOL;
    pub fn WinHttpCloseHandle(h: HINTERNET) -> BOOL;
    pub fn WinHttpSetOption(h: HINTERNET, option: u32, buffer: *const c_void, len: u32) -> BOOL;
}

// --- CNG (SHA-256 of the downloaded setup) --------------------------------------------

/// Pseudo handle for SHA-256 (Windows 10 and later).
pub const BCRYPT_SHA256_ALG_HANDLE: *mut c_void = 0x41 as *mut c_void;

#[link(name = "bcrypt")]
extern "system" {
    pub fn BCryptHash(alg: *mut c_void, secret: *const u8, secret_len: u32, input: *const u8, input_len: u32, output: *mut u8, output_len: u32) -> i32;
    pub fn BCryptOpenAlgorithmProvider(alg: *mut *mut c_void, alg_id: *const u16, implementation: *const u16, flags: u32) -> i32;
    pub fn BCryptCloseAlgorithmProvider(alg: *mut c_void, flags: u32) -> i32;
    pub fn BCryptImportKeyPair(alg: *mut c_void, import_key: *mut c_void, blob_type: *const u16, key: *mut *mut c_void, input: *const u8, input_len: u32, flags: u32) -> i32;
    pub fn BCryptVerifySignature(key: *mut c_void, padding: *const c_void, hash: *const u8, hash_len: u32, signature: *const u8, signature_len: u32, flags: u32) -> i32;
    pub fn BCryptDestroyKey(key: *mut c_void) -> i32;
}

// --- helpers ----------------------------------------------------------------------

/// Rust string -> null-terminated UTF-16 string.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Null-terminated UTF-16 buffer -> Rust string.
pub fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}
