//! "Start with Windows", through the current user's Run key.

use std::io;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

use crate::win::{from_wide, wide};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "LayoutSwitcher";

fn command() -> io::Result<String> {
    Ok(format!("\"{}\"", std::env::current_exe()?.display()))
}

fn registered() -> Option<String> {
    let (key, name) = (wide(KEY), wide(NAME));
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
    registered().is_some()
}

pub fn set_enabled(enabled: bool) -> io::Result<()> {
    let (key, name) = (wide(KEY), wide(NAME));
    let result = if enabled {
        let value = wide(&command()?);
        // SAFETY: the size passed is the value's size in bytes, null included.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_SZ,
                value.as_ptr().cast(),
                size_of_val(value.as_slice()) as u32,
            )
        }
    } else {
        // SAFETY: both strings are null-terminated.
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) }
    };
    match result {
        ERROR_SUCCESS => Ok(()),
        ERROR_FILE_NOT_FOUND if !enabled => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

/// Points the entry at this copy of the program, in case the file was moved.
pub fn repair() -> io::Result<()> {
    match registered() {
        Some(current) if current != command()? => set_enabled(true),
        _ => Ok(()),
    }
}
