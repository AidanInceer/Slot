//! Slot: open and arrange your programs with a hotkey and one letter.
//!
//! `zones`, `hotkey`, `kinds`, `config`, `scene`, `view` and `raster` are plain Rust and tested on any
//! platform. Everything else talks to Windows.

pub mod config;
pub mod hotkey;
pub mod kinds;
pub mod raster;
pub mod scene;
pub mod view;
pub mod zones;

#[cfg(windows)]
pub mod app;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod canvas;
#[cfg(windows)]
mod catalogue;
#[cfg(windows)]
mod chord;
#[cfg(windows)]
mod menu;
#[cfg(windows)]
mod pill;
#[cfg(windows)]
mod settings_window;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod updater;
#[cfg(windows)]
mod win;
