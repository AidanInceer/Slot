//! The background part: hotkeys, layouts, and the hidden window that ties them together.
//!
//! Nothing here polls while idle. The program sleeps until Windows reports a hotkey, a new
//! window or a tray click. A timer runs only while programs are opening or moving.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write;
use std::path::PathBuf;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, SYSTEMTIME, WPARAM,
};
use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow, DestroyWindow,
    DispatchMessageW, FindWindowW, GetForegroundWindow, GetMessageW, KillTimer, PostMessageW,
    PostQuitMessage, RegisterClassW, RegisterShellHookWindow, RegisterWindowMessageW, SetTimer,
    TranslateMessage, HSHELL_WINDOWACTIVATED, HSHELL_WINDOWCREATED, HSHELL_WINDOWDESTROYED, MSG, WM_APP,
    WM_CLOSE, WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP, WM_RBUTTONUP, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
};

use crate::catalogue::{self, Installed};
use crate::config::{self, Config, Others, Rule, When};
use crate::hotkey::Hotkey;
use crate::kinds::Kind;
use crate::win::{self, wide, Placement, Program};
use crate::zones::{self, Rect};
use crate::{autostart, chord, menu, pill, settings_window, tray, updater};

const CLASS: &str = "SlotMain";
const WM_TRAY: u32 = WM_APP + 1;
const WM_COMMAND_LINE: u32 = WM_APP + 2;
const WM_CHORD: u32 = WM_APP + 3;
const WM_LAUNCH: u32 = WM_APP + 4;
const WM_UPDATE: u32 = WM_APP + 5;
const JOB_TIMER: usize = 1;
const CHORD_TIMER: usize = 2;
const UPDATE_TIMER: usize = 3;
const UPDATE_EVERY_MS: u32 = 24 * 60 * 60 * 1000;
/// Lets a busy sign-in settle before going online.
const FIRST_UPDATE_MS: u32 = 60 * 1000;

/// Command-line requests, sent to the copy that is already running.
const COMMAND_PILL: usize = 1;
const COMMAND_SETTINGS: usize = 2;
const COMMAND_QUIT: usize = 3;
const COMMAND_CYCLE: usize = 4;
/// The first run after an update.
const COMMAND_UPDATED: usize = 5;
const COMMAND_LAYOUT: usize = 100;

// In the order of `Config::hotkeys`.
const HOTKEY_LAUNCH: usize = 0;
const HOTKEY_CYCLE: usize = 1;
const HOTKEY_TERMINAL: usize = 2;
const HOTKEY_LEFT: usize = 3;
const HOTKEY_RIGHT: usize = 4;

/// Like `HSHELL_WINDOWACTIVATED`, for some full-screen programs.
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;

const MAX_ISSUES: usize = 100;
/// Time for a new window to finish drawing itself.
const SETTLE_MS: u64 = 250;
const RETRY_MS: u64 = 150;
/// Some programs restore their old position just after opening, so look once more.
const RECHECK_MS: u64 = 900;
const MAX_TRIES: u32 = 5;
/// How often, and how many times, to look for the window of a program being opened.
const AWAIT_MS: u64 = 500;
const AWAIT_TRIES: u32 = 60;
/// Pressing the hotkey again while a program is still starting does not open it twice.
const OPENING_MS: u64 = 15_000;

#[derive(Clone, Copy)]
enum Task {
    /// See whether a new window has a rule.
    Inspect,
    Place(Rect),
    /// Wait for a program that was just opened, by its place in the layout.
    Await(usize),
    /// Put each section's windows in order, front one last.
    Stack,
}

#[derive(Clone, Copy)]
struct Job {
    hwnd: HWND,
    due: u64,
    tries: u32,
    task: Task,
}

#[derive(Default)]
struct Update {
    /// Someone pressed the button, so say how it went.
    asked: bool,
    status: String,
    /// Downloaded and waiting for the command terminal to close.
    ready: Option<PathBuf>,
}

