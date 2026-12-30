#![windows_subsystem = "windows"]

#[cfg(windows)]
fn main() {
    std::process::exit(slot::app::run());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Slot only runs on Windows.");
    std::process::exit(1);
}
