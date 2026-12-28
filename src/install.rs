//! Installs, updates and removes HazeShot for the current user. The exe is its own installer.
//!
//! Nothing here needs administrator rights and only files HazeShot created are ever deleted.

use crate::gdip::{self, Session};
use crate::win::{Object, com_call as call, wide};
use crate::{config, startup, text, view};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::GUID;

/// The entry in the list of installed apps.
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\HazeShot";
const FILE: &str = "HazeShot.exe";
const ACCEPT: i32 = 100;
const RUN_ONCE: i32 = 101;

fn folder_from(variable: &str, rest: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os(variable)?).join(rest)).filter(|p| p.is_absolute())
}

fn target() -> Option<PathBuf> {
    Some(folder_from("LOCALAPPDATA", r"Programs\HazeShot")?.join(FILE))
}

fn shortcut() -> Option<PathBuf> {
    folder_from("APPDATA", r"Microsoft\Windows\Start Menu\Programs\HazeShot.lnk")
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Whether this very process runs from the installed place.
pub fn is_installed() -> bool {
    matches!((std::env::current_exe(), target()), (Ok(me), Some(target)) if same_path(&me, &target))
}

/// What to do after [`offer`].
pub enum Next {
    /// Go on without installing.
    Run,
    Exit,
}

/// Offers to install or to update an installed copy.
pub fn offer() -> Next {
    let (Some(target), words) = (target(), text::get()) else { return Next::Run };
    let (title, detail, accept) = if target.exists() {
        (words.update_title, words.update_text, words.update)
    } else {
        (words.install_title, words.install_text, words.install)
    };
    match ask(title, detail, &[(ACCEPT, accept), (RUN_ONCE, words.run_once), (IDCANCEL, words.cancel)]) {
        ACCEPT => {
            if let Err(reason) = install(&target) {
                show_error(words.install_failed, &reason);
            }
            Next::Exit
        }
        RUN_ONCE => Next::Run,
        _ => Next::Exit,
    }
}

fn install(target: &Path) -> Result<(), String> {
    if !stop_running() {
        return Err(text::get().still_running.into());
    }
    copy_program(target).map_err(|e| format!("{}\n{e}", target.display()))?;
    // The program works without these two, so a failure here does not undo the installation.
    if let Some(link) = shortcut() {
        create_shortcut(target, &link);
    }
    register(target);
    start(target).map_err(|e| e.to_string())
}

/// Writes a new file first, so a failed update leaves the old version working.
fn copy_program(target: &Path) -> std::io::Result<()> {
    let folder = target.parent().ok_or(std::io::ErrorKind::NotFound)?;
    std::fs::create_dir_all(folder)?;
    let new = target.with_extension("new");
    let program = std::fs::read(std::env::current_exe()?)?;
    let written = std::fs::write(&new, program).and_then(|_| std::fs::rename(&new, target));
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

fn start(target: &Path) -> std::io::Result<()> {
    let mut command = std::process::Command::new(target);
    command.arg("--installed");
    // Otherwise the new process would keep the download folder in use.
    if let Some(home) = std::env::var_os("USERPROFILE") {
        command.current_dir(home);
    }
    command.spawn().map(|_| ())
}

fn register(target: &Path) {
    let path = target.display().to_string();
    let folder = target.parent().unwrap_or(target).display().to_string();
    let uninstall = format!("\"{path}\" --uninstall");
    for (name, value) in [
        ("DisplayName", text::APP),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("DisplayIcon", &path),
        ("InstallLocation", &folder),
        ("UninstallString", &uninstall),
    ] {
        startup::set_text(UNINSTALL, name, value);
    }
    let size = std::fs::metadata(target).map_or(0, |m| m.len().div_ceil(1024) as u32);
    for (name, value) in [("EstimatedSize", size), ("NoModify", 1), ("NoRepair", 1)] {
        startup::set_number(UNINSTALL, name, value);
    }
}

/// Asks, then removes the program, its settings and its registry entries. Screenshots stay.
pub fn uninstall() {
    let words = text::get();
    if ask(words.remove_title, words.remove_text, &[(ACCEPT, words.remove), (IDCANCEL, words.cancel)]) != ACCEPT {
        return;
    }
    if let Err(reason) = remove() {
        show_error(words.remove_failed, &reason);
    }
}

fn remove() -> Result<(), String> {
    if !stop_running() {
        return Err(text::get().still_running.into());
    }
    startup::set(false);
    if let Some(link) = shortcut() {
        let _ = std::fs::remove_file(link);
    }
    config::remove();
    if let Some(target) = target().filter(|t| t.exists()) {
        // A running program cannot delete itself, but it can be moved. Windows clears the
        // temporary folder later.
        let away = std::env::temp_dir().join(format!("HazeShot-removed-{}.exe", std::process::id()));
        std::fs::rename(&target, away).map_err(|e| format!("{}\n{e}", target.display()))?;
        // Leave the folder first. Only an empty one is deleted.
        let _ = std::env::set_current_dir(std::env::temp_dir());
        if let Some(folder) = target.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
    // Last, so a failure above can be tried again from the list of installed apps.
    startup::delete_key(UNINSTALL);
    Ok(())
}

/// Closes the running HazeShot and waits for it. True when none is left.
fn stop_running() -> bool {
    unsafe {
        let hwnd = FindWindowW(wide(crate::CLASS).as_ptr(), std::ptr::null());
        if hwnd.is_null() {
            return true;
        }
        let mut id = 0;
        GetWindowThreadProcessId(hwnd, &mut id);
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, id);
        if process.is_null() {
            return false;
        }
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        let ended = WaitForSingleObject(process, 5000) == WAIT_OBJECT_0;
        CloseHandle(process);
        ended
    }
}

/// Creates a shortcut file through the shell's own COM objects.
fn create_shortcut(target: &Path, link: &Path) -> bool {
    const SHELL_LINK_CLASS: GUID = GUID::from_u128(0x00021401_0000_0000_C000_000000000046);
    const SHELL_LINK: GUID = GUID::from_u128(0x000214F9_0000_0000_C000_000000000046);
    const PERSIST_FILE: GUID = GUID::from_u128(0x0000010B_0000_0000_C000_000000000046);
    // Positions follow the declaration order in shobjidl_core.h and objidl.h.
    const QUERY_INTERFACE: usize = 0;
    const RELEASE: usize = 2;
    const SET_PATH: usize = 20;
    const FILE_SAVE: usize = 6;
    if let Some(folder) = link.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let (target, link) = (wide(&target.to_string_lossy()), wide(&link.to_string_lossy()));
    unsafe {
        let com = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut saved = false;
        let mut shell: Object = null_mut();
        if CoCreateInstance(&SHELL_LINK_CLASS, null_mut(), CLSCTX_INPROC_SERVER, &SHELL_LINK, (&raw mut shell).cast()) >= 0 {
            let mut file: Object = null_mut();
            if call!(shell, SET_PATH, target.as_ptr() => *const u16) >= 0
                && call!(shell, QUERY_INTERFACE, &PERSIST_FILE => *const GUID, &mut file => *mut Object) >= 0
            {
                saved = call!(file, FILE_SAVE, link.as_ptr() => *const u16, 1 => i32) >= 0;
                call!(file, RELEASE);
            }
            call!(shell, RELEASE);
        }
        if com >= 0 {
            CoUninitialize();
        }
        saved
    }
}

/// Shows a question with our own button texts. Returns the id of the button (`IDCANCEL` when closed).
fn ask(title: &str, detail: &str, buttons: &[(i32, &str)]) -> i32 {
    let (app, title, detail) = (wide(text::APP), wide(title), wide(detail));
    let labels: Vec<Vec<u16>> = buttons.iter().map(|b| wide(b.1)).collect();
    let buttons: Vec<TASKDIALOG_BUTTON> = buttons
        .iter()
        .zip(&labels)
        .map(|(b, label)| TASKDIALOG_BUTTON { nButtonID: b.0, pszButtonText: label.as_ptr() })
        .collect();
    let mut chosen = IDCANCEL;
    unsafe {
        let icon = Session::start().map_or(null_mut(), |_gdip| {
            gdip::make_icon(GetSystemMetrics(SM_CXICON), view::draw_app_icon)
        });
        let dialog = TASKDIALOGCONFIG {
            cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_USE_HICON_MAIN,
            pszWindowTitle: app.as_ptr(),
            Anonymous1: TASKDIALOGCONFIG_0 { hMainIcon: icon },
            pszMainInstruction: title.as_ptr(),
            pszContent: detail.as_ptr(),
            cButtons: buttons.len() as u32,
            pButtons: buttons.as_ptr(),
            nDefaultButton: ACCEPT,
            ..Default::default()
        };
        if TaskDialogIndirect(&dialog, &mut chosen, null_mut(), null_mut()) < 0 {
            chosen = IDCANCEL;
        }
        if !icon.is_null() {
            DestroyIcon(icon);
        }
    }
    chosen
}

fn show_error(title: &str, reason: &str) {
    let text = wide(&format!("{title}\n\n{reason}"));
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), wide(text::APP).as_ptr(), MB_OK | MB_ICONWARNING) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_file_is_written_and_names_the_program() {
        let folder = std::env::temp_dir().join(format!("hazeshot-link-{}", std::process::id()));
        let link = folder.join("a").join("HazeShot.lnk");
        let me = std::env::current_exe().unwrap();
        assert!(create_shortcut(&me, &link));
        let data = std::fs::read(&link).unwrap();
        assert_eq!(&data[..4], &[0x4C, 0, 0, 0], "the signature of a shortcut");
        let name: Vec<u8> = me.file_name().unwrap().to_str().unwrap().encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(data.windows(name.len()).any(|w| w == name));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn paths_are_compared_like_windows_does() {
        assert!(same_path(Path::new(r"C:\Users\A\HazeShot.exe"), Path::new(r"c:\users\a\hazeshot.EXE")));
        assert!(!same_path(Path::new(r"C:\a.exe"), Path::new(r"D:\a.exe")));
        assert!(!is_installed(), "tests never run from the installed place");
    }
}
