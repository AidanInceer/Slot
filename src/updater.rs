//! Keeps the program up to date from its GitHub releases.
//!
//! A release is downloaded over HTTPS and compared with the SHA-256 that GitHub publishes for
//! it. The running .exe is renamed rather than overwritten, because Windows allows that, and
//! stays beside the new one as `Slot.old.exe` in case the new version misbehaves.

use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use serde::Deserialize;
use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpCrackUrl, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    URL_COMPONENTS, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_STATUS_CODE,
};
use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::win::wide;

const LATEST: &str = "https://api.github.com/repos/AidanInceer/Slot/releases/latest";
const FILE: &str = "Slot.exe";
const LARGEST: usize = 50 * 1024 * 1024;

/// Set by the release build. Without it this is a development build, which never updates.
const RELEASE: Option<&str> = option_env!("SLOT_VERSION");

pub fn version() -> String {
    RELEASE.map_or_else(|| concat!(env!("CARGO_PKG_VERSION"), " (development)").into(), String::from)
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    UpToDate,
    Ready { version: String, file: PathBuf },
    Failed(String),
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

/// Looks for a newer release on another thread, then posts `message` to `hwnd` with a pointer
/// for `receive`.
pub fn check(hwnd: HWND, message: u32) {
    let hwnd = hwnd as usize;
    std::thread::spawn(move || {
        let outcome = Box::into_raw(Box::new(look()));
        // SAFETY: the main window takes the box back in `receive`. If posting fails it is freed here.
        unsafe {
            if PostMessageW(hwnd as HWND, message, 0, outcome as isize) == 0 {
                drop(Box::from_raw(outcome));
            }
        }
    });
}

/// # Safety
/// `pointer` must come from a message posted by `check`, and be used only once.
pub unsafe fn receive(pointer: isize) -> Outcome {
    // SAFETY: promised by the caller.
    *unsafe { Box::from_raw(pointer as *mut Outcome) }
}

fn look() -> Outcome {
    let Some(current) = RELEASE else { return Outcome::UpToDate };
    match find_newer(current) {
        Ok(Some((version, file))) => Outcome::Ready { version, file },
        Ok(None) => Outcome::UpToDate,
        Err(e) => Outcome::Failed(e),
    }
}

fn find_newer(current: &str) -> Result<Option<(String, PathBuf)>, String> {
    let release: Release =
        serde_json::from_slice(&get(LATEST)?).map_err(|e| format!("GitHub's answer made no sense: {e}"))?;
    let latest = release.tag_name.trim_start_matches('v');
    if !is_newer(latest, current) {
        return Ok(None);
    }
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == FILE)
        .ok_or_else(|| format!("version {latest} has no {FILE}"))?;
    let expected = asset
        .digest
        .as_deref()
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .ok_or_else(|| format!("version {latest} has no checksum"))?;
    let bytes = get(&asset.browser_download_url)?;
    if !sha256(&bytes)?.eq_ignore_ascii_case(expected) {
        return Err(format!("version {latest} did not match its checksum, so it was thrown away"));
    }
    let file = beside(&current_exe()?, "new");
    fs::write(&file, bytes).map_err(|e| format!("the new version could not be saved: {e}"))?;
    Ok(Some((latest.to_string(), file)))
}

/// Puts a downloaded version in place of this one. Returns the path to start.
pub fn install(file: &Path) -> Result<PathBuf, String> {
    let current = current_exe()?;
    let old = beside(&current, "old");
    let _ = fs::remove_file(&old);
    fs::rename(&current, &old).map_err(|e| format!("this version could not be moved aside: {e}"))?;
    if let Err(e) = fs::rename(file, &current) {
        // Put things back as they were.
        let _ = fs::rename(&old, &current);
        return Err(format!("the new version could not be put in place: {e}"));
    }
    Ok(current)
}

fn current_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("this program could not find itself: {e}"))
}

/// `Slot.exe` with "new" gives `Slot.new.exe`.
fn beside(exe: &Path, word: &str) -> PathBuf {
    exe.with_extension(format!("{word}.exe"))
}

fn is_newer(candidate: &str, current: &str) -> bool {
    let parts = |text: &str| -> Option<Vec<u32>> { text.split('.').map(|part| part.parse().ok()).collect() };
    matches!((parts(candidate), parts(current)), (Some(a), Some(b)) if a > b)
}

fn sha256(bytes: &[u8]) -> Result<String, String> {
    let mut digest = [0u8; 32];
    let length = u32::try_from(bytes.len()).map_err(|_| "the file is too large".to_string())?;
    // SAFETY: each length matches its buffer.
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            length,
            digest.as_mut_ptr(),
            digest.len() as u32,
        )
    };
    if status != 0 {
        return Err(format!("the checksum could not be worked out: {status:#x}"));
    }
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() {
            Err(network_error())
        } else {
            Ok(Handle(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and owned here.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn network_error() -> String {
    // SAFETY: reads this thread's error code.
    format!("GitHub could not be reached (Windows error {})", unsafe { GetLastError() })
}

/// Fetches a page over HTTPS, following redirects.
fn get(url: &str) -> Result<Vec<u8>, String> {
    let url = wide(url);
    let agent = wide("Slot");
    let accept = wide("Accept: application/vnd.github+json, application/octet-stream\r\n");
    // SAFETY: every string is null-terminated and outlives its use, sizes match their buffers,
    // and each handle is checked before the next step.
    unsafe {
        let mut parts: URL_COMPONENTS = std::mem::zeroed();
        let (mut host, mut path) = ([0u16; 256], [0u16; 2048]);
        parts.dwStructSize = size_of::<URL_COMPONENTS>() as u32;
        parts.lpszHostName = host.as_mut_ptr();
        parts.dwHostNameLength = host.len() as u32;
        parts.lpszUrlPath = path.as_mut_ptr();
        parts.dwUrlPathLength = path.len() as u32;
        if WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts) == 0 {
            return Err(network_error());
        }
        let session =
            Handle::new(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0))?;
        let verb = wide("GET");
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            verb.as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        if WinHttpSendRequest(request.0, accept.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(network_error());
        }
        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(request.0, what, null(), (&raw mut status).cast(), &mut size, null_mut());
        if status != 200 {
            return Err(format!("GitHub answered with status {status}"));
        }
        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let mut read = 0;
            if WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read) == 0 {
                return Err(network_error());
            }
            if read == 0 {
                return Ok(body);
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > LARGEST {
                return Err("the download was far too large".into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_as_numbers() {
        assert!(is_newer("0.2.10", "0.2.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        for (a, b) in [("0.2.9", "0.2.9"), ("0.2.9", "0.2.10"), ("nonsense", "0.1.0"), ("", "0.1.0")] {
            assert!(!is_newer(a, b), "{a} is not newer than {b}");
        }
    }

    #[test]
    fn hashes_correctly() {
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert_eq!(sha256(b"").unwrap(), empty);
    }

    #[test]
    fn names_files_beside_the_program() {
        assert_eq!(beside(Path::new("a/Slot.exe"), "old"), Path::new("a/Slot.old.exe"));
    }

    #[test]
    #[ignore = "goes online"]
    fn downloads_through_redirects() {
        let page = get("https://github.com/AidanInceer/Slot/raw/main/LICENSE").unwrap();
        assert!(String::from_utf8_lossy(&page).starts_with("MIT License"));
        assert!(get("https://github.com/AidanInceer/Slot/raw/main/no-such-file").is_err());
    }
}
