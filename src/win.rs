//! Thin, safe wrappers around the Windows calls that inspect and move windows.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE, HWND, LPARAM, RECT,
};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
    MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows_sys::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindow, IsWindowVisible,
    IsZoomed, SetWindowPos, ShowWindowAsync, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, HWND_TOP, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, SW_SHOWNORMAL, WS_CAPTION, WS_EX_TOOLWINDOW, WS_THICKFRAME,
};

use crate::zones::Rect;

/// Text as a null-terminated UTF-16 string.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Text up to the first null.
pub fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn to_rect(r: RECT) -> Rect {
    Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

// ------------------------------------------------------------------ monitors

#[derive(Clone, Debug)]
pub struct Monitor {
    pub device: String,
    pub bounds: Rect,
    /// The part not covered by the taskbar.
    pub work_area: Rect,
}

fn monitor_info(handle: HMONITOR) -> Option<Monitor> {
    // SAFETY: MONITORINFOEXW is plain data, and cbSize tells Windows which version it is.
    let info = unsafe {
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(handle, (&raw mut info).cast::<MONITORINFO>()) == 0 {
            return None;
        }
        info
    };
    Some(Monitor {
        device: from_wide(&info.szDevice),
        bounds: to_rect(info.monitorInfo.rcMonitor),
        work_area: to_rect(info.monitorInfo.rcWork),
    })
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn collect(handle: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> i32 {
        // SAFETY: `out` is the Vec passed to EnumDisplayMonitors below, which outlives the call.
        let out = unsafe { &mut *(out as *mut Vec<Monitor>) };
        out.extend(monitor_info(handle));
        1
    }
    let mut found: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only runs during this call, while `found` is alive.
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(collect), &raw mut found as LPARAM) };
    found
}

/// The chosen monitor if it is plugged in, otherwise the widest.
pub fn target_monitor(device: Option<&str>) -> Option<Monitor> {
    let all = monitors();
    all.iter()
        .find(|m| Some(m.device.as_str()) == device)
        .or_else(|| all.iter().max_by_key(|m| m.bounds.w))
        .cloned()
}

// ------------------------------------------------------------------- windows

pub fn window_exists(hwnd: HWND) -> bool {
    // SAFETY: IsWindow accepts any value.
    unsafe { IsWindow(hwnd) != 0 }
}

fn style(hwnd: HWND) -> u32 {
    // SAFETY: a stale handle makes this return 0.
    unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 }
}

fn has_style(hwnd: HWND, wanted: u32) -> bool {
    style(hwnd) & wanted == wanted
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the length passed matches the buffer.
    unsafe { GetClassNameW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    from_wide(&buffer)
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the size passed matches the u32 that DWMWA_CLOAKED writes.
    let result = unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4) };
    result == 0 && cloaked != 0
}

/// Is this a normal top-level window that a person would arrange?
/// Leaves out dialogs, tool windows, the desktop, and windows on other virtual desktops.
pub fn is_app_window(hwnd: HWND) -> bool {
    // SAFETY: each call accepts a stale handle and reports failure.
    let plausible = unsafe {
        IsWindowVisible(hwnd) != 0
            && GetWindow(hwnd, GW_OWNER).is_null()
            && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
            && GetWindowTextLengthW(hwnd) > 0
    };
    plausible
        && !is_cloaked(hwnd)
        && !matches!(class_name(hwnd).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd")
}

pub fn app_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, out: LPARAM) -> i32 {
        // SAFETY: `out` is the Vec passed to EnumWindows below, which outlives the call.
        unsafe { &mut *(out as *mut Vec<HWND>) }.push(hwnd);
        1
    }
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: the callback only runs during this call, while `found` is alive.
    unsafe { EnumWindows(Some(collect), &raw mut found as LPARAM) };
    found.retain(|&hwnd| is_app_window(hwnd));
    found
}