struct App {
    hwnd: HWND,
    path: PathBuf,
    config: Config,
    /// The layout last switched to since the program started.
    active: Option<usize>,
    /// When each program was last opened, by name.
    opened: HashMap<String, u64>,
    issues: VecDeque<String>,
    jobs: Vec<Job>,
    /// New windows already dealt with, so that ones you move by hand stay put.
    seen: HashSet<usize>,
    /// The launch shortcut is off while a program that outranks this one has the keyboard.
    launch_paused: bool,
    update: Update,
    shell_message: u32,
    taskbar_message: u32,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the app's state. Never call Windows functions that can send messages from
/// inside `f`: they may come straight back here while the state is borrowed.
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with_borrow_mut(|app| app.as_mut().map(f))
}

fn main_window() -> HWND {
    with_app(|app| app.hwnd).unwrap_or(null_mut())
}

pub(crate) fn config() -> Config {
    with_app(|app| app.config.clone()).unwrap_or_default()
}

pub(crate) fn active() -> Option<usize> {
    with_app(|app| app.active).flatten()
}

/// Newest first.
pub(crate) fn issues() -> Vec<String> {
    with_app(|app| app.issues.iter().cloned().collect()).unwrap_or_default()
}

pub(crate) fn clear_issues() {
    with_app(|app| app.issues.clear());
    settings_window::refresh_issues();
}

pub(crate) fn report(text: &str) {
    let mut now = SYSTEMTIME::default();
    // SAFETY: `now` is a valid SYSTEMTIME to write to.
    unsafe { GetLocalTime(&mut now) };
    let line = format!("{:02}:{:02}:{:02}  {text}", now.wHour, now.wMinute, now.wSecond);
    with_app(|app| {
        app.issues.push_front(line);
        app.issues.truncate(MAX_ISSUES);
    });
    settings_window::refresh_issues();
}

// ------------------------------------------------------------------- startup

