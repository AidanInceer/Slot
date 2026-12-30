//! Drives the real program on a real desktop: `cargo test --test end_to_end -- --ignored`.
//!
//! Skipped by default because it opens and moves windows, and needs no other copy running.
//! Copies of this test, under other names, stand in for the programs being arranged.

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
fn main() {
    let own_name = std::env::current_exe().unwrap();
    if own_name.file_stem().unwrap().to_string_lossy().starts_with(windows::HELPER) {
        windows::be_a_program();
    } else if std::env::args().any(|a| a == "--ignored") {
        windows::arranges_programs();
        println!("end-to-end test passed");
    } else {
        println!("skipped: moves real windows, so run it with -- --ignored");
    }
}

#[cfg(windows)]
mod windows {

    use std::path::PathBuf;
    use std::process::{Child, Command};
    use std::ptr::{null, null_mut};
    use std::time::{Duration, Instant};

    use slot::config::{self, Config, Layout, Others, Rule};
    use slot::zones::{self, Rect};
    use windows_sys::Win32::Foundation::{FILETIME, HANDLE, HWND, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    use windows_sys::Win32::UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, RegisterHotKey, SendInput, SetFocus, INPUT, INPUT_KEYBOARD, KEYEVENTF_KEYUP,
        MOD_SHIFT, VK_LWIN, VK_MENU, VK_SHIFT, VK_SPACE,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetForegroundWindow,
        GetParent, GetWindow, GetWindowRect, GetWindowTextW, IsIconic, IsWindow, PeekMessageW, PostMessageW,
        RegisterClassW, SetForegroundWindow, ShowWindow, SystemParametersInfoW, TranslateMessage,
        GW_HWNDNEXT, MSG, PM_REMOVE, SPI_GETWORKAREA, SW_SHOWMAXIMIZED, SW_SHOWNORMAL, WM_CLOSE, WNDCLASSW,
        WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// Handles this thread's window messages until `done`, or fails after a while.
    fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for: {what}");
            pump();
        }
    }

    fn pump() {
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    fn pump_for(time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            pump();
        }
    }

    fn find(class: &str) -> HWND {
        unsafe { FindWindowW(wide(class).as_ptr(), null()) }
    }

    fn open_window(title: &str, show: i32) -> HWND {
        unsafe {
            let class = wide("SlotTestWindow");
            let instance = GetModuleHandleW(null());
            let mut definition: WNDCLASSW = std::mem::zeroed();
            definition.lpfnWndProc = Some(DefWindowProcW);
            definition.hInstance = instance;
            definition.lpszClassName = class.as_ptr();
            RegisterClassW(&definition);
            let title = wide(title);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                137,
                91,
                420,
                310,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            assert!(!hwnd.is_null());
            ShowWindow(hwnd, show);
            hwnd
        }
    }

    fn is_at(hwnd: HWND, zone: Rect) -> bool {
        let mut r = RECT::default();
        unsafe {
            DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut r).cast(), 16);
        }
        Rect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }.is_close_to(&zone, 2)
    }

    struct Running {
        child: Child,
        folder: PathBuf,
    }

    impl Running {
        fn start(config: &Config) -> Self {
            let folder = std::env::temp_dir().join(format!("slot-e2e-{}", std::process::id()));
            config::save(&folder.join("settings.json"), config).unwrap();
            let child = Command::new(env!("CARGO_BIN_EXE_Slot")).env("SLOT_DIR", &folder).spawn().unwrap();
            wait_until("the program to start", || !find("SlotMain").is_null());
            Running { child, folder }
        }

        fn command(&self, arguments: &[&str]) {
            let status = Command::new(env!("CARGO_BIN_EXE_Slot"))
                .args(arguments)
                .env("SLOT_DIR", &self.folder)
                .status()
                .unwrap();
            assert!(status.success(), "{arguments:?}");
        }

        fn cpu_ms(&self) -> u64 {
            use std::os::windows::io::AsRawHandle;
            let mut times = [FILETIME::default(); 4];
            let [created, exited, kernel, user] = &mut times;
            unsafe { GetProcessTimes(self.child.as_raw_handle() as HANDLE, created, exited, kernel, user) };
            let ticks = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
            (ticks(&times[2]) + ticks(&times[3])) / 10_000
        }

        fn committed_kb(&self) -> usize {
            use std::os::windows::io::AsRawHandle;
            unsafe {
                let mut memory: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
                let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                GetProcessMemoryInfo(self.child.as_raw_handle() as HANDLE, &mut memory, size);
                memory.PagefileUsage / 1024
            }
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    const BACKSLASH: u16 = 0xDC;

    /// Presses keys together, as a person would.
    fn press(keys: &[u16]) {
        let input = |key: u16, flags| unsafe {
            let mut input: INPUT = std::mem::zeroed();
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wVk = key;
            input.Anonymous.ki.wScan = MapVirtualKeyW(u32::from(key), 0) as u16;
            input.Anonymous.ki.dwFlags = flags;
            SendInput(1, &input, size_of::<INPUT>() as i32);
        };
        keys.iter().for_each(|&key| input(key, 0));
        keys.iter().rev().for_each(|&key| input(key, KEYEVENTF_KEYUP));
        pump_for(Duration::from_millis(100));
    }

    /// A text box with the keyboard in it.
    fn open_editor() -> HWND {
        let parent = open_window("Editor", SW_SHOWNORMAL);
        unsafe {
            let class = wide("EDIT");
            let style = WS_CHILD | WS_VISIBLE;
            let editor = CreateWindowExW(
                0,
                class.as_ptr(),
                null(),
                style,
                0,
                0,
                300,
                200,
                parent,
                null_mut(),
                null_mut(),
                null(),
            );
            // Windows gives the front window to whoever was last typed at.
            press(&[VK_MENU]);
            SetForegroundWindow(parent);
            SetFocus(editor);
            wait_until("the editor to have the keyboard", || GetForegroundWindow() == parent);
            editor
        }
    }

    fn text_of(control: HWND) -> String {
        let mut buffer = [0u16; 64];
        let length = unsafe { GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32) };
        String::from_utf16_lossy(&buffer[..length as usize])
    }

    fn window_titled(title: &str) -> Option<HWND> {
        let hwnd = unsafe { FindWindowW(wide("SlotTestWindow").as_ptr(), wide(title).as_ptr()) };
        (!hwnd.is_null()).then_some(hwnd)
    }

    fn is_minimised(title: &str) -> bool {
        window_titled(title).is_some_and(|hwnd| unsafe { IsIconic(hwnd) } != 0)
    }

    /// Whether `front` is above `back` on the desktop.
    fn is_in_front(front: &str, back: &str) -> bool {
        let (Some(front), Some(back)) = (window_titled(front), window_titled(back)) else { return false };
        let mut below = front;
        while !below.is_null() {
            below = unsafe { GetWindow(below, GW_HWNDNEXT) };
            if below == back {
                return true;
            }
        }
        false
    }

    pub const HELPER: &str = "helper-";

    /// A stand-in program: one window, titled with its own file name.
    pub fn be_a_program() {
        let name = std::env::current_exe().unwrap().file_stem().unwrap().to_string_lossy().into_owned();
        let hwnd = open_window(&name, SW_SHOWNORMAL);
        while unsafe { IsWindow(hwnd) } != 0 {
            pump();
        }
    }

    pub fn arranges_programs() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let programs = std::env::temp_dir().join(format!("slot-programs-{}", std::process::id()));
        std::fs::create_dir_all(&programs).unwrap();
        let path = |name: &str| programs.join(format!("{HELPER}{name}.exe"));
        let title = |name: &str| format!("{HELPER}{name}");
        for name in ["left", "left2", "middle", "right", "other"] {
            std::fs::copy(std::env::current_exe().unwrap(), path(name)).unwrap();
        }
        let rule = |name: &str, section| Rule {
            target: path(name).display().to_string(),
            ..Rule::new(name, &format!("{HELPER}{name}.exe"), section)
        };
        let config = Config {
            layouts: vec![
                Layout::new(
                    "Focus",
                    'Z',
                    &[25.0, 50.0, 25.0],
                    Others::Minimise,
                    vec![rule("left", 1), rule("left2", 1), rule("middle", 2), rule("right", 3)],
                ),
                Layout::new(
                    "Dual",
                    'X',
                    &[50.0, 50.0],
                    Others::Minimise,
                    vec![rule("left", 1), rule("middle", 2)],
                ),
            ],
            ..Config::default()
        };
        config.validate().unwrap();

        let mut work = RECT::default();
        unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0) };
        let area = Rect { x: work.left, y: work.top, w: work.right - work.left, h: work.bottom - work.top };
        let zone = |layout: usize, section: usize| {
            zones::split(area, &config.layouts[layout].columns, config.gap)[section - 1]
        };
        let placed =
            |name: &str, zone: Rect| window_titled(&title(name)).is_some_and(|hwnd| is_at(hwnd, zone));

        // One of Focus's programs is already open, and so is one that is not in any layout.
        let mut open =
            vec![Command::new(path("middle")).spawn().unwrap(), Command::new(path("other")).spawn().unwrap()];
        wait_until("the first programs", || {
            window_titled(&title("middle")).is_some() && window_titled(&title("other")).is_some()
        });
        let mut app = Running::start(&config);
        pump_for(Duration::from_millis(800));
        assert!(!placed("middle", zone(0, 2)), "starting up must not move windows");
        println!("Win+\\ arranges what is open and opens nothing");
        press(&[VK_LWIN, BACKSLASH]);
        wait_until("the open program to move", || placed("middle", zone(0, 2)));
        wait_until("the other program to be minimised", || is_minimised(&title("other")));
        pump_for(Duration::from_secs(2));
        assert!(window_titled(&title("left")).is_none(), "cycling must not open programs");

        println!("Shift+\\ still types when no letter follows");
        let editor = open_editor();
        press(&[VK_SHIFT, BACKSLASH]);
        press(&[VK_SPACE]);
        wait_until("the character and the space", || text_of(editor) == "| ");
        press(&[VK_SHIFT, BACKSLASH]);
        wait_until("the character after a pause", || text_of(editor) == "| |");

        println!("Shift+\\, then Z");
        press(&[VK_SHIFT, BACKSLASH]);
        press(&[u16::from(b'Z')]);
        wait_until("the open program to move", || placed("middle", zone(0, 2)));
        wait_until("the missing programs to open in place", || {
            placed("left", zone(0, 1)) && placed("left2", zone(0, 1)) && placed("right", zone(0, 3))
        });
        wait_until("the other program to be minimised", || is_minimised(&title("other")));
        wait_until("the first program in the list to be in front", || {
            is_in_front(&title("left"), &title("left2"))
        });
        assert_eq!(text_of(editor), "| |", "choosing a layout must not type anything");
        unsafe { DestroyWindow(GetParent(editor)) };
        wait_until("the pill to go away again", || find("SlotPill").is_null());

        println!("second layout");
        app.command(&["--switch", "2"]);
        wait_until("both programs to move", || placed("left", zone(1, 1)) && placed("middle", zone(1, 2)));
        wait_until("the rest to be minimised", || {
            is_minimised(&title("left2")) && is_minimised(&title("right"))
        });

        println!("back again, with one closed and one maximised");
        unsafe {
            PostMessageW(window_titled(&title("right")).unwrap(), WM_CLOSE, 0, 0);
            ShowWindow(window_titled(&title("left")).unwrap(), SW_SHOWMAXIMIZED);
        }
        wait_until("the program to close", || window_titled(&title("right")).is_none());
        pump_for(Duration::from_secs(1));
        app.command(&["--switch", "1"]);
        wait_until("the minimised and maximised programs to return", || {
            placed("left", zone(0, 1)) && placed("left2", zone(0, 1)) && placed("middle", zone(0, 2))
        });
        wait_until("the first program to be in front again", || is_in_front(&title("left"), &title("left2")));

        // A program that opens by itself later goes to its section too.
        if window_titled(&title("right")).is_none() {
            pump_for(Duration::from_secs(1));
            open.push(Command::new(path("right")).spawn().unwrap());
        }
        wait_until("the reopened program", || placed("right", zone(0, 3)));

        // Idle means idle: no timers, no polling.
        pump_for(Duration::from_secs(35));
        let before = app.cpu_ms();
        pump_for(Duration::from_secs(5));
        let used = app.cpu_ms() - before;
        println!("idle for 5 s: {used} ms of CPU, {} KB of memory", app.committed_kb());
        assert!(used <= 20, "used {used} ms of CPU while idle");

        app.command(&["--settings"]);
        wait_until("the settings window", || !find("SlotTerminal").is_null());
        pump_for(Duration::from_millis(500));
        let mut r = RECT::default();
        unsafe { GetWindowRect(find("SlotTerminal"), &mut r) };
        let (across, down) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        let (middle_x, middle_y) = (area.center_x(), area.y + area.h / 2);
        assert!(
            (across - middle_x).abs() < 10 && (down - middle_y).abs() < 10,
            "it should open in the middle"
        );
        println!("with the command terminal open: {} KB of memory", app.committed_kb());

        app.command(&["--quit"]);
        wait_until("the program to exit", || app.child.try_wait().unwrap().is_some());
        assert_eq!(app.child.wait().unwrap().code(), Some(0));
        assert!(!app.folder.join("crash.log").exists());
        assert_eq!(config::load(&app.folder.join("settings.json")).config, config);

        println!("Shift+\\ when another program already has it, then X");
        assert_ne!(unsafe { RegisterHotKey(null_mut(), 1, MOD_SHIFT, u32::from(BACKSLASH)) }, 0);
        let mut second = Running::start(&config);
        pump_for(Duration::from_millis(800));
        press(&[VK_SHIFT, BACKSLASH]);
        press(&[u16::from(b'X')]);
        wait_until("both programs to move", || placed("left", zone(1, 1)) && placed("middle", zone(1, 2)));
        second.command(&["--quit"]);
        wait_until("the program to exit again", || second.child.try_wait().unwrap().is_some());

        for name in ["left", "left2", "middle", "right", "other"] {
            if let Some(hwnd) = window_titled(&title(name)) {
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
            }
        }
        pump_for(Duration::from_millis(500));
        for child in &mut open {
            let _ = child.kill();
        }
        let _ = std::fs::remove_dir_all(&programs);
    }
}
