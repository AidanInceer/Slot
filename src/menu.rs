//! Pop-up menus.

use std::ptr::null;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, PostMessageW, SetForegroundWindow, TrackPopupMenu, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_NULL,
};

use crate::win::wide;

pub enum Item {
    Choice { label: String, checked: bool },
    Separator,
}

impl Item {
    pub fn new(label: impl Into<String>, checked: bool) -> Self {
        Item::Choice { label: label.into(), checked }
    }
}

/// Shows a menu at a point on the screen and returns the position of the chosen item.
pub fn show(hwnd: HWND, items: &[Item], x: i32, y: i32) -> Option<usize> {
    // SAFETY: the menu is destroyed before returning, and each label outlives its call.
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        for (i, item) in items.iter().enumerate() {
            match item {
                Item::Choice { label, checked } => {
                    // "&" alone would underline a letter.
                    let label = wide(&label.replace('&', "&&"));
                    let checked = if *checked { MF_CHECKED } else { 0 };
                    AppendMenuW(menu, MF_STRING | checked, i + 1, label.as_ptr());
                }
                Item::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
            }
        }
        // Without these two steps the menu would stay open when you click elsewhere.
        SetForegroundWindow(hwnd);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, x, y, 0, hwnd, null());
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        chosen
    };
    usize::try_from(chosen).ok()?.checked_sub(1)
}

/// Asks Windows to draw this program's menus dark when apps are set to dark.
///
/// `SetPreferredAppMode` has no public name, so it is looked up by number, as many programs
/// do. If it ever goes away, menus are simply light.
pub fn follow_theme() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const ALLOW_DARK: i32 = 1;
    let library = wide("uxtheme.dll");
    // SAFETY: the function takes and returns one i32, and is called only if found.
    unsafe {
        let module = LoadLibraryExW(library.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() {
            return;
        }
        if let Some(function) = GetProcAddress(module, SET_PREFERRED_APP_MODE as *const u8) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(function);
            set_mode(ALLOW_DARK);
        }
    }
}
