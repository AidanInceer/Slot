//! The launch shortcut: Shift+\ and then a layout's letter.
//!
//! Shift+\ also types a character, so after it is pressed the next key decides. A layout's
//! letter opens that layout. Anything else, or a pause, types the character after all.
//!
//! Watching the next key needs a keyboard hook. It normally exists only for that moment. If
//! another program already holds the shortcut, a hook stays in place instead, because a hook
//! sees keys first. Either way it only compares keys with the shortcut and keeps nothing.

use std::cell::RefCell;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyboardLayout, MapVirtualKeyExW, SendInput, ToUnicodeEx, INPUT, INPUT_KEYBOARD,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MAPVK_VK_TO_VSC, VK_CONTROL, VK_ESCAPE,
    VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU, VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetForegroundWindow, GetWindowThreadProcessId, KillTimer, PostMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, LLKHF_EXTENDED,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_SYSKEYDOWN,
};

use crate::hotkey::Hotkey;
use crate::pill;

/// How long to wait before showing the pill as a reminder of the letters. Quick typing,
/// of the letter or of ordinary text, never sees it.
const REMIND_MS: u32 = 300;
/// How much longer to wait for the letter after that.
const WAIT_MS: u32 = 1200;
/// Marks key presses sent from here, so the hook does not react to its own.
const OURS: usize = 0x4C53_4348;

struct Waiting {
    hook: HHOOK,
    hwnd: HWND,
    timer: usize,
    /// Posted with the layout's position when its letter is pressed.
    message: u32,
    letters: Vec<char>,
    reminded: bool,
    /// What the shortcut would have typed.
    text: Vec<u16>,
}

thread_local! {
    static GUARD: RefCell<Option<Guard>> = const { RefCell::new(None) };
    static WAITING: RefCell<Option<Waiting>> = const { RefCell::new(None) };
}

struct Guard {
    hook: HHOOK,
    hwnd: HWND,
    message: u32,
    hotkey: Hotkey,
}

/// Watches for the shortcut itself, ahead of whichever program has claimed it.
/// Posts `message` when it is pressed.
pub fn guard(hwnd: HWND, message: u32, hotkey: Hotkey) -> bool {
    stop_guarding();
    // SAFETY: the hook procedure lives as long as the program, and `stop_guarding` removes it.
    let hook = unsafe {
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_guarded_key), GetModuleHandleW(std::ptr::null()), 0)
    };
    if hook.is_null() {
        return false;
    }
    GUARD.set(Some(Guard { hook, hwnd, message, hotkey }));
    true
}

pub fn stop_guarding() {
    if let Some(guard) = GUARD.take() {
        // SAFETY: the hook belongs to this guard.
        unsafe { UnhookWindowsHookEx(guard.hook) };
    }
}

unsafe extern "system" fn on_guarded_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        // SAFETY: Windows passes a valid KBDLLHOOKSTRUCT with this code.
        let press = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let idle = WAITING.with_borrow(Option::is_none);
        let target = GUARD.with_borrow(|guard| {
            let guard = guard.as_ref()?;
            let wanted = &guard.hotkey;
            let pressed = Hotkey {
                win: is_down(VK_LWIN) || is_down(VK_RWIN),
                ctrl: is_down(VK_CONTROL),
                alt: is_down(VK_MENU),
                shift: is_down(VK_SHIFT),
                key: u8::try_from(press.vkCode).unwrap_or(0),
            };
            (idle && press.dwExtraInfo != OURS && pressed == *wanted).then_some((guard.hwnd, guard.message))
        });
        if let Some((hwnd, message)) = target {
            // SAFETY: this program's own window.
            unsafe { PostMessageW(hwnd, message, 0, 0) };
            return 1;
        }
    }
    // SAFETY: passes the event on unchanged; the first argument is ignored.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// Starts waiting for a letter. Returns false if Windows would not allow it.
pub fn begin(hwnd: HWND, timer: usize, message: u32, hotkey: &Hotkey, letters: Vec<char>) -> bool {
    finish(true);
    // SAFETY: the hook procedure lives as long as the program, and `finish` removes the hook.
    let hook =
        unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), GetModuleHandleW(std::ptr::null()), 0) };
    if hook.is_null() {
        return false;
    }
    let text = typed_by(hotkey);
    WAITING.set(Some(Waiting { hook, hwnd, timer, message, letters, reminded: false, text }));
    // SAFETY: this program's own window.
    unsafe { SetTimer(hwnd, timer, REMIND_MS, None) };
    true
}