/// The part of the window you can see, without Windows' invisible resize borders.
pub fn visible_frame(hwnd: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    // SAFETY: the size passed matches the RECT.
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if result == 0 {
        return Some(to_rect(rect));
    }
    outer_frame(hwnd)
}

fn outer_frame(hwnd: HWND) -> Option<Rect> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid RECT to write to.
    (unsafe { GetWindowRect(hwnd, &mut rect) } != 0).then(|| to_rect(rect))
}

/// Borderless and covering its monitor: a game or a full-screen video.
pub fn is_full_screen(hwnd: HWND) -> bool {
    if has_style(hwnd, WS_CAPTION) {
        return false;
    }
    let monitor = monitor_with(hwnd);
    match (monitor, outer_frame(hwnd)) {
        (Some(monitor), Some(frame)) => {
            let screen = monitor.bounds;
            frame.x <= screen.x
                && frame.y <= screen.y
                && frame.x + frame.w >= screen.x + screen.w
                && frame.y + frame.h >= screen.y + screen.h
        }
        _ => false,
    }
}

/// The monitor a window is mostly on.
pub fn monitor_with(hwnd: HWND) -> Option<Monitor> {
    // SAFETY: a stale handle gives the nearest monitor, which is harmless.
    monitor_info(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
}

pub fn minimise(hwnd: HWND) {
    // SAFETY: asynchronous, and a stale handle makes it fail harmlessly.
    unsafe {
        if IsIconic(hwnd) == 0 {
            ShowWindowAsync(hwnd, SW_SHOWMINNOACTIVE);
        }
    }
}

/// Brings a window in front of the others without giving it the keyboard.
pub fn raise(hwnd: HWND) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
    // SAFETY: asynchronous, and a stale handle makes it fail harmlessly.
    unsafe { SetWindowPos(hwnd, HWND_TOP, 0, 0, 0, 0, flags) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// In place, or something that should be left alone.
    Done,
    /// A move is under way; check again shortly.
    Pending,
    NotResponding,
    AccessDenied,
    Failed(u32),
}

/// Takes one step towards putting a window at `target`.
///
/// Every request is asynchronous, so a frozen program can never freeze this one.
pub fn place(hwnd: HWND, target: Rect) -> Placement {
    const TOLERANCE: i32 = 2;

    if !window_exists(hwnd) || is_full_screen(hwnd) {
        return Placement::Done;
    }
    // SAFETY: these calls accept a stale handle and report failure.
    unsafe {
        if IsHungAppWindow(hwnd) != 0 {
            return Placement::NotResponding;
        }
        if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 {
            ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
            return Placement::Pending;
        }
    }
    let (Some(visible), Some(outer)) = (visible_frame(hwnd), outer_frame(hwnd)) else {
        return Placement::Done;
    };
    let resizable = has_style(hwnd, WS_THICKFRAME);
    let goal = if resizable { target } else { Rect { w: visible.w, h: visible.h, ..target } };
    if visible.is_close_to(&goal, TOLERANCE) {
        return Placement::Done;
    }
    let mut flags = SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    if !resizable {
        flags |= SWP_NOSIZE;
    }
    // SAFETY: plain values; a stale handle makes the call fail.
    let moved = unsafe {
        SetWindowPos(
            hwnd,
            null_mut(),
            goal.x - (visible.x - outer.x),
            goal.y - (visible.y - outer.y),
            goal.w + (outer.w - visible.w),
            goal.h + (outer.h - visible.h),
            flags,
        )
    };
    if moved != 0 {
        return Placement::Pending;
    }
    // SAFETY: reads this thread's error code.
    match unsafe { GetLastError() } {
        ERROR_ACCESS_DENIED => Placement::AccessDenied,
        code => Placement::Failed(code),
    }
}

// ----------------------------------------------------------------- processes

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and owned by this value alone.
        unsafe { CloseHandle(self.0) };
    }
}

