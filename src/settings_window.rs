//! The command terminal: which programs go where, in what order, and every setting. It exists only while open, so it costs nothing the rest of the time.
//!
//! What it shows comes from `view`; this module adds the window, the two text boxes, and what
//! happens on each click and key press. Changes take effect as they are made.

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};
use std::sync::Once;

use windows_sys::Win32::Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, CreateSolidBrush, DeleteObject, EndPaint, InvalidateRect, ScreenToClient,
    SetBkColor, SetTextColor, HBRUSH, HDC, PAINTSTRUCT,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, EM_SETLIMITTEXT};
use windows_sys::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_MENU, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_TAB, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetCursorPos, GetForegroundWindow,
    GetWindowTextLengthW, GetWindowTextW, IsChild, LoadCursorW, MessageBoxW, RegisterClassW, SendMessageW,
    SetCursor, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow, EN_CHANGE, EN_SETFOCUS,
    ES_AUTOHSCROLL, IDC_ARROW, IDC_HAND, IDC_SIZEWE, IDYES, MB_ICONWARNING, MB_YESNO, MSG, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNA, SW_SHOWNORMAL, WM_ACTIVATE, WM_CAPTURECHANGED,
    WM_CLOSE, WM_COMMAND, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_SETFONT,
    WM_SETTINGCHANGE, WM_SYSKEYDOWN, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_CLIPCHILDREN, WS_MINIMIZEBOX,
    WS_SYSMENU,
};

use crate::canvas::{self, gdi_color, Canvas, Fonts};
use crate::catalogue::{self, Installed};
use crate::config::{Layout, Others, Rule, When, MAX_LAYOUTS, MAX_PROGRAMS};
use crate::hotkey::Hotkey;
use crate::kinds::Kind;
use crate::menu::{self, Item};
use crate::scene::{Font, Scene, Tone};
use crate::view::{self, Action, Model, Page, SettingsView};
use crate::win::{self, wide};
use crate::{app, autostart, pill, tray};

const CLASS: &str = "SlotTerminal";
const TITLE: &str = "Slot";
const STYLE: u32 = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
const NAME_BOX: usize = 1;
const ADD_BOX: usize = 2;
const WM_MOUSELEAVE: u32 = 0x02A3;
const MAX_SUGGESTIONS: usize = 5;
const GAPS: [i32; 6] = [0, 4, 8, 12, 16, 24];

