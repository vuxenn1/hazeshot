//! The few registry values HazeShot reads or writes, all for the current user.

use crate::win::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Task Manager records which startup entries the user turned off.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const NAME: &str = "HazeShot";

fn command() -> Option<String> {
    Some(format!("\"{}\"", std::env::current_exe().ok()?.display()))
}

fn read(name: &str) -> Option<String> {
    let mut data = [0u16; 1024];
    let mut size = size_of_val(&data) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, wide(RUN).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, null_mut(),
            data.as_mut_ptr().cast(), &mut size,
        )
    };
    let len = data.iter().position(|c| *c == 0)?;
    (status == 0).then(|| String::from_utf16_lossy(&data[..len]))
}

fn write(name: &str, value: Option<&str>) -> bool {
    match value {
        Some(value) => set_text(RUN, name, value),
        None => delete(RUN, name),
    }
}

pub fn set_text(key: &str, name: &str, value: &str) -> bool {
    let (key, name, value) = (wide(key), wide(name), wide(value));
    let size = value.len() as u32 * 2;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), size) == 0 }
}

pub fn set_number(key: &str, name: &str, value: u32) -> bool {
    let (key, name) = (wide(key), wide(name));
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_DWORD, (&raw const value).cast(), 4) == 0 }
}

/// Deletes a key of our own with everything in it.
pub fn delete_key(key: &str) {
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, wide(key).as_ptr()) };
}

/// Removes a value. One that was never there counts as removed.
fn delete(key: &str, name: &str) -> bool {
    let status = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr()) };
    matches!(status, ERROR_SUCCESS | ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
}

/// Whether the user turned the entry off in Task Manager or the Windows settings.
fn blocked() -> bool {
    let (mut data, mut size) = ([0u8; 64], 64);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, wide(APPROVED).as_ptr(), wide(NAME).as_ptr(), RRF_RT_REG_BINARY, null_mut(),
            data.as_mut_ptr().cast(), &mut size,
        )
    };
    // An odd first byte means off.
    status == ERROR_SUCCESS && data[0] & 1 == 1
}

/// Whether an entry for this very file exists. One for a moved or old copy does not count.
fn registered() -> bool {
    command().is_some_and(|c| read(NAME).is_some_and(|r| r.eq_ignore_ascii_case(&c)))
}

/// Whether HazeShot will start with Windows.
pub fn enabled() -> bool {
    registered() && !blocked()
}

/// Returns false when Windows refused the change.
pub fn set(on: bool) -> bool {
    if !on {
        return write(NAME, None) && delete(APPROVED, NAME);
    }
    command().is_some_and(|c| write(NAME, Some(&c))) && delete(APPROVED, NAME)
}

/// Adds or repairs the entry when the installed app starts. An entry turned off in Task Manager stays off.
pub fn ensure() {
    if !registered() {
        // Not fatal: the settings window shows the real state.
        command().map(|c| write(NAME, Some(&c)));
    }
}

/// The app mode in the Windows color settings. Light when Windows does not say.
pub fn windows_is_dark() -> bool {
    let (mut light, mut size) = (1u32, 4);
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, wide(PERSONALIZE).as_ptr(), wide("AppsUseLightTheme").as_ptr(), RRF_RT_REG_DWORD,
            null_mut(), (&raw mut light).cast(), &mut size,
        );
    }
    light == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_entry_round_trip() {
        // A name of its own, so a real entry is never touched.
        let name = format!("HazeShotTest{}", std::process::id());
        assert_eq!(read(&name), None);
        assert!(write(&name, Some("\"C:\\some folder\\\u{0131}.exe\"")));
        assert_eq!(read(&name).as_deref(), Some("\"C:\\some folder\\\u{0131}.exe\""));
        assert!(write(&name, None));
        assert_eq!(read(&name), None);
        assert!(write(&name, None), "removing twice is fine");
    }
}