pub fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: `pid` is a valid u32 to write to.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

fn open_process(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: plain values; failure gives null.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!handle.is_null()).then_some(OwnedHandle(handle))
}

fn process_path(process: &OwnedHandle) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` holds the buffer's size on entry.
    let found = unsafe { QueryFullProcessImageNameW(process.0, 0, buffer.as_mut_ptr(), &mut length) };
    (found != 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
}

fn file_name(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or(path).to_string()
}

/// Whether a program runs with more rights than this one, so that it cannot be helped:
/// Windows would not let it receive the keys sent by `chord`.
pub fn outranks_us(hwnd: HWND) -> bool {
    // SAFETY: takes no arguments; the handle it returns needs no closing.
    let us = unsafe { GetCurrentProcess() };
    if is_elevated(us) != Some(false) {
        return false;
    }
    let pid = process_id(hwnd);
    pid != 0 && open_process(pid).and_then(|process| is_elevated(process.0)) != Some(false)
}

/// `None` if Windows will not say, which is what happens with programs that outrank this one.
fn is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = null_mut();
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut size = size_of::<TOKEN_ELEVATION>() as u32;
    // SAFETY: each result is checked before the next step, and `size` matches the struct.
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = OwnedHandle(token);
        let into = (&raw mut elevation).cast();
        let known = GetTokenInformation(token.0, TokenElevation, into, size, &mut size);
        (known != 0).then_some(elevation.TokenIsElevated != 0)
    }
}

/// The program behind a window.
#[derive(Clone, Debug)]
pub struct Program {
    pub exe: String,
    /// What to open to start it again.
    pub target: String,
}

fn program_of(pid: u32) -> Option<(Program, OwnedHandle)> {
    let process = open_process(pid)?;
    let path = process_path(&process)?;
    Some((Program { exe: file_name(&path), target: path }, process))
}

pub fn program(hwnd: HWND) -> Option<Program> {
    let host = process_id(hwnd);
    let (mut found, mut process) = program_of(host)?;
    if found.exe.eq_ignore_ascii_case("ApplicationFrameHost.exe") {
        // Store apps share this host; the real app owns a child window.
        if let Some(real) = child_process(hwnd, host).and_then(program_of) {
            (found, process) = real;
        }
    }
    if let Some(id) = store_app_id(&process) {
        found.target = format!("shell:AppsFolder\\{id}");
    }
    Some(found)
}

fn child_process(hwnd: HWND, host: u32) -> Option<u32> {
    unsafe extern "system" fn look(child: HWND, search: LPARAM) -> i32 {
        // SAFETY: `search` is the pair passed to EnumChildWindows below, which outlives the call.
        let (host, found) = unsafe { &mut *(search as *mut (u32, Option<u32>)) };
        let pid = process_id(child);
        if pid != 0 && pid != *host {
            *found = Some(pid);
            return 0;
        }
        1
    }
    let mut search = (host, None);
    // SAFETY: the callback only runs during this call, while `search` is alive.
    unsafe { EnumChildWindows(hwnd, Some(look), &raw mut search as LPARAM) };
    search.1
}

fn store_app_id(process: &OwnedHandle) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut length = buffer.len() as u32;
    // SAFETY: `length` holds the buffer's size on entry.
    let result = unsafe { GetApplicationUserModelId(process.0, &mut length, buffer.as_mut_ptr()) };
    (result == ERROR_SUCCESS).then(|| from_wide(&buffer))
}

pub fn open(target: &str) -> Result<(), String> {
    let (verb, target) = (wide("open"), wide(target));
    // SAFETY: both strings are null-terminated and outlive the call.
    let result =
        unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), target.as_ptr(), null(), null(), SW_SHOWNORMAL) };
    // By design, values up to 32 are error codes.
    let code = result as *const c_void as isize;
    if code > 32 {
        Ok(())
    } else {
        Err(format!("Windows error {code}"))
    }
}
