//! The floating pill: names the layout for a moment after a change, and picks one by click
//! or letter when opened from the tray.

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetForegroundWindow, KillTimer, LoadCursorW,
    RegisterClassW, SetForegroundWindow, SetTimer, ShowWindow, UpdateLayeredWindow, IDC_ARROW,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WM_ACTIVATE, WM_DPICHANGED, WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_SETTINGCHANGE, WM_SYSCHAR, WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::canvas::{self, Canvas, Fonts};
use crate::scene::Scene;
use crate::view::{self, Action};
use crate::win::{self, wide};
use crate::{app, settings_window};

const CLASS: &str = "SlotPill";
const TITLE: &str = "Slot";
/// Space between the pill and the bottom of the work area, at 100% scaling.
const MARGIN: f32 = 24.0;
/// How long it stays up after a shortcut.
const FLASH_MS: u32 = 2000;
const WM_MOUSELEAVE: u32 = 0x02A3;

struct Shown {
    scene: Scene<Action>,
    hover: Option<Action>,
    fonts: Fonts,
    /// What had the keyboard before, to hand it back.
    previous: HWND,
}

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    /// Set while the pill is only there to confirm a change.
    static FLASHING: Cell<bool> = const { Cell::new(false) };
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
}

/// Runs `f` with the state. Never call Windows functions that send messages from inside it.
fn with_shown<T>(f: impl FnOnce(&mut Shown) -> T) -> Option<T> {
    SHOWN.with_borrow_mut(|shown| shown.as_mut().map(f))
}

/// Shows which layout is now in use, for a moment.
pub fn flash() {
    let was_showing = !WINDOW.get().is_null();
    if was_showing {
        refresh();
    } else {
        show(false);
    }
    // Leave it alone if it was opened to be used, or is meant to stay.
    if !app::config().keep_pill_visible && (!was_showing || FLASHING.get()) {
        FLASHING.set(true);
        start_timer();
    }
}

/// Puts the pill away if it was only there for a moment.
pub fn end_flash() {
    if FLASHING.get() {
        hide();
    }
}

fn start_timer() {
    // SAFETY: this program's own window. Setting it again starts the time afresh.
    unsafe { SetTimer(WINDOW.get(), 1, FLASH_MS, None) };
}

pub fn show(take_keyboard: bool) {
    // SAFETY: takes no arguments.
    let previous = unsafe { GetForegroundWindow() };
    if WINDOW.get().is_null() && !create(previous) {
        app::report("The pill could not be shown.");
        return;
    }
    let hwnd = WINDOW.get();
    if take_keyboard {
        FLASHING.set(false);
        // SAFETY: this program's own window; a timer that is not running is ignored.
        unsafe { KillTimer(hwnd, 1) };
    }
    with_shown(|shown| {
        if previous != hwnd {
            shown.previous = previous;
        }
    });
    refresh();
    // SAFETY: this program's own window.
    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        if take_keyboard {
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
        }
    }
}

pub fn hide() {
    // Cleared first, because closing the window sends it more messages.
    FLASHING.set(false);
    let hwnd = WINDOW.replace(null_mut());
    if !hwnd.is_null() {
        // SAFETY: this program's own window.
        unsafe { DestroyWindow(hwnd) };
    }
    SHOWN.set(None);
}

/// Shows or hides the pill to match the settings, and redraws it if showing.
pub fn settings_changed() {
    let keep = app::config().keep_pill_visible;
    if keep && WINDOW.get().is_null() {
        show(false);
    } else if !keep && !WINDOW.get().is_null() {
        hide();
    } else {
        refresh();
    }
}

fn give_back_keyboard() {
    if let Some(previous) = with_shown(|shown| shown.previous) {
        // SAFETY: a stale handle makes this fail harmlessly.
        unsafe { SetForegroundWindow(previous) };
    }
}

fn create(previous: HWND) -> bool {
    static REGISTER: Once = Once::new();
    let (class, title) = (wide(CLASS), wide(TITLE));
    // SAFETY: every pointer outlives its call.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(null());
        REGISTER.call_once(|| {
            let mut definition: WNDCLASSW = std::mem::zeroed();
            definition.lpfnWndProc = Some(window_proc);
            definition.hInstance = instance;
            definition.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            definition.lpszClassName = class.as_ptr();
            RegisterClassW(&definition);
        });
        let config = app::config();
        // Created on the right monitor, so that it gets that monitor's scaling.
        let area = win::target_monitor(config.monitor.as_deref()).map(|m| m.work_area).unwrap_or_default();
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            area.center_x(),
            area.y,
            1,
            1,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    };
    if hwnd.is_null() {
        return false;
    }
    // SAFETY: this program's own window.
    let fonts = Fonts::new(unsafe { GetDpiForWindow(hwnd) });
    SHOWN.set(Some(Shown { scene: Scene::new(0.0), hover: None, fonts, previous }));
    WINDOW.set(hwnd);
    true
}

