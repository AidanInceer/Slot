#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    std::process::exit(layout_switcher::app::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Layout Switcher only runs on Windows.");
    std::process::exit(1);
}