struct State {
    model: Model,
    view: SettingsView,
    fonts: Fonts,
    name_box: HWND,
    add_box: HWND,
    /// Behind the text boxes.
    brush: HBRUSH,
    dark: bool,
    scroll: f32,
    dragging: Option<usize>,
    /// Listed the first time the add box is used.
    programs: Option<Vec<Installed>>,
    /// What each row of `model.left_out` would add, in the same order.
    left_out: Vec<Rule>,
}

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    /// Set while the program itself fills in a box, so that is not taken for typing.
    static FILLING: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` with the state. Never call Windows functions that send messages from inside it.
fn with<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with_borrow_mut(|state| state.as_mut().map(f))
}

// ------------------------------------------------------------ opening, closing

pub fn show() {
    if WINDOW.get().is_null() && !create() {
        app::report("The settings window could not be opened.");
        return;
    }
    let hwnd = WINDOW.get();
    // SAFETY: this program's own window.
    unsafe {
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }
}

/// The hotkey: opens the window, or closes it if it is already in use.
pub fn toggle() {
    let hwnd = WINDOW.get();
    // SAFETY: takes no arguments.
    if !hwnd.is_null() && unsafe { GetForegroundWindow() } == hwnd {
        finish();
    } else {
        show();
    }
}

/// Keeps the window above the ones being arranged behind it.
pub fn stay_in_front() {
    let hwnd = WINDOW.get();
    // SAFETY: takes no arguments.
    if !hwnd.is_null() && unsafe { GetForegroundWindow() } == hwnd {
        win::raise(hwnd);
    }
}

/// Puts the window in the middle of the monitor being arranged.
fn center() {
    let hwnd = WINDOW.get();
    let monitor = app::config().monitor;
    let (Some(monitor), Some(frame)) = (win::target_monitor(monitor.as_deref()), win::visible_frame(hwnd))
    else {
        return;
    };
    let area = monitor.work_area;
    let (x, y) = (area.center_x() - frame.w / 2, area.y + (area.h - frame.h) / 2);
    // SAFETY: this program's own window.
    unsafe { SetWindowPos(hwnd, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
}

/// Closes the window, then installs an update that was waiting so as not to interrupt.
fn finish() {
    close();
    app::install_update();
}

pub fn close() {
    let hwnd = WINDOW.replace(null_mut());
    if !hwnd.is_null() {
        // SAFETY: this program's own window.
        unsafe { DestroyWindow(hwnd) };
    }
    if let Some(state) = STATE.take() {
        // SAFETY: the text boxes using it are gone.
        unsafe { DeleteObject(state.brush) };
    }
}

pub fn is_open() -> bool {
    !WINDOW.get().is_null()
}

pub fn refresh_version() {
    if is_open() {
        let version = app::version_line();
        with(|s| s.model.version = version);
        update();
    }
}

/// Finds programs that are open, or in other layouts, but have no place in this one.
fn find_left_out() {
    let open = app::open_programs();
    with(|s| {
        let layout = s.model.layout();
        let mut found: Vec<Rule> = Vec::new();
        let is_new = |found: &[Rule], exe: &str, target: &str| {
            !layout.programs.iter().chain(found).any(|rule| rule.matches(exe, target))
        };
        for rule in s.model.config.layouts.iter().flat_map(|layout| &layout.programs) {
            if is_new(&found, &rule.exe, &rule.target) {
                found.push(rule.clone());
            }
        }
        for program in open {
            if is_new(&found, &program.exe, &program.target) {
                // Something that merely happens to be open should not be started every time.
                let mut rule = Rule::new(&display_name(&program.exe), &program.exe, 1);
                rule.target = program.target;
                rule.when = When::PlaceIfOpen;
                found.push(rule);
            }
        }
        s.model.left_out = found.iter().map(|rule| (rule.name.clone(), Kind::of(&rule.exe))).collect();
        s.left_out = found;
    });
}

fn display_name(exe: &str) -> String {
    let stem = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    match stem.to_ascii_lowercase().as_str() {
        "explorer" => "File Explorer".into(),
        "code" => "VS Code".into(),
        "msedge" => "Edge".into(),
        "windowsterminal" => "Terminal".into(),
        _ => {
            let mut letters = stem.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        }
    }
}

pub fn refresh_issues() {
    if !WINDOW.get().is_null() {
        let issues = app::issues();
        with(|s| s.model.issues = issues);
        update();
    }
}

/// The app filled in where some programs are; keep that when saving.
pub fn targets_changed() {
    let config = app::config();
    with(|s| {
        for rule in s.model.config.layouts.iter_mut().flat_map(|layout| &mut layout.programs) {
            let known = config.layouts.iter().flat_map(|l| &l.programs).find(|r| r.name == rule.name);
            if let Some(known) = known {
                rule.target.clone_from(&known.target);
                rule.exe.clone_from(&known.exe);
            }
        }
    });
}

fn create() -> bool {
    static REGISTER: Once = Once::new();
    let (class, title) = (wide(CLASS), wide(TITLE));
    // Created on the right monitor, so that it starts with that monitor's scaling.
    let area = win::target_monitor(app::config().monitor.as_deref()).map(|m| m.work_area).unwrap_or_default();
    // SAFETY: every pointer outlives its call.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(null());
        REGISTER.call_once(|| {
            let mut definition: WNDCLASSW = std::mem::zeroed();
            definition.lpfnWndProc = Some(window_proc);
            definition.hInstance = instance;
            definition.hIcon = tray::app_icon();
            definition.lpszClassName = class.as_ptr();
            RegisterClassW(&definition);
        });
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            STYLE,
            area.center_x(),
            area.y + area.h / 2,
            100,
            100,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    };
    if hwnd.is_null() {
        return false;
    }
    let (name_box, add_box) = (text_box(hwnd, NAME_BOX), text_box(hwnd, ADD_BOX));
    let config = app::config();
    let model = Model {
        monitor: monitor_label(config.monitor.as_deref()),
        selected: app::active().unwrap_or(0),
        start_with_windows: autostart::is_enabled(),
        issues: app::issues(),
        version: app::version_line(),
        config,
        ..Model::default()
    };
    // SAFETY: this program's own window.
    let fonts = Fonts::new(unsafe { GetDpiForWindow(hwnd) });
    let view = SettingsView {
        scene: Scene::new(view::WIDTH),
        name_box: None,
        add_box: None,
        screen: Default::default(),
    };
    STATE.set(Some(State {
        model,
        view,
        fonts,
        name_box,
        add_box,
        brush: null_mut(),
        dark: false,
        scroll: 0.0,
        dragging: None,
        programs: None,
        left_out: Vec::new(),
    }));
    WINDOW.set(hwnd);
    let hint = wide("Add a program");
    // SAFETY: this program's own controls, and `hint` outlives the call.
    unsafe {
        SendMessageW(add_box, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
        SendMessageW(name_box, EM_SETLIMITTEXT, 24, 0);
        SendMessageW(add_box, EM_SETLIMITTEXT, 60, 0);
    }
    follow_theme();
    use_fonts();
    show_name();
    find_left_out();
    update();
    center();
    true
}

fn text_box(parent: HWND, id: usize) -> HWND {
    let class = wide("EDIT");
    // SAFETY: `class` outlives the call, and a child window's "menu" is its id.
    unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            null(),
            WS_CHILD | ES_AUTOHSCROLL as u32,
            0,
            0,
            0,
            0,
            parent,
            id as _,
            GetModuleHandleW(null()),
            null(),
        )
    }
}

fn use_fonts() {
    let Some((name_box, title, add_box, body)) =
        with(|s| (s.name_box, s.fonts.handle(Font::Title), s.add_box, s.fonts.handle(Font::Body)))
    else {
        return;
    };
    // SAFETY: this program's own controls; the fonts live as long as they are used.
    unsafe {
        SendMessageW(name_box, WM_SETFONT, title as usize, 1);
        SendMessageW(add_box, WM_SETFONT, body as usize, 1);
    }
}

fn follow_theme() {
    let dark = canvas::is_dark();
    let surface = gdi_color(Tone::Surface.color(dark));
    // SAFETY: plain values; the old brush is replaced before it is freed.
    unsafe {
        let brush = CreateSolidBrush(surface);
        let old = with(|s| {
            s.dark = dark;
            std::mem::replace(&mut s.brush, brush)
        });
        DeleteObject(old.unwrap_or(null_mut()));
        let hwnd = WINDOW.get();
        let on = i32::from(dark);
        // Windows 10 ignores what it does not know.
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const on).cast(), 4);
        DwmSetWindowAttribute(hwnd, DWMWA_CAPTION_COLOR as u32, (&raw const surface).cast(), 4);
    }
}

// ------------------------------------------------------------------- drawing

/// Works out the view again, fits the window to it, and redraws.
fn update() {
    let hwnd = WINDOW.get();
    if hwnd.is_null() {
        return;
    }
    let Some(monitor) = win::monitor_with(hwnd) else { return };
    let Some((name_box, name_at, add_box, add_at, width, height, scale)) = with(|s| {
        let measure = |text: &str, font| s.fonts.measure(text, font);
        s.view = view::settings(&s.model, &measure);
        let scale = s.fonts.scale;
        let tallest = (monitor.work_area.h as f32 / scale - 60.0).max(200.0);
        let height = s.view.scene.height.min(tallest);
        s.scroll = s.scroll.clamp(0.0, s.view.scene.height - height);
        let place = |at: Option<crate::scene::Area>| {
            at.map(|a| [a.x, a.y - s.scroll, a.w, a.h].map(|v| (v * scale).round() as i32))
        };
        (s.name_box, place(s.view.name_box), s.add_box, place(s.view.add_box), view::WIDTH, height, scale)
    }) else {
        return;
    };
    let mut frame = RECT {
        left: 0,
        top: 0,
        right: (width * scale).round() as i32,
        bottom: (height * scale).round() as i32,
    };
    let mut client = RECT::default();
    // SAFETY: this program's own windows, and valid RECTs.
    unsafe {
        for (control, at) in [(name_box, name_at), (add_box, add_at)] {
            match at {
                Some([x, y, w, h]) => {
                    SetWindowPos(control, null_mut(), x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
                    ShowWindow(control, SW_SHOWNA);
                }
                None => {
                    ShowWindow(control, SW_HIDE);
                }
            }
        }
        GetClientRect(hwnd, &mut client);
        if (client.right, client.bottom) != (frame.right, frame.bottom) {
            AdjustWindowRectExForDpi(&mut frame, STYLE, 0, 0, GetDpiForWindow(hwnd));
            let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
            SetWindowPos(hwnd, null_mut(), 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
        InvalidateRect(hwnd, null(), 0);
    }
}

fn paint(hwnd: HWND) {
    let mut client = RECT::default();
    // SAFETY: this program's own window; each BeginPaint has its EndPaint.
    unsafe {
        GetClientRect(hwnd, &mut client);
        let mut paint: PAINTSTRUCT = std::mem::zeroed();
        let dc = BeginPaint(hwnd, &mut paint);
        with(|s| {
            if let Some(mut canvas) = Canvas::new(client.right, client.bottom) {
                canvas.draw(&s.view.scene, s.scroll, &s.fonts, s.dark);
                canvas.copy_to(dc);
            }
        });
        EndPaint(hwnd, &paint);
    }
}

// ------------------------------------------------------------- small helpers

fn text_of(control: HWND) -> String {
    // SAFETY: the buffer has room for the text and its null.
    unsafe {
        let mut buffer = vec![0u16; GetWindowTextLengthW(control) as usize + 1];
        GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32);
        win::from_wide(&buffer)
    }
}

fn set_text(control: HWND, text: &str) {
    let filling = FILLING.replace(true);
    // SAFETY: the text outlives the call.
    unsafe { SetWindowTextW(control, wide(text).as_ptr()) };
    FILLING.set(filling);
}

fn show_name() {
    if let Some((name_box, name)) = with(|s| (s.name_box, s.model.layout().name.clone())) {
        set_text(name_box, &name);
    }
}

fn say(message: Option<String>) {
    with(|s| s.model.message = message);
    update();
}

fn monitor_label(device: Option<&str>) -> String {
    let Some(device) = device else { return "Widest (automatic)".into() };
    let monitors = win::monitors();
    match monitors.iter().position(|m| m.device == device) {
        Some(i) => describe(i, &monitors[i]),
        None => "Not connected".into(),
    }
}

fn describe(index: usize, monitor: &win::Monitor) -> String {
    format!("Monitor {} ({} x {})", index + 1, monitor.bounds.w, monitor.bounds.h)
}

/// Shows a menu under the item that was clicked.
fn menu_for(action: &Action, items: &[Item]) -> Option<usize> {
    let hwnd = WINDOW.get();
    let mut at = with(|s| {
        let area = s.view.scene.area_of(action)?;
        let scale = s.fonts.scale;
        Some(POINT { x: (area.x * scale) as i32, y: ((area.bottom() - s.scroll) * scale) as i32 })
    })
    .flatten()?;
    // SAFETY: `at` is a valid POINT.
    unsafe { ClientToScreen(hwnd, &mut at) };
    menu::show(hwnd, items, at.x, at.y)
}

fn copy(text: &str) {
    let text = wide(text);
    // SAFETY: the memory is sized for the text, and Windows owns it once the clipboard has it.
    unsafe {
        if OpenClipboard(WINDOW.get()) == 0 {
            return;
        }
        EmptyClipboard();
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, size_of_val(text.as_slice()));
        let target = GlobalLock(memory).cast::<u16>();
        if !target.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), target, text.len());
            GlobalUnlock(memory);
            SetClipboardData(CF_UNICODETEXT as u32, memory);
        }
        CloseClipboard();
    }
}

// ------------------------------------------------------------------- editing

/// Puts the edited settings to use. If they cannot be, says why and keeps the old ones.
fn commit() -> bool {
    let Some(config) = with(|s| s.model.config.clone()) else { return false };
    let selected = with(|s| s.model.selected).unwrap_or(0);
    let before = app::config();
    let moves_windows = config.gap != before.gap
        || config.monitor != before.monitor
        || config.layouts.get(selected).map(|l| (&l.columns, &l.programs, l.others, &l.kinds))
            != before.layouts.get(selected).map(|l| (&l.columns, &l.programs, l.others, &l.kinds));
    let result = config.validate().and_then(|()| app::apply(config));
    let applied = result.is_ok();
    if applied && moves_windows {
        app::rearrange(selected);
    }
    pill::refresh();
    find_left_out();
    say(result.err());
    applied
}

/// Makes a change, or undoes it if it cannot be used.
fn change(f: impl FnOnce(&mut Model)) {
    let Some(before) = with(|s| {
        let before = s.model.config.clone();
        f(&mut s.model);
        before
    }) else {
        return;
    };
    if !commit() {
        with(|s| s.model.config = before);
        update();
    }
}

fn select(index: usize) {
    with(|s| {
        s.model.selected = index;
        s.model.message = None;
        s.model.suggestions.clear();
    });
    show_name();
    find_left_out();
    update();
}

fn activate(action: Action) {
    match action.clone() {
        Action::Pick(index) => {
            select(index);
            app::switch_to(index, false);
        }
        Action::Key | Action::Hotkey(_) => {
            with(|s| s.model.recording = Some(action));
            say(None);
            // SAFETY: this program's own window; key presses must come here, not to a text box.
            unsafe { SetFocus(WINDOW.get()) };
        }
        Action::FewerSections => change(|m| {
            let count = m.layout().columns.len();
            m.layout_mut().set_section_count(count - 1);
        }),
        Action::MoreSections => change(|m| {
            let count = m.layout().columns.len();
            m.layout_mut().set_section_count(count + 1);
        }),
        Action::Section(rule, section) => change(|m| m.layout_mut().programs[rule].section = section),
        Action::When(rule) => {
            const CHOICES: [When; 3] = [When::Open, When::PlaceIfOpen, When::Minimise];
            let Some(current) = with(|s| s.model.layout().programs[rule].when) else { return };
            let items = CHOICES.map(|when| Item::new(view::when_label(when), when == current));
            if let Some(chosen) = menu_for(&action, &items) {
                change(|m| m.layout_mut().programs[rule].when = CHOICES[chosen]);
            }
        }
        Action::Forward(rule) => change(|m| m.layout_mut().programs.swap(rule - 1, rule)),
        Action::Remove(rule) => change(|m| {
            m.layout_mut().programs.remove(rule);
        }),
        Action::Others => {
            const CHOICES: [Others; 3] = [Others::Minimise, Others::SortByKind, Others::LeaveAlone];
            let Some(current) = with(|s| s.model.layout().others) else { return };
            let items = CHOICES.map(|others| Item::new(view::others_label(others), others == current));
            if let Some(chosen) = menu_for(&action, &items) {
                change(|m| m.layout_mut().others = CHOICES[chosen]);
            }
        }
        Action::Adopt(index, section) => {
            let Some(mut rule) = with(|s| s.left_out.get(index).cloned()).flatten() else { return };
            if with(|s| s.model.layout().programs.len()) >= Some(MAX_PROGRAMS) {
                say(Some(format!("A layout can have up to {MAX_PROGRAMS} programs.")));
                return;
            }
            rule.section = section;
            change(|m| m.layout_mut().programs.push(rule));
        }
        Action::Kind(kind, section) => change(|m| {
            m.layout_mut().kinds.insert(kind, section);
        }),
        Action::AutoUpdate => change(|m| m.config.auto_update = !m.config.auto_update),
        Action::CheckForUpdates => app::check_for_updates(),
        Action::Suggestion(index) => add_program(index),
        Action::NewLayout => new_layout(),
        Action::DeleteLayout => delete_layout(),
        Action::General | Action::Back => {
            with(|s| {
                s.model.page = if action == Action::General { Page::General } else { Page::Layout };
                s.model.suggestions.clear();
                (s.model.hover, s.model.focus, s.scroll) = (None, None, 0.0);
            });
            say(None);
        }
        Action::Startup => {
            let result = autostart::set_enabled(!autostart::is_enabled());
            with(|s| s.model.start_with_windows = autostart::is_enabled());
            say(result.err().map(|e| format!("Could not change this: {e}")));
        }
        Action::KeepPill => {
            change(|m| m.config.keep_pill_visible = !m.config.keep_pill_visible);
            pill::settings_changed();
        }
        Action::Monitor => choose_monitor(&action),
        Action::Gap => {
            let Some(current) = with(|s| s.model.config.gap) else { return };
            let items = GAPS.map(|gap| Item::new(view::gap_label(gap), gap == current));
            if let Some(chosen) = menu_for(&action, &items) {
                change(|m| m.config.gap = GAPS[chosen]);
            }
        }
        Action::CopyIssues => copy(&app::issues().join("\r\n")),
        Action::ClearIssues => app::clear_issues(),
        Action::Divider(_) | Action::Settings => {}
    }
}

fn choose_monitor(action: &Action) {
    let monitors = win::monitors();
    let Some(current) = with(|s| s.model.config.monitor.clone()) else { return };
    let mut items = vec![Item::new(monitor_label(None), current.is_none())];
    items.extend(
        monitors
            .iter()
            .enumerate()
            .map(|(i, m)| Item::new(describe(i, m), current.as_deref() == Some(&m.device))),
    );
    if let Some(chosen) = menu_for(action, &items) {
        let device = chosen.checked_sub(1).map(|i| monitors[i].device.clone());
        let label = monitor_label(device.as_deref());
        change(|m| {
            m.config.monitor = device;
            m.monitor = label;
        });
    }
}

fn new_layout() {
    if with(|s| s.model.config.layouts.len()) >= Some(MAX_LAYOUTS) {
        say(Some(format!("You can have up to {MAX_LAYOUTS} layouts.")));
        return;
    }
    change(|m| {
        let key = m.config.free_key();
        m.config.layouts.push(Layout::new("New", key, &[50.0, 50.0], Others::LeaveAlone, Vec::new()));
        m.selected = m.config.layouts.len() - 1;
    });
    show_name();
    if let Some(name_box) = with(|s| s.name_box) {
        const EM_SETSEL: u32 = 0x00B1;
        // SAFETY: this program's own control.
        unsafe {
            SetFocus(name_box);
            SendMessageW(name_box, EM_SETSEL, 0, -1);
        }
    }
}

fn delete_layout() {
    let Some((index, name)) = with(|s| (s.model.selected, s.model.layout().name.clone())) else { return };
    let question = wide(&format!("Delete the layout {name}?"));
    // SAFETY: both strings outlive the call.
    let answer = unsafe {
        MessageBoxW(WINDOW.get(), question.as_ptr(), wide(TITLE).as_ptr(), MB_YESNO | MB_ICONWARNING)
    };
    if answer != IDYES {
        return;
    }
    // Before committing, so that no window is moved for a layout that has shifted along.
    app::layout_deleted(index);
    change(|m| {
        m.config.layouts.remove(index);
        m.selected = index.min(m.config.layouts.len() - 1);
    });
    show_name();
    update();
}

fn name_changed() {
    let Some(name_box) = with(|s| s.name_box) else { return };
    let name = text_of(name_box).trim().to_string();
    if name.is_empty() {
        say(Some("Every layout needs a name.".into()));
    } else {
        change(|m| m.layout_mut().name = name);
    }
}

// ----------------------------------------------------------- adding programs

fn list_programs() {
    if with(|s| s.programs.is_some()) != Some(false) {
        return;
    }
    let mut programs = catalogue::installed();
    // Programs that are open but not in the Start menu.
    for hwnd in win::app_windows() {
        if hwnd == WINDOW.get() {
            continue;
        }
        let Some(program) = win::program(hwnd) else { continue };
        let known = programs.iter().any(|p| {
            p.exe.eq_ignore_ascii_case(&program.exe) || p.target.eq_ignore_ascii_case(&program.target)
        });
        if !known {
            let name = program.exe.trim_end_matches(".exe").to_string();
            programs.push(Installed { name, exe: program.exe, target: program.target });
        }
    }
    with(|s| s.programs = Some(programs));
}

/// The best matches for what is typed, as positions in the list of programs.
fn matches(state: &State, typed: &str) -> Vec<usize> {
    let typed = typed.trim().to_lowercase();
    let Some(programs) = state.programs.as_ref().filter(|_| !typed.is_empty()) else { return Vec::new() };
    let rules = &state.model.layout().programs;
    let mut found: Vec<(usize, usize, usize)> = programs
        .iter()
        .enumerate()
        .filter(|(_, p)| !rules.iter().any(|r| r.name == p.name || r.matches(&p.exe, &p.target)))
        .filter_map(|(i, p)| p.name.to_lowercase().find(&typed).map(|at| (at.min(1), p.name.len(), i)))
        .collect();
    found.sort_unstable();
    found.into_iter().take(MAX_SUGGESTIONS).map(|(_, _, i)| i).collect()
}

fn add_box_changed() {
    let Some(add_box) = with(|s| s.add_box) else { return };
    let typed = text_of(add_box);
    with(|s| {
        let found = matches(s, &typed);
        let programs = s.programs.as_deref().unwrap_or_default();
        s.model.suggestions = found.into_iter().map(|i| programs[i].name.clone()).collect();
        s.model.highlighted = 0;
        s.model.message = None;
    });
    update();
}

fn add_program(index: usize) {
    let Some(add_box) = with(|s| s.add_box) else { return };
    let typed = text_of(add_box);
    let chosen = with(|s| {
        let position = *matches(s, &typed).get(index)?;
        s.programs.as_ref()?.get(position).cloned()
    })
    .flatten();
    let Some(program) = chosen else {
        if !typed.trim().is_empty() {
            say(Some(format!("No program called \"{}\" was found.", typed.trim())));
        }
        return;
    };
    if with(|s| s.model.layout().programs.len()) >= Some(MAX_PROGRAMS) {
        say(Some(format!("A layout can have up to {MAX_PROGRAMS} programs.")));
        return;
    }
    set_text(add_box, "");
    change(|m| {
        m.suggestions.clear();
        m.layout_mut().programs.push(Rule {
            name: program.name,
            exe: program.exe,
            target: program.target,
            section: 1,
            when: When::Open,
        });
    });
}

// ------------------------------------------------------------------ keyboard

/// Sees each key press before the text boxes do. Returns true if it was dealt with.
pub fn handles_key(message: &MSG) -> bool {
    let hwnd = WINDOW.get();
    if hwnd.is_null() || !matches!(message.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
        return false;
    }
    // SAFETY: this program's own window.
    if message.hwnd != hwnd && unsafe { IsChild(hwnd, message.hwnd) } == 0 {
        return false;
    }
    let key = message.wParam as u16;
    if let Some(action) = with(|s| s.model.recording.clone()).flatten() {
        record(&action, key);
        return true;
    }
    let Some((name_box, add_box)) = with(|s| (s.name_box, s.add_box)) else { return false };
    let typing = message.hwnd == name_box || message.hwnd == add_box;
    match key {
        VK_TAB => move_focus(message.hwnd, is_down(VK_SHIFT)),
        VK_ESCAPE if with(|s| !s.model.suggestions.is_empty()) == Some(true) => {
            set_text(add_box, "");
            add_box_changed();
        }
        VK_ESCAPE => finish(),
        VK_RETURN if message.hwnd == add_box => {
            add_program(with(|s| s.model.highlighted).unwrap_or(0));
        }
        VK_UP | VK_DOWN if message.hwnd == add_box => {
            with(|s| {
                let last = s.model.suggestions.len().saturating_sub(1);
                let step = if key == VK_UP { -1 } else { 1 };
                s.model.highlighted = s.model.highlighted.saturating_add_signed(step).min(last);
            });
            update();
        }
        VK_RETURN | VK_SPACE if !typing => {
            if let Some(action) = with(|s| s.model.focus.clone()).flatten() {
                activate(action);
            }
        }
        VK_LEFT | VK_RIGHT if !typing => {
            if let Some(Action::Divider(index)) = with(|s| s.model.focus.clone()).flatten() {
                let step = if key == VK_LEFT { -5.0 } else { 5.0 };
                change(|m| {
                    let percent = m.layout().columns[index] + step;
                    m.layout_mut().move_divider(index, percent);
                });
            }
        }
        _ if !typing => {
            let letter = u8::try_from(key).map_or('\0', char::from);
            let Some(index) = with(|s| s.model.config.layout_for_key(letter)).flatten() else { return false };
            activate(Action::Pick(index));
        }
        _ => return false,
    }
    true
}

fn is_down(key: u16) -> bool {
    // SAFETY: takes a plain value.
    unsafe { GetKeyState(i32::from(key)) < 0 }
}

/// Tab goes through the name box, then everything clickable, then the add box.
fn move_focus(from: HWND, backwards: bool) {
    let Some((boxes, next)) = with(|s| {
        let has_boxes = s.view.name_box.is_some();
        let mut stops: Vec<Result<Action, HWND>> = Vec::new();
        if has_boxes {
            stops.push(Err(s.name_box));
        }
        stops.extend(s.view.scene.targets.iter().map(|t| Ok(t.action.clone())));
        if has_boxes {
            stops.push(Err(s.add_box));
        }
        let current = stops.iter().position(|stop| match stop {
            Ok(action) => s.model.focus.as_ref() == Some(action),
            Err(control) => *control == from,
        });
        let next = match (current, backwards) {
            (Some(i), true) => (i + stops.len() - 1) % stops.len(),
            (Some(i), false) => (i + 1) % stops.len(),
            (None, true) => stops.len() - 1,
            (None, false) => 0,
        };
        let next = stops.swap_remove(next);
        s.model.focus = next.as_ref().ok().cloned();
        (WINDOW.get(), next)
    }) else {
        return;
    };
    // SAFETY: this program's own windows.
    unsafe { SetFocus(next.err().unwrap_or(boxes)) };
    update();
}

/// Takes the key press that a key cap was waiting for.
fn record(action: &Action, key: u16) {
    if [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].contains(&key) {
        return;
    }
    with(|s| s.model.recording = None);
    if key == VK_ESCAPE {
        update();
        return;
    }
    let key = u8::try_from(key).unwrap_or(0);
    let hotkey = Hotkey {
        win: is_down(VK_LWIN) || is_down(VK_RWIN),
        ctrl: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        shift: is_down(VK_SHIFT),
        key,
    };
    let text = hotkey.to_string();
    change(|m| match action {
        Action::Key => m.layout_mut().key = char::from(key),
        Action::Hotkey(0) => m.config.launch_hotkey = text,
        Action::Hotkey(1) => m.config.cycle_hotkey = text,
        _ => m.config.terminal_hotkey = text,
    });
}

// --------------------------------------------------------------------- mouse

fn point(lparam: LPARAM) -> (f32, f32) {
    let (x, y) = (f32::from(lparam as i16), f32::from((lparam >> 16) as i16));
    with(|s| (x / s.fonts.scale, y / s.fonts.scale + s.scroll)).unwrap_or_default()
}

fn mouse_moved(hwnd: HWND, lparam: LPARAM) {
    let (x, y) = point(lparam);
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: `track` is fully set up.
    unsafe { TrackMouseEvent(&mut track) };
    let changed = with(|s| match s.dragging {
        Some(index) => {
            let layout = s.model.layout_mut();
            let before = layout.columns.clone();
            let total: f64 = before.iter().sum();
            let left: f64 = before[..index].iter().sum();
            let at = f64::from((x - s.view.screen.x) / s.view.screen.w) * total;
            layout.move_divider(index, at - left);
            layout.columns != before
        }
        None => {
            let hover = s.view.scene.hit(x, y).cloned();
            let changed = s.model.hover != hover;
            s.model.hover = hover;
            changed
        }
    });
    if changed == Some(true) {
        update();
    }
}

fn mouse_down(hwnd: HWND, lparam: LPARAM) {
    let (x, y) = point(lparam);
    let hit = with(|s| {
        s.model.focus = None;
        s.model.recording = None;
        s.view.scene.hit(x, y).cloned()
    })
    .flatten();
    // SAFETY: this program's own window.
    unsafe { SetFocus(hwnd) };
    if let Some(Action::Divider(index)) = hit {
        with(|s| s.dragging = Some(index));
        // SAFETY: as above; released on button up.
        unsafe { SetCapture(hwnd) };
    }
    update();
}

fn mouse_up(lparam: LPARAM) {
    if with(|s| s.dragging.is_some()) == Some(true) {
        // SAFETY: takes no arguments. WM_CAPTURECHANGED then ends the drag.
        unsafe { ReleaseCapture() };
        return;
    }
    let (x, y) = point(lparam);
    if let Some(action) = with(|s| s.view.scene.hit(x, y).cloned()).flatten() {
        activate(action);
    }
}

fn set_cursor(hwnd: HWND) -> bool {
    let mut at = POINT::default();
    // SAFETY: `at` is a valid POINT.
    unsafe {
        GetCursorPos(&mut at);
        ScreenToClient(hwnd, &mut at);
    }
    let hit = with(|s| {
        let scale = s.fonts.scale;
        s.view.scene.hit(at.x as f32 / scale, at.y as f32 / scale + s.scroll).cloned()
    })
    .flatten();
    let cursor = match hit {
        Some(Action::Divider(_)) => IDC_SIZEWE,
        Some(_) => IDC_HAND,
        None => IDC_ARROW,
    };
    // SAFETY: a built-in cursor.
    unsafe { SetCursor(LoadCursorW(null_mut(), cursor)) };
    true
}

// ------------------------------------------------------------------ messages

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE => mouse_moved(hwnd, lparam),
        WM_MOUSELEAVE => {
            with(|s| s.model.hover = None);
            update();
        }
        WM_LBUTTONDOWN => mouse_down(hwnd, lparam),
        WM_LBUTTONUP => mouse_up(lparam),
        WM_CAPTURECHANGED => {
            if with(|s| s.dragging.take().is_some()) == Some(true) {
                commit();
            }
        }
        WM_MOUSEWHEEL => {
            let turned = f32::from((wparam >> 16) as i16) / 120.0;
            with(|s| s.scroll -= turned * 48.0);
            update();
        }
        // Low word 1 means the mouse is over the window's contents, not its frame.
        WM_SETCURSOR if wparam as HWND == hwnd && lparam & 0xFFFF == 1 => {
            return LRESULT::from(set_cursor(hwnd));
        }
        WM_COMMAND if !FILLING.get() => match (wparam & 0xFFFF, (wparam >> 16) as u32) {
            (NAME_BOX, EN_CHANGE) => name_changed(),
            (ADD_BOX, EN_CHANGE) => add_box_changed(),
            (_, EN_SETFOCUS) => {
                with(|s| s.model.focus = None);
                // SAFETY: takes no arguments.
                if with(|s| s.add_box) == Some(unsafe { GetFocus() }) {
                    list_programs();
                }
                update();
            }
            _ => {}
        },
        WM_CTLCOLOREDIT => {
            let Some((dark, brush)) = with(|s| (s.dark, s.brush)) else { return 0 };
            // SAFETY: Windows passes the text box's device context.
            unsafe {
                SetTextColor(wparam as HDC, gdi_color(Tone::Text.color(dark)));
                SetBkColor(wparam as HDC, gdi_color(Tone::Surface.color(dark)));
            }
            return brush as LRESULT;
        }
        WM_DPICHANGED => {
            let fonts = Fonts::new((wparam & 0xFFFF) as u32);
            let old = with(|s| std::mem::replace(&mut s.fonts, fonts));
            use_fonts();
            // Only now are the old fonts out of use.
            drop(old);
            update();
        }
        // Programs may have opened or closed while another window was in use.
        WM_ACTIVATE if wparam & 0xFFFF != 0 => {
            find_left_out();
            update();
            // SAFETY: passes the message through unchanged; this gives back the keyboard.
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        WM_SETTINGCHANGE => {
            follow_theme();
            update();
        }
        WM_CLOSE => finish(),
        WM_DESTROY => {}
        // SAFETY: passes the message through unchanged.
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    0
}