/// Draws the pill again and centres it at the bottom of the monitor.
pub fn refresh() {
    let hwnd = WINDOW.get();
    if hwnd.is_null() {
        return;
    }
    let (config, active) = (app::config(), app::active());
    let Some(monitor) = win::target_monitor(config.monitor.as_deref()) else { return };
    let area = monitor.work_area;
    let drawn = with_shown(|shown| {
        let measure = |text: &str, font| shown.fonts.measure(text, font);
        shown.scene = view::pill(&config, active, shown.hover.as_ref(), &measure);
        let scale = shown.fonts.scale;
        let size = SIZE {
            cx: (shown.scene.width * scale).ceil() as i32,
            cy: (shown.scene.height * scale).ceil() as i32,
        };
        let mut canvas = Canvas::new(size.cx, size.cy)?;
        canvas.draw(&shown.scene, 0.0, &shown.fonts, canvas::is_dark());
        canvas.cut_out_pill();
        let at = POINT {
            x: area.center_x() - size.cx / 2,
            y: area.y + area.h - size.cy - (MARGIN * scale) as i32,
        };
        Some((canvas, size, at))
    })
    .flatten();
    let Some((canvas, size, at)) = drawn else { return };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    // SAFETY: the canvas holds a picture of this size and outlives the call.
    unsafe {
        let origin = POINT::default();
        UpdateLayeredWindow(hwnd, null_mut(), &at, &size, canvas.dc, &origin, 0, &blend, ULW_ALPHA);
    }
}

fn set_hover(hover: Option<Action>) {
    let changed = with_shown(|shown| {
        let changed = shown.hover != hover;
        shown.hover = hover;
        changed
    });
    if changed == Some(true) {
        refresh();
    }
}

fn act(action: &Action) {
    if app::config().keep_pill_visible {
        give_back_keyboard();
    } else {
        hide();
    }
    match action {
        Action::Pick(index) => app::switch_to(*index, true),
        Action::Settings => settings_window::show(),
        _ => {}
    }
}

fn on_key(key: u16) {
    match key {
        VK_ESCAPE if app::config().keep_pill_visible => give_back_keyboard(),
        VK_ESCAPE => hide(),
        VK_LEFT => step(-1),
        VK_RIGHT | VK_TAB => step(1),
        VK_RETURN => {
            if let Some(action) = with_shown(|shown| shown.hover.clone()).flatten() {
                act(&action);
            }
        }
        _ => {
            let key = u8::try_from(key).map_or('\0', char::from);
            if let Some(index) = app::config().layout_for_key(key) {
                act(&Action::Pick(index));
            }
        }
    }
}

/// Moves the highlight along the pill.
fn step(by: isize) {
    let next = with_shown(|shown| {
        let targets = &shown.scene.targets;
        let current = targets.iter().position(|t| Some(&t.action) == shown.hover.as_ref());
        let count = targets.len() as isize;
        let next = match current {
            Some(i) => (i as isize + by).rem_euclid(count),
            None if by < 0 => count - 1,
            None => 0,
        };
        targets.get(next as usize).map(|t| t.action.clone())
    })
    .flatten();
    set_hover(next);
}

fn action_at(lparam: LPARAM) -> Option<Action> {
    let (x, y) = (f32::from(lparam as i16), f32::from((lparam >> 16) as i16));
    with_shown(|shown| shown.scene.hit(x / shown.fonts.scale, y / shown.fonts.scale).cloned()).flatten()
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: `track` is fully set up.
            unsafe { TrackMouseEvent(&mut track) };
            set_hover(action_at(lparam));
        }
        WM_MOUSELEAVE => {
            set_hover(None);
            if FLASHING.get() {
                start_timer();
            }
        }
        WM_LBUTTONUP => {
            if let Some(action) = action_at(lparam) {
                act(&action);
            }
        }
        // The "sys" kinds arrive if Alt is still held down from the hotkey.
        WM_KEYDOWN | WM_SYSKEYDOWN => on_key(wparam as u16),
        WM_SYSCHAR => {}
        WM_ACTIVATE if wparam & 0xFFFF == 0 => {
            if hwnd == WINDOW.get() && !app::config().keep_pill_visible {
                hide();
            }
        }
        WM_DPICHANGED => {
            let fonts = Fonts::new((wparam & 0xFFFF) as u32);
            with_shown(|shown| shown.fonts = fonts);
            refresh();
        }
        // Do not vanish from under the mouse; leaving starts the time again.
        WM_TIMER if with_shown(|shown| shown.hover.is_some()) != Some(true) => hide(),
        WM_TIMER => {}
        WM_SETTINGCHANGE => refresh(),
        // SAFETY: passes the message through unchanged.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    0
}