/// The timer passed to `begin` went off.
pub fn timed_out() {
    let first = WAITING.with_borrow_mut(|waiting| {
        let waiting = waiting.as_mut().filter(|waiting| !waiting.reminded)?;
        waiting.reminded = true;
        Some((waiting.hwnd, waiting.timer))
    });
    match first {
        Some((hwnd, timer)) => {
            // SAFETY: this program's own window.
            unsafe { SetTimer(hwnd, timer, WAIT_MS, None) };
            pill::flash();
        }
        None => finish(true),
    }
}

/// Stops waiting, typing the shortcut's own character if asked to.
fn finish(type_it: bool) {
    let Some(waiting) = WAITING.take() else { return };
    // SAFETY: the hook and timer belong to this wait, which is over.
    unsafe {
        UnhookWindowsHookEx(waiting.hook);
        KillTimer(waiting.hwnd, waiting.timer);
    }
    if type_it {
        if waiting.reminded {
            pill::end_flash();
        }
        send(&characters(&waiting.text));
    }
}

fn typed_by(hotkey: &Hotkey) -> Vec<u16> {
    const LEAVE_KEYBOARD_STATE_ALONE: u32 = 4;
    if hotkey.win || hotkey.ctrl || hotkey.alt {
        return Vec::new();
    }
    let mut keys = [0u8; 256];
    if hotkey.shift {
        keys[usize::from(VK_SHIFT)] = 0x80;
    }
    let mut text = [0u16; 8];
    // SAFETY: the buffers have the sizes passed. The layout is that of the window being typed in.
    let length = unsafe {
        let thread = GetWindowThreadProcessId(GetForegroundWindow(), null_mut());
        let layout = GetKeyboardLayout(thread);
        let key = u32::from(hotkey.key);
        let scan = MapVirtualKeyExW(key, MAPVK_VK_TO_VSC, layout);
        let size = text.len() as i32;
        ToUnicodeEx(key, scan, keys.as_ptr(), text.as_mut_ptr(), size, LEAVE_KEYBOARD_STATE_ALONE, layout)
    };
    text[..usize::try_from(length).unwrap_or(0)].to_vec()
}

fn key_input(key: u16, scan: u16, flags: u32) -> INPUT {
    // SAFETY: INPUT is plain data, and the keyboard part is the one its type selects.
    unsafe {
        let mut input: INPUT = std::mem::zeroed();
        input.r#type = INPUT_KEYBOARD;
        input.Anonymous.ki.wVk = key;
        input.Anonymous.ki.wScan = scan;
        input.Anonymous.ki.dwFlags = flags;
        input.Anonymous.ki.dwExtraInfo = OURS;
        input
    }
}

fn characters(text: &[u16]) -> Vec<INPUT> {
    text.iter()
        .flat_map(|&unit| {
            [key_input(0, unit, KEYEVENTF_UNICODE), key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]
        })
        .collect()
}

fn send(inputs: &[INPUT]) {
    if !inputs.is_empty() {
        // SAFETY: the count and size describe the slice.
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
    }
}

fn is_modifier(key: u16) -> bool {
    [
        VK_SHIFT,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_CONTROL,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_MENU,
        VK_LMENU,
        VK_RMENU,
        VK_LWIN,
        VK_RWIN,
    ]
    .contains(&key)
}

fn is_down(key: u16) -> bool {
    // SAFETY: takes a plain value.
    unsafe { GetAsyncKeyState(i32::from(key)) < 0 }
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let is_press = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    if code == HC_ACTION as i32 && is_press {
        // SAFETY: Windows passes a valid KBDLLHOOKSTRUCT with this code.
        let press = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if press.dwExtraInfo != OURS && !is_modifier(press.vkCode as u16) && decide(press) {
            return 1;
        }
    }
    // SAFETY: passes the event on unchanged; the first argument is ignored.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// Deals with the key after the shortcut. Returns true if other programs should not see it.
fn decide(press: &KBDLLHOOKSTRUCT) -> bool {
    let key = press.vkCode as u16;
    let plain = ![VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(is_down);
    let letter = u8::try_from(key).map_or('\0', char::from);
    let Some((chosen, hwnd, message)) = WAITING.with_borrow(|waiting| {
        let waiting = waiting.as_ref()?;
        let chosen = waiting.letters.iter().position(|&l| l == letter).filter(|_| plain);
        Some((chosen, waiting.hwnd, waiting.message))
    }) else {
        return false;
    };
    if let Some(index) = chosen {
        finish(false);
        // Posted, because a hook has to return quickly.
        // SAFETY: this program's own window.
        unsafe { PostMessageW(hwnd, message, index, 0) };
        return true;
    }
    if key == VK_ESCAPE {
        finish(false);
        return true;
    }
    // Send the character and then this key again, so that they arrive in the right order.
    finish(true);
    let extended = if press.flags & LLKHF_EXTENDED != 0 { KEYEVENTF_EXTENDEDKEY } else { 0 };
    send(&[key_input(key, press.scanCode as u16, extended)]);
    true
}
