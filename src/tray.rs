//! The notification-area icon and its menu.

use std::ptr::null;

use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, LoadIconW, LoadImageW, HICON, IMAGE_ICON, LR_SHARED, SM_CXSMICON,
};

use crate::canvas;
use crate::config::Config;
use crate::menu::{self, Item};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Layout(usize),
    Settings,
    Exit,
}

const APP_ICON: usize = 1;
const ICON_FOR_DARK_TASKBAR: usize = 2;
const ICON_FOR_LIGHT_TASKBAR: usize = 3;

pub fn app_icon() -> HICON {
    icon(APP_ICON)
}

/// The icon at the taskbar's own size, in a colour that shows up on it.
fn tray_icon(hwnd: HWND) -> HICON {
    let id = if canvas::is_taskbar_dark() { ICON_FOR_DARK_TASKBAR } else { ICON_FOR_LIGHT_TASKBAR };
    // SAFETY: the icon is embedded by build.rs; LR_SHARED means Windows owns and caches it.
    unsafe {
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd).max(96));
        LoadImageW(GetModuleHandleW(null()), id as *const u16, IMAGE_ICON, size, size, LR_SHARED)
    }
}

fn icon(id: usize) -> HICON {
    // SAFETY: icons are embedded by build.rs; a missing icon gives null, which callers accept.
    unsafe { LoadIconW(GetModuleHandleW(null()), id as *const u16) }
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    // SAFETY: NOTIFYICONDATAW is plain data.
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data
}

fn set_tip(data: &mut NOTIFYICONDATAW, layout: Option<&str>) {
    let text: Vec<u16> = match layout {
        Some(layout) => format!("Slot: {layout}"),
        None => "Slot".into(),
    }
    .encode_utf16()
    .collect();
    let length = text.len().min(data.szTip.len() - 1);
    data.szTip[..length].copy_from_slice(&text[..length]);
}

pub fn add(hwnd: HWND, message: u32, layout: Option<&str>) -> bool {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = message;
    data.hIcon = tray_icon(hwnd);
    set_tip(&mut data, layout);
    // SAFETY: `data` is fully set up and outlives the call.
    unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 }
}

/// The taskbar may have changed colour or size.
pub fn refresh_icon(hwnd: HWND) {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_ICON;
    data.hIcon = tray_icon(hwnd);
    // SAFETY: as in `add`.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

pub fn rename(hwnd: HWND, layout: Option<&str>) {
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_TIP;
    set_tip(&mut data, layout);
    // SAFETY: as in `add`.
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

pub fn remove(hwnd: HWND) {
    // SAFETY: as in `add`.
    unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd)) };
}

pub fn show_menu(hwnd: HWND, config: &Config, active: Option<usize>) -> Option<Choice> {
    let mut items: Vec<Item> = config
        .layouts
        .iter()
        .enumerate()
        .map(|(i, layout)| Item::new(format!("{}\t{}", layout.name, layout.key), active == Some(i)))
        .collect();
    items.extend([Item::Separator, Item::new("Command terminal", false), Item::new("Exit", false)]);
    let mut cursor = POINT::default();
    // SAFETY: `cursor` is a valid POINT to write to.
    unsafe { GetCursorPos(&mut cursor) };
    let layouts = config.layouts.len();
    match menu::show(hwnd, &items, cursor.x, cursor.y)? {
        i if i < layouts => Some(Choice::Layout(i)),
        i if i == layouts + 1 => Some(Choice::Settings),
        _ => Some(Choice::Exit),
    }
}
