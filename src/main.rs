//! HazeShot: a small screenshot tool that never touches the network.

#![windows_subsystem = "windows"]

mod backdrop;
mod capture;
mod conceal;
mod config;
mod drawing;
mod gdip;
mod geometry;
mod install;
mod layout;
mod output;
mod overlay;
mod settings;
mod startup;
mod text;
mod theme;
mod view;
mod win;

use config::Hotkey;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::null_mut;
use win::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "HazeShotTray";
const MSG_TRAY: u32 = WM_APP + 1;
const MSG_CAPTURE: u32 = WM_APP + 2;
const MSG_SETTINGS: u32 = WM_APP + 3;
const TRAY_ID: u32 = 1;
const HOTKEY_CAPTURE: i32 = 1;
const HOTKEY_INSTANT: i32 = 2;
const RETRY_TIMER: usize = 1;
const ICON_TIMER: usize = 2;
const MENU_CAPTURE: usize = 1;
const MENU_EXIT: usize = 2;
const MENU_SETTINGS: usize = 3;

thread_local! {
    static ICON: Cell<HICON> = const { Cell::new(null_mut()) };
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    /// File shown when the user clicks the last notification.
    static LAST_SAVED: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// Which hotkeys we hold: capture, instant.
    static HELD: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn main() {
    let has = |name: &str| std::env::args().any(|a| a == name);
    let capture_now = has("--capture");
    config::load();
    if has("--uninstall") {
        return install::uninstall();
    }
    let installed = install::is_installed();
    // `--portable` runs any copy without asking.
    if !installed && !has("--portable") && matches!(install::offer(), install::Next::Exit) {
        return;
    }
    unsafe {
        // Kept outside the call: freeing it in between could change the last error.
        let mutex_name = wide("HazeShotSingleInstance");
        let _mutex = CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let running = FindWindowW(wide(CLASS).as_ptr(), std::ptr::null());
            if !running.is_null() {
                AllowSetForegroundWindow(ASFW_ANY);
                // Starting HazeShot again opens its settings, so it can be reached without the tray icon.
                PostMessageW(running, if capture_now { MSG_CAPTURE } else { MSG_SETTINGS }, 0, 0);
            }
            return;
        }

        // A copy that is not installed may be deleted at any time, so it never adds itself.
        if installed && config::get().autostart {
            startup::ensure();
        }
        overlay::register_class();
        settings::register_class();
        let name = wide(CLASS);
        let instance = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&class);
        // A hidden normal window: message-only windows miss the TaskbarCreated broadcast.
        let hwnd = CreateWindowExW(
            0, name.as_ptr(), name.as_ptr(), WS_POPUP, 0, 0, 0, 0, null_mut(), null_mut(), instance, std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        WINDOW.set(hwnd);
        if let Some(_gdip) = gdip::Session::start() {
            ICON.set(gdip::make_icon(GetSystemMetrics(SM_CXSMICON), view::draw_app_icon));
        }
        TASKBAR_CREATED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        add_tray_icon(hwnd);
        if let Some(busy) = resume_hotkeys() {
            notify(hwnd, &text::get().hotkey_busy.replace("{key}", &busy.name()), text::get().hotkey_busy_text);
        } else if has("--installed") {
            let key = config::get().capture.name();
            notify(hwnd, text::get().installed, &text::get().hotkey_ready_text.replace("{key}", &key));
        }
        if capture_now {
            PostMessageW(hwnd, MSG_CAPTURE, 0, 0);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DestroyIcon(ICON.get());
    }
}

/// Registers the hotkeys we do not hold yet. Returns the first one another app holds.
fn register_hotkeys(hwnd: HWND) -> Option<Hotkey> {
    let config = config::get();
    let wanted = [(HOTKEY_CAPTURE, Some(config.capture)), (HOTKEY_INSTANT, config.instant)];
    let mut held = HELD.get();
    let mut busy = None;
    for ((id, hotkey), held) in wanted.into_iter().zip(&mut held) {
        if let (Some(h), false) = (hotkey, *held) {
            *held = unsafe { RegisterHotKey(hwnd, id, h.modifiers | MOD_NOREPEAT, h.key) } != 0;
            if !*held {
                busy = busy.or(Some(h));
            }
        }
    }
    HELD.set(held);
    busy
}

/// Releases the hotkeys while the user chooses new ones.
pub fn pause_hotkeys() {
    let hwnd = WINDOW.get();
    unsafe {
        KillTimer(hwnd, RETRY_TIMER);
        UnregisterHotKey(hwnd, HOTKEY_CAPTURE);
        UnregisterHotKey(hwnd, HOTKEY_INSTANT);
    }
    HELD.set([false; 2]);
}

/// Registers the hotkeys. If another app holds one, returns it and keeps trying.
pub fn resume_hotkeys() -> Option<Hotkey> {
    let busy = register_hotkeys(WINDOW.get());
    if busy.is_some() {
        unsafe { SetTimer(WINDOW.get(), RETRY_TIMER, 3000, None) };
    }
    busy
}

/// Call while the hotkeys are paused.
pub fn hotkey_is_free(h: Hotkey) -> bool {
    let hwnd = WINDOW.get();
    unsafe {
        let free = RegisterHotKey(hwnd, HOTKEY_CAPTURE, h.modifiers | MOD_NOREPEAT, h.key) != 0;
        UnregisterHotKey(hwnd, HOTKEY_CAPTURE);
        free
    }
}

/// Something finished successfully.
pub enum Done {
    Copied,
    Saved(PathBuf),
}

/// Tells the user about it, unless notifications are off.
pub fn report(done: Done) {
    if !config::get().notifications {
        return;
    }
    let words = text::get();
    match done {
        Done::Copied => {
            notify(WINDOW.get(), words.copied, words.copied_text);
        }
        Done::Saved(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            notify(WINDOW.get(), words.saved, &words.saved_text.replace("{file}", &name));
            LAST_SAVED.set(Some(path));
        }
    }
}

fn show_last_saved() {
    let Some(path) = LAST_SAVED.take() else { return };
    let mut folder = [0u16; 260];
    let len = unsafe { GetWindowsDirectoryW(folder.as_mut_ptr(), folder.len() as u32) } as usize;
    // The full path, so a program named explorer.exe elsewhere can never run instead.
    let explorer = wide(&format!("{}\\explorer.exe", String::from_utf16_lossy(&folder[..len.min(folder.len())])));
    let arguments = wide(&format!("/select,\"{}\"", path.display()));
    unsafe {
        ShellExecuteW(null_mut(), std::ptr::null(), explorer.as_ptr(), arguments.as_ptr(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

/// Opens a web page in the default browser. Pumps messages, so hold no borrows while calling it.
pub fn open_page(address: &str) -> bool {
    unsafe {
        let com = CoInitializeEx(std::ptr::null(), (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32);
        let (verb, address) = (wide("open"), wide(address));
        let result =
            ShellExecuteW(null_mut(), verb.as_ptr(), address.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
        if com >= 0 {
            CoUninitialize();
        }
        result as isize > 32 // Smaller values are error codes.
    }
}

/// Saves every monitor at once, without the overlay.
fn save_instantly(hwnd: HWND) {
    if overlay::is_open() {
        return; // It would photograph our own overlay.
    }
    let config = config::get();
    let path = output::next_path(&config.save_folder(), config.format);
    let result = (|| {
        let _gdip = gdip::Session::start().ok_or(text::get().capture_denied)?;
        let (_, picture) = capture::grab().ok_or(text::get().capture_denied)?;
        let all = geometry::Rect::new(0, 0, picture.width, picture.height);
        let image = output::crop(&picture, &all).ok_or(text::get().no_memory)?;
        output::save_image(&image, &path, config.format)
    })();
    match result {
        Ok(()) => report(Done::Saved(path)),
        Err(reason) => notify(hwnd, text::get().capture_failed, &reason),
    }
}

fn copy_text(target: &mut [u16], text: &str) {
    let last = target.len() - 1;
    for (t, c) in target[..last].iter_mut().zip(text.encode_utf16()) {
        *t = c;
    }
}

fn tray_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: TRAY_ID, ..Default::default() }
}

fn add_tray_icon(hwnd: HWND) {
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = MSG_TRAY;
    data.hIcon = ICON.get();
    copy_text(&mut data.szTip, &tray_tip());
    unsafe {
        // The taskbar can be too busy right after signing in, so try again until it answers.
        if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
            KillTimer(hwnd, ICON_TIMER);
        } else {
            SetTimer(hwnd, ICON_TIMER, 2000, None);
        }
    }
}

/// The tip names the hotkey, in the current language.
pub fn update_tray_tip() {
    let mut data = tray_data(WINDOW.get());
    data.uFlags = NIF_TIP;
    copy_text(&mut data.szTip, &tray_tip());
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

fn tray_tip() -> String {
    text::get().tray_tip.replace("{key}", &config::get().capture.name())
}

fn notify(hwnd: HWND, title: &str, text: &str) {
    // Clicking this message must not open the folder of an earlier one.
    LAST_SAVED.set(None);
    let mut data = tray_data(hwnd);
    data.uFlags = NIF_INFO;
    copy_text(&mut data.szInfoTitle, title);
    copy_text(&mut data.szInfo, text);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
}

fn take_screenshot(hwnd: HWND) {
    if let Err(reason) = overlay::open() {
        notify(hwnd, text::get().capture_failed, reason);
    }
}

fn show_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, MENU_CAPTURE, wide(&format!("{}\t{}", text::get().menu_capture, config::get().capture.name())).as_ptr());
        AppendMenuW(menu, MF_STRING, MENU_SETTINGS, wide(text::get().menu_settings).as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, MENU_EXIT, wide(text::get().menu_exit).as_ptr());
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        // Needed so the menu closes when the user clicks elsewhere.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        match chosen as usize {
            MENU_CAPTURE => {
                PostMessageW(hwnd, MSG_CAPTURE, 0, 0);
            }
            MENU_SETTINGS => {
                PostMessageW(hwnd, MSG_SETTINGS, 0, 0);
            }
            MENU_EXIT => {
                DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_HOTKEY if w == HOTKEY_INSTANT as usize => save_instantly(hwnd),
        WM_HOTKEY | MSG_CAPTURE => take_screenshot(hwnd),
        MSG_SETTINGS => settings::open(ICON.get()),
        MSG_TRAY => match l as u32 {
            WM_LBUTTONUP => take_screenshot(hwnd),
            WM_RBUTTONUP => show_menu(hwnd),
            NIN_BALLOONUSERCLICK => show_last_saved(),
            _ => {}
        },
        WM_TIMER if w == ICON_TIMER => add_tray_icon(hwnd),
        WM_TIMER if w == RETRY_TIMER => {
            let had_capture = HELD.get()[0];
            if register_hotkeys(hwnd).is_none() {
                unsafe { KillTimer(hwnd, RETRY_TIMER) };
            }
            if HELD.get()[0] && !had_capture {
                let key = config::get().capture.name();
                notify(hwnd, text::get().hotkey_ready, &text::get().hotkey_ready_text.replace("{key}", &key));
            }
        }
        WM_DESTROY => unsafe {
            overlay::close();
            settings::close();
            UnregisterHotKey(hwnd, HOTKEY_CAPTURE);
            UnregisterHotKey(hwnd, HOTKEY_INSTANT);
            Shell_NotifyIconW(NIM_DELETE, &tray_data(hwnd));
            PostQuitMessage(0);
        },
        // Explorer restarted and lost our icon.
        _ if msg != 0 && msg == TASKBAR_CREATED.get() => add_tray_icon(hwnd),
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
    0
}