pub fn run() -> i32 {
    let command = match parse_arguments(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(()) => return 2,
    };
    let name = wide("Slot-single-instance");
    // SAFETY: the mutex is held on purpose until the process ends.
    let is_running = || unsafe {
        let mutex = CreateMutexW(null(), 0, name.as_ptr());
        let taken = !mutex.is_null() && GetLastError() == ERROR_ALREADY_EXISTS;
        if taken {
            CloseHandle(mutex);
        }
        taken
    };
    let mut already_running = is_running();
    if command == Some(COMMAND_UPDATED) {
        // The version being replaced is on its way out.
        for _ in 0..50 {
            if !already_running {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
            already_running = is_running();
        }
    }
    if already_running {
        return forward(command.unwrap_or(COMMAND_PILL));
    }
    if command == Some(COMMAND_QUIT) {
        return 0;
    }
    log_crashes();

    let path = config::folder().join("settings.json");
    close_old_program();
    config::adopt_old_settings(&path);
    let loaded = config::load(&path);
    // SAFETY: the first COM call on this thread; opening programs relies on it.
    unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
    let Some(hwnd) = create_window() else { return 1 };
    let (shell, taskbar) = (wide("SHELLHOOK"), wide("TaskbarCreated"));
    // SAFETY: both names are null-terminated.
    let (shell_message, taskbar_message) =
        unsafe { (RegisterWindowMessageW(shell.as_ptr()), RegisterWindowMessageW(taskbar.as_ptr())) };
    menu::follow_theme();
    APP.set(Some(App {
        hwnd,
        path,
        config: loaded.config,
        active: None,
        opened: HashMap::new(),
        issues: VecDeque::new(),
        jobs: Vec::new(),
        seen: HashSet::new(),
        launch_paused: false,
        update: Update::default(),
        shell_message,
        taskbar_message,
    }));

    // At sign-in the taskbar may not be ready; TaskbarCreated then adds the icon.
    tray::add(hwnd, WM_TRAY, None);
    if let Some(problem) = loaded.problem {
        report(&problem);
    }
    // SAFETY: `hwnd` is this program's own window.
    if unsafe { RegisterShellHookWindow(hwnd) } == 0 {
        report("Windows would not report new windows, so apps are only arranged when you switch layout.");
    }
    for problem in register_hotkeys() {
        report(&problem);
    }
    let startup = if loaded.first_run { autostart::set_enabled(true) } else { autostart::repair() };
    if let Err(e) = startup {
        report(&format!("Could not set up starting with Windows: {e}"));
    }
    if loaded.first_run {
        save();
    }
    if config().keep_pill_visible {
        pill::show(false);
    }
    // SAFETY: this program's own window.
    unsafe { SetTimer(hwnd, UPDATE_TIMER, FIRST_UPDATE_MS, None) };
    // On the first run, show the pill so there is something to see.
    if let Some(command) = command.or(loaded.first_run.then_some(COMMAND_PILL)) {
        run_command(command);
    }
    message_loop()
}

/// Before it was called Slot, this program had another window name. Two would fight.
fn close_old_program() {
    let class = wide("LayoutSwitcherMain");
    // SAFETY: the class name is null-terminated; a missing window gives null.
    unsafe {
        let old = FindWindowW(class.as_ptr(), null());
        if !old.is_null() {
            PostMessageW(old, WM_CLOSE, 0, 0);
            // Its shortcuts are free once its window has gone.
            for _ in 0..20 {
                if !win::window_exists(old) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
}

fn parse_arguments(mut arguments: impl Iterator<Item = String>) -> Result<Option<usize>, ()> {
    let command = match arguments.next().as_deref() {
        None => None,
        Some("--pill") => Some(COMMAND_PILL),
        Some("--cycle") => Some(COMMAND_CYCLE),
        Some("--updated") => Some(COMMAND_UPDATED),
        Some("--settings") => Some(COMMAND_SETTINGS),
        Some("--quit") => Some(COMMAND_QUIT),
        Some("--switch") => {
            let number: usize = arguments.next().ok_or(())?.parse().map_err(|_| ())?;
            let index = number.checked_sub(1).filter(|&i| i < config::MAX_LAYOUTS).ok_or(())?;
            Some(COMMAND_LAYOUT + index)
        }
        Some(_) => return Err(()),
    };
    arguments.next().map_or(Ok(command), |_| Err(()))
}

fn forward(command: usize) -> i32 {
    let class = wide(CLASS);
    // SAFETY: the class name is null-terminated; a missing window gives null.
    unsafe {
        let running = FindWindowW(class.as_ptr(), null());
        if running.is_null() {
            return 1;
        }
        // Lets the running copy bring its settings window to the front.
        AllowSetForegroundWindow(win::process_id(running));
        i32::from(PostMessageW(running, WM_COMMAND_LINE, command, 0) == 0)
    }
}

/// There is no console, so leave a note in the settings folder if something goes badly wrong.
fn log_crashes() {
    std::panic::set_hook(Box::new(|info| {
        let folder = config::folder();
        let _ = std::fs::create_dir_all(&folder);
        let log = std::fs::File::options().create(true).append(true).open(folder.join("crash.log"));
        if let Ok(mut log) = log {
            let _ = writeln!(log, "{} {info}", env!("CARGO_PKG_VERSION"));
        }
    }));
}

fn create_window() -> Option<HWND> {
    let class = wide(CLASS);
    // SAFETY: `class` outlives both calls. The window is a hidden top-level one, because
    // message-only windows do not receive shell broadcasts.
    let hwnd = unsafe {
        let instance = GetModuleHandleW(null());
        let mut definition: WNDCLASSW = std::mem::zeroed();
        definition.lpfnWndProc = Some(window_proc);
        definition.hInstance = instance;
        definition.lpszClassName = class.as_ptr();
        RegisterClassW(&definition);
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    };
    (!hwnd.is_null()).then_some(hwnd)
}

fn message_loop() -> i32 {
    // SAFETY: the standard message loop.
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            if !settings_window::handles_key(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        message.wParam as i32
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_HOTKEY => on_hotkey(wparam),
        WM_TIMER if wparam == JOB_TIMER => run_due_jobs(),
        WM_TIMER if wparam == CHORD_TIMER => chord::timed_out(),
        WM_CHORD => switch_to(wparam, true),
        WM_LAUNCH => start_chord(),
        WM_TIMER if wparam == UPDATE_TIMER => {
            // SAFETY: this program's own window. This replaces the shorter first wait.
            unsafe { SetTimer(hwnd, UPDATE_TIMER, UPDATE_EVERY_MS, None) };
            if config().auto_update {
                updater::check(hwnd, WM_UPDATE);
            }
        }
        // SAFETY: only `updater::check` posts this message, once for each check.
        WM_UPDATE => on_update(unsafe { updater::receive(lparam) }),
        WM_SETTINGCHANGE => tray::refresh_icon(hwnd),
        WM_TRAY => on_tray(hwnd, lparam as u32),
        WM_COMMAND_LINE => run_command(wparam),
        // SAFETY: this program's own window.
        WM_CLOSE => unsafe {
            DestroyWindow(hwnd);
        },
        WM_DESTROY => {
            unregister_hotkeys();
            tray::remove(hwnd);
            // SAFETY: this program's own window and message loop.
            unsafe {
                DeregisterShellHookWindow(hwnd);
                PostQuitMessage(0);
            }
        }
        _ => {
            let registered = with_app(|app| (app.shell_message, app.taskbar_message));
            match registered {
                Some((shell, _)) if message == shell => on_shell_event(wparam as u32, lparam as HWND),
                Some((_, taskbar)) if message == taskbar => {
                    tray::add(hwnd, WM_TRAY, active_name().as_deref());
                }
                // SAFETY: passes the message through unchanged.
                _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
            }
        }
    }
    0
}

fn active_name() -> Option<String> {
    with_app(|app| Some(app.config.layouts.get(app.active?)?.name.clone())).flatten()
}

fn on_tray(hwnd: HWND, event: u32) {
    let choice = match event {
        WM_LBUTTONUP => {
            pill::show(true);
            None
        }
        WM_RBUTTONUP => tray::show_menu(hwnd, &config(), active()),
        _ => None,
    };
    match choice {
        Some(tray::Choice::Layout(index)) => switch_to(index, true),
        Some(tray::Choice::Settings) => settings_window::show(),
        Some(tray::Choice::Exit) => quit(),
        None => {}
    }
}

fn quit() {
    settings_window::close();
    pill::hide();
    // SAFETY: this program's own window.
    unsafe { DestroyWindow(main_window()) };
}

fn run_command(command: usize) {
    match command {
        COMMAND_PILL => pill::show(true),
        COMMAND_CYCLE => cycle(),
        COMMAND_UPDATED => {}
        COMMAND_SETTINGS => settings_window::show(),
        COMMAND_QUIT => quit(),
        n if n >= COMMAND_LAYOUT => switch_to(n - COMMAND_LAYOUT, true),
        _ => {}
    }
}

// ------------------------------------------------------------------- hotkeys

fn on_hotkey(id: usize) {
    match id {
        HOTKEY_LAUNCH => start_chord(),
        HOTKEY_CYCLE => cycle(),
        HOTKEY_TERMINAL => settings_window::toggle(),
        HOTKEY_LEFT => move_active_window(-1),
        HOTKEY_RIGHT => move_active_window(1),
        _ => {}
    }
}

/// Returns a message for each shortcut that Windows refused.
fn register_hotkeys() -> Vec<String> {
    let (hwnd, config) = (main_window(), config());
    let mut problems = Vec::new();
    with_app(|app| app.launch_paused = false);
    for (id, (label, text)) in config.hotkeys().into_iter().enumerate() {
        let Ok(hotkey) = text.parse::<Hotkey>() else { continue };
        let modifiers = [
            (hotkey.win, MOD_WIN),
            (hotkey.ctrl, MOD_CONTROL),
            (hotkey.alt, MOD_ALT),
            (hotkey.shift, MOD_SHIFT),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .fold(MOD_NOREPEAT, |all, (_, flag)| all | flag);
        // SAFETY: as in `outranks_us`; takes no arguments.
        if id == HOTKEY_LAUNCH && win::outranks_us(unsafe { GetForegroundWindow() }) {
            with_app(|app| app.launch_paused = true);
            continue;
        }
        // SAFETY: plain values and this program's own window.
        if unsafe { RegisterHotKey(hwnd, id as i32, modifiers, u32::from(hotkey.key)) } == 0 {
            if id == HOTKEY_LAUNCH && chord::guard(hwnd, WM_LAUNCH, hotkey) {
                continue;
            }
            problems.push(format!("{label}: {hotkey} is already used by another program."));
        }
    }
    problems
}

fn unregister_hotkeys() {
    chord::stop_guarding();
    let hwnd = main_window();
    for id in HOTKEY_LAUNCH..=HOTKEY_RIGHT {
        // SAFETY: plain values; an id that was never registered is ignored.
        unsafe { UnregisterHotKey(hwnd, id as i32) };
    }
}

fn start_chord() {
    let config = config();
    let Ok(hotkey) = config.launch_hotkey.parse() else { return };
    let letters = config.layouts.iter().map(|layout| layout.key).collect();
    if chord::begin(main_window(), CHORD_TIMER, WM_CHORD, &hotkey, letters) {
        return;
    }
    // The pill takes a letter too.
    pill::show(true);
}

/// Windows would not let this program pass on what the launch shortcut types to a program
/// running as administrator, so there the shortcut stays an ordinary key.
fn keyboard_moved_to(hwnd: HWND) {
    let pause = win::outranks_us(hwnd);
    if with_app(|app| app.launch_paused) != Some(pause) {
        unregister_hotkeys();
        register_hotkeys();
    }
}

// ------------------------------------------------------------------- updates

/// The version, and how the last check went.
pub(crate) fn version_line() -> String {
    let status = with_app(|app| app.update.status.clone()).unwrap_or_default();
    let version = updater::version();
    if status.is_empty() {
        format!("Slot {version}")
    } else {
        format!("Slot {version}. {status}")
    }
}

fn set_update_status(status: &str) {
    with_app(|app| app.update.status = status.into());
    settings_window::refresh_version();
}

/// The button in the command terminal.
pub(crate) fn check_for_updates() {
    with_app(|app| app.update.asked = true);
    set_update_status("Checking...");
    updater::check(main_window(), WM_UPDATE);
}

fn on_update(outcome: updater::Outcome) {
    let asked = with_app(|app| std::mem::take(&mut app.update.asked)).unwrap_or(false);
    match outcome {
        updater::Outcome::UpToDate => set_update_status("Up to date."),
        updater::Outcome::Failed(problem) => {
            set_update_status("Could not check.");
            // Being offline now and then is normal, so only mention it if asked.
            if asked {
                report(&format!("Could not update: {problem}."));
            }
        }
        updater::Outcome::Ready { version, file } => {
            with_app(|app| app.update.ready = Some(file));
            if settings_window::is_open() {
                set_update_status(&format!("{version} installs when you close this."));
            } else {
                install_update();
            }
        }
    }
}

/// Swaps in a downloaded version and restarts, if there is one.
pub(crate) fn install_update() {
    let Some(file) = with_app(|app| app.update.ready.take()).flatten() else { return };
    let started = updater::install(&file).and_then(|exe| {
        std::process::Command::new(exe)
            .arg("--updated")
            .spawn()
            .map_err(|e| format!("it would not start: {e}"))
    });
    match started {
        Ok(_) => quit(),
        Err(problem) => report(&format!("Could not update: {problem}.")),
    }
}

// ------------------------------------------------------------------ settings

pub(crate) fn save() {
    let result = with_app(|app| config::save(&app.path, &app.config));
    if let Some(Err(e)) = result {
        report(&format!("Could not save the settings: {e}"));
    }
}

/// Takes on settings that have already been validated. If a new shortcut is refused, the
/// old shortcuts stay.
pub(crate) fn apply(new: Config) -> Result<(), String> {
    let old = config();
    if new.hotkeys() != old.hotkeys() {
        unregister_hotkeys();
        with_app(|app| app.config = new.clone());
        if let Some(problem) = register_hotkeys().into_iter().next() {
            unregister_hotkeys();
            with_app(|app| app.config = old);
            register_hotkeys();
            return Err(problem);
        }
    } else {
        with_app(|app| app.config = new);
    }
    tray::rename(main_window(), active_name().as_deref());
    save();
    Ok(())
}

/// Call after applying settings without the layout that was at `index`.
pub(crate) fn layout_deleted(index: usize) {
    with_app(|app| {
        app.active = match app.active {
            Some(active) if active == index => None,
            Some(active) if active > index => Some(active - 1),
            active => active,
        };
    });
    tray::rename(main_window(), active_name().as_deref());
}

// ------------------------------------------------------------------- layouts

fn zones_for(config: &Config, layout: usize) -> Vec<Rect> {
    win::target_monitor(config.monitor.as_deref())
        .map(|monitor| zones::split(monitor.work_area, &config.layouts[layout].columns, config.gap))
        .unwrap_or_default()
}

fn is_ours(hwnd: HWND) -> bool {
    // SAFETY: takes no arguments.
    win::process_id(hwnd) == unsafe { GetCurrentProcessId() }
}

/// Every window a person would arrange, with its program, front to back.
fn open_windows() -> Vec<(HWND, Program)> {
    win::app_windows()
        .into_iter()
        .filter(|&hwnd| !is_ours(hwnd))
        .filter_map(|hwnd| win::program(hwnd).map(|program| (hwnd, program)))
        .collect()
}

/// Programs with a window open, once each.
pub(crate) fn open_programs() -> Vec<Program> {
    let mut found: Vec<Program> = open_windows().into_iter().map(|(_, program)| program).collect();
    found.sort_by_key(|program| program.exe.to_lowercase());
    found.dedup_by(|a, b| a.exe.eq_ignore_ascii_case(&b.exe));
    found
}

fn rule_for<'a>(rules: &'a [Rule], program: &Program) -> Option<&'a Rule> {
    rules.iter().find(|rule| rule.matches(&program.exe, &program.target))
}

/// Goes to the next layout without opening anything.
fn cycle() {
    let count = config().layouts.len();
    switch_to(active().map_or(0, |index| (index + 1) % count), false);
}

/// Arranges what is open and, if asked to, opens what is missing.
pub(crate) fn switch_to(index: usize, open: bool) {
    let config = config();
    let Some(layout) = config.layouts.get(index) else {
        report(&format!("There is no layout {}.", index + 1));
        return;
    };
    let after = zones_for(&config, index);
    if after.is_empty() {
        report("No monitor was found.");
        return;
    }
    let before = active().map(|previous| zones_for(&config, previous)).unwrap_or_default();
    let monitor = win::target_monitor(config.monitor.as_deref()).map(|m| m.device);
    with_app(|app| {
        app.active = Some(index);
        app.jobs.clear();
    });

    let windows = open_windows();
    for (hwnd, program) in &windows {
        match rule_for(&layout.programs, program) {
            Some(rule) if rule.when == When::Minimise => win::minimise(*hwnd),
            Some(rule) => add_job(*hwnd, 0, Task::Place(after[rule.section - 1])),
            None if win::monitor_with(*hwnd).map(|m| m.device) != monitor || win::is_full_screen(*hwnd) => {}
            None if layout.others == Others::Minimise => win::minimise(*hwnd),
            None if layout.others == Others::SortByKind => {
                match layout.section_for_kind(Kind::of(&program.exe)) {
                    Some(section) => add_job(*hwnd, 0, Task::Place(after[section - 1])),
                    None => win::minimise(*hwnd),
                }
            }
            None => {
                if let Some(target) = follow(*hwnd, &before, &after) {
                    add_job(*hwnd, 0, Task::Place(target));
                }
            }
        }
    }
    // Once now, and again after minimised windows have come back.
    add_job(null_mut(), 0, Task::Stack);
    add_job(null_mut(), 3 * RETRY_MS, Task::Stack);
    run_due_jobs();
    tray::rename(main_window(), Some(&layout.name));
    pill::flash();
    if !open {
        return;
    }

    let missing: Vec<usize> = layout
        .programs
        .iter()
        .enumerate()
        .filter(|(_, rule)| rule.when == When::Open)
        .filter(|(_, rule)| !windows.iter().any(|(_, p)| rule.matches(&p.exe, &p.target)))
        .map(|(i, _)| i)
        .collect();
    open_missing(&layout.programs, &missing);
}

fn open_missing(rules: &[Rule], missing: &[usize]) {
    let mut installed: Option<Vec<Installed>> = None;
    for &i in missing {
        let rule = &rules[i];
        add_job(null_mut(), AWAIT_MS, Task::Await(i));
        let time = now();
        let opening = with_app(|app| {
            let last = app.opened.insert(rule.name.clone(), time);
            last.is_some_and(|last| time - last < OPENING_MS)
        });
        if opening == Some(true) {
            continue;
        }
        if !rule.target.is_empty() && win::open(&rule.target).is_ok() {
            continue;
        }
        // Not known yet, or it has moved: look it up and remember it.
        let apps = installed.get_or_insert_with(catalogue::installed);
        let result = match catalogue::find(rule, apps) {
            Some(app) => win::open(&app.target).map(|()| remember(rule, app)),
            None => Err("it does not seem to be installed".into()),
        };
        if let Err(e) = result {
            with_app(|app| app.opened.remove(&rule.name));
            report(&format!("Could not open {}: {e}.", rule.name));
        }
    }
}

fn remember(rule: &Rule, found: &Installed) {
    with_app(|app| {
        for known in app.config.layouts.iter_mut().flat_map(|layout| &mut layout.programs) {
            if known.name == rule.name {
                known.target.clone_from(&found.target);
                if known.exe.is_empty() {
                    known.exe.clone_from(&found.exe);
                }
            }
        }
    });
    save();
    settings_window::targets_changed();
}

/// Moves open programs to match a layout that was just edited, without opening anything.
pub(crate) fn rearrange(index: usize) {
    if active() != Some(index) {
        return;
    }
    let config = config();
    let after = zones_for(&config, index);
    if after.is_empty() {
        return;
    }
    let layout = &config.layouts[index];
    with_app(|app| app.jobs.retain(|job| !matches!(job.task, Task::Place(_) | Task::Stack)));
    for (hwnd, program) in open_windows() {
        match rule_for(&layout.programs, &program) {
            Some(rule) if rule.when != When::Minimise => {
                add_job(hwnd, 0, Task::Place(after[rule.section - 1]));
            }
            None if layout.others == Others::SortByKind => {
                if let Some(section) = layout.section_for_kind(Kind::of(&program.exe)) {
                    add_job(hwnd, 0, Task::Place(after[section - 1]));
                }
            }
            _ => {}
        }
    }
    add_job(null_mut(), 0, Task::Stack);
    run_due_jobs();
}

/// Raises each listed program's windows, last rule first, so the first ends up in front.
fn stack() {
    let config = config();
    let Some(layout) = active().and_then(|index| config.layouts.get(index)) else { return };
    let windows = open_windows();
    for rule in layout.programs.iter().rev().filter(|rule| rule.when != When::Minimise) {
        // Back to front, to keep one program's own windows in order.
        for (hwnd, _) in windows.iter().rev().filter(|(_, p)| rule.matches(&p.exe, &p.target)) {
            win::raise(*hwnd);
        }
    }
    settings_window::stay_in_front();
}

/// Windows without a rule that sit exactly in an old section move to the matching new one.
/// Anything you placed by hand is left where it is.
fn follow(hwnd: HWND, before: &[Rect], after: &[Rect]) -> Option<Rect> {
    let frame = win::visible_frame(hwnd)?;
    before.iter().find(|zone| zone.is_close_to(&frame, 3))?;
    zones::nearest(after, frame.center_x()).map(|i| after[i])
}

fn move_active_window(step: isize) {
    let config = config();
    let zones = zones_for(&config, active().unwrap_or(0));
    // SAFETY: takes no arguments.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() || !win::is_app_window(hwnd) || is_ours(hwnd) {
        return;
    }
    let Some(frame) = win::visible_frame(hwnd) else { return };
    let Some(current) = zones::nearest(&zones, frame.center_x()) else { return };
    let next = current.saturating_add_signed(step).min(zones.len() - 1);
    with_app(|app| app.jobs.retain(|job| job.hwnd != hwnd));
    add_job(hwnd, 0, Task::Place(zones[next]));
    run_due_jobs();
}

// ---------------------------------------------------------- windows in motion

fn on_shell_event(event: u32, hwnd: HWND) {
    match event {
        HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => keyboard_moved_to(hwnd),
        HSHELL_WINDOWCREATED => add_job(hwnd, SETTLE_MS, Task::Inspect),
        HSHELL_WINDOWDESTROYED => {
            with_app(|app| {
                app.seen.remove(&(hwnd as usize));
                app.jobs.retain(|job| job.hwnd != hwnd);
            });
        }
        _ => {}
    }
}

fn now() -> u64 {
    // SAFETY: takes no arguments.
    unsafe { GetTickCount64() }
}

fn add_job(hwnd: HWND, delay: u64, task: Task) {
    with_app(|app| app.jobs.push(Job { hwnd, due: now() + delay, tries: 0, task }));
    schedule();
}

/// Sets the timer for the next job, or stops it when there are none.
fn schedule() {
    let hwnd = main_window();
    let next = with_app(|app| app.jobs.iter().map(|job| job.due).min()).flatten();
    // SAFETY: this program's own window and timer.
    unsafe {
        match next {
            Some(due) => {
                SetTimer(hwnd, JOB_TIMER, due.saturating_sub(now()).max(10) as u32, None);
            }
            None => {
                KillTimer(hwnd, JOB_TIMER);
            }
        }
    }
}

fn run_due_jobs() {
    let time = now();
    let due: Vec<Job> = with_app(|app| {
        let (due, later) = app.jobs.drain(..).partition(|job| job.due <= time);
        app.jobs = later;
        due
    })
    .unwrap_or_default();
    for job in due {
        match job.task {
            Task::Inspect => inspect(job),
            Task::Place(target) => place(job, target),
            Task::Await(rule) => await_window(job, rule),
            Task::Stack => stack(),
        }
    }
    schedule();
}

fn retry(job: Job, delay: u64) {
    let again = Job { due: now() + delay, tries: job.tries + 1, ..job };
    with_app(|app| app.jobs.push(again));
}

fn inspect(job: Job) {
    if !win::window_exists(job.hwnd) || is_ours(job.hwnd) {
        return;
    }
    if !win::is_app_window(job.hwnd) {
        // Store apps are hidden at first.
        if job.tries < MAX_TRIES {
            retry(job, RETRY_MS * u64::from(job.tries + 1));
        }
        return;
    }
    let is_new = with_app(|app| app.seen.insert(job.hwnd as usize)).unwrap_or(false);
    let Some(program) = win::program(job.hwnd).filter(|_| is_new) else { return };
    place_new(job.hwnd, &program);
}

/// Puts a window that has just opened in its section, if it has one.
fn place_new(hwnd: HWND, program: &Program) {
    let config = config();
    let Some(index) = active() else { return };
    let layout = &config.layouts[index];
    let section = match rule_for(&layout.programs, program) {
        Some(rule) if rule.when == When::Minimise => return,
        Some(rule) => rule.section,
        None if layout.others == Others::SortByKind => {
            // A window that opens is wanted, so one with no section is left where it is.
            let Some(section) = layout.section_for_kind(Kind::of(&program.exe)) else { return };
            section
        }
        None => return,
    };
    if let Some(&target) = zones_for(&config, index).get(section - 1) {
        add_job(hwnd, 0, Task::Place(target));
        add_job(hwnd, RECHECK_MS, Task::Place(target));
        add_job(null_mut(), 2 * RETRY_MS, Task::Stack);
    }
}

/// Programs that were hiding in the tray do not always announce their window.
fn await_window(job: Job, rule: usize) {
    let config = config();
    let layout = active().and_then(|index| config.layouts.get(index));
    let Some(rule) = layout.and_then(|layout| layout.programs.get(rule)) else { return };
    let mut found = false;
    for (hwnd, program) in open_windows() {
        if rule.matches(&program.exe, &program.target) {
            found = true;
            if with_app(|app| app.seen.insert(hwnd as usize)) == Some(true) {
                place_new(hwnd, &program);
            }
        }
    }
    if !found && job.tries < AWAIT_TRIES {
        retry(job, AWAIT_MS);
    }
}

fn place(job: Job, target: Rect) {
    let name = || win::program(job.hwnd).map_or_else(|| "A window".to_string(), |p| p.exe);
    match win::place(job.hwnd, target) {
        Placement::Done => {}
        Placement::Pending if job.tries < MAX_TRIES => {
            retry(job, RETRY_MS * u64::from(job.tries + 1));
        }
        Placement::Pending => report(&format!("{} would not take the size of its section.", name())),
        Placement::NotResponding => report(&format!("{} was skipped because it is not responding.", name())),
        Placement::AccessDenied => {
            report(&format!("{} runs as administrator, so it can only be moved if Slot does too.", name()))
        }
        Placement::Failed(code) => report(&format!("{} could not be moved: Windows error {code}.", name())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Option<usize>, ()> {
        parse_arguments(line.split_whitespace().map(String::from))
    }

    #[test]
    fn reads_the_command_line() {
        assert_eq!(parse(""), Ok(None));
        assert_eq!(parse("--switch 2"), Ok(Some(COMMAND_LAYOUT + 1)));
        assert_eq!(parse("--cycle"), Ok(Some(COMMAND_CYCLE)));
        assert_eq!(parse("--quit"), Ok(Some(COMMAND_QUIT)));
        for bad in ["--switch", "--switch 0", "--switch 9", "--switch x", "--pill 1", "--nope"] {
            assert_eq!(parse(bad), Err(()), "{bad}");
        }
    }
}
