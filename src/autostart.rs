//! "Start with Windows", through the current user's Run key.

use std::io;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

use crate::win::{from_wide, wide};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "Slot";
/// What the program used to be called.
const OLD_NAME: &str = "LayoutSwitcher";

fn command() -> io::Result<String> {
    Ok(format!("\"{}\"", std::env::current_exe()?.display()))
}

fn registered(name: &str) -> Option<String> {
    let (key, name) = (wide(KEY), wide(name));
    let mut buffer = [0u16; 2048];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: `bytes` holds the buffer's size, and both strings are null-terminated.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    (result == ERROR_SUCCESS).then(|| from_wide(&buffer))
}

pub fn is_enabled() -> bool {
    registered(NAME).is_some()
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    if !enabled {
        return remove(NAME);
    }
    let (key, name) = (wide(KEY), wide(NAME));
    let value = wide(&command()?);
    // SAFETY: the size passed is the value's size in bytes, null included.
    let result = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            REG_SZ,
            value.as_ptr().cast(),
            size_of_val(value.as_slice()) as u32,
        )
    };
    match result {
        ERROR_SUCCESS => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn remove(name: &str) -> io::Result<()> {
    let (key, name) = (wide(KEY), wide(name));
    // SAFETY: both strings are null-terminated.
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// Points the entry at this copy of the program, in case the file was moved or renamed.
pub fn repair() -> io::Result<()> {
    if registered(OLD_NAME).is_some() {
        set_enabled(true)?;
        remove(OLD_NAME)?;
    }
    match registered(NAME) {
        Some(current) if current != command()? => set_enabled(true),
        _ => Ok(()),
    }
}
