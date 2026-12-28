//! Every word the user sees, in English and Turkish.
//!
//! `{key}` and `{file}` are replaced by the caller.

use std::sync::atomic::{AtomicBool, Ordering};
use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;

pub const APP: &str = "HazeShot";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    Turkish,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::Turkish => "tr",
        }
    }

    pub fn from_code(code: &str) -> Option<Language> {
        [Language::English, Language::Turkish].into_iter().find(|l| l.code() == code)
    }

    /// Turkish on Turkish Windows, otherwise English.
    pub fn of_windows() -> Language {
        const TURKISH: u16 = 0x1F;
        // The low ten bits are the language without its region.
        if unsafe { GetUserDefaultUILanguage() } & 0x3FF == TURKISH { Language::Turkish } else { Language::English }
    }
}

static USE_TURKISH: AtomicBool = AtomicBool::new(false);

pub fn set(language: Language) {
    USE_TURKISH.store(language == Language::Turkish, Ordering::Relaxed);
}

pub fn of(language: Language) -> &'static Words {
    match language {
        Language::English => &ENGLISH,
        Language::Turkish => &TURKISH,
    }
}

/// The words of the current language.
pub fn get() -> &'static Words {
    #[cfg(test)]
    if let Some(language) = TEST_LANGUAGE.get() {
        return of(language);
    }
    of(if USE_TURKISH.load(Ordering::Relaxed) { Language::Turkish } else { Language::English })
}

#[cfg(test)]
thread_local! {
    static TEST_LANGUAGE: std::cell::Cell<Option<Language>> = const { std::cell::Cell::new(None) };
}

/// Changes the language for the current test only; tests run side by side.
#[cfg(test)]
pub fn set_for_test(language: Option<Language>) {
    TEST_LANGUAGE.set(language);
}

pub struct Words {
    pub tray_tip: &'static str,
    pub hint: &'static str,
    pub hint_key: &'static str,
    pub pen: &'static str,
    pub line: &'static str,
    pub arrow: &'static str,
    pub rectangle: &'static str,
    pub ellipse: &'static str,
    pub marker: &'static str,
    pub text: &'static str,
    pub blur_brush: &'static str,
    pub blur_box: &'static str,
    pub cover: &'static str,
    pub color: &'static str,
    pub undo: &'static str,
    pub redo: &'static str,
    pub copy: &'static str,
    pub save: &'static str,
    pub close: &'static str,
    pub menu_save_as: &'static str,
    pub menu_select_all: &'static str,
    pub menu_capture: &'static str,
    pub menu_exit: &'static str,
    pub save_title: &'static str,
    pub hotkey_busy: &'static str,
    pub hotkey_busy_text: &'static str,
    pub hotkey_ready: &'static str,
    pub hotkey_ready_text: &'static str,
    pub capture_failed: &'static str,
    pub capture_denied: &'static str,
    pub no_memory: &'static str,
    pub clipboard_busy: &'static str,
    pub clipboard_refused: &'static str,
    pub bad_name: &'static str,
    pub write_failed: &'static str,
    pub write_failed_help: &'static str,
    pub copied: &'static str,
    pub copied_text: &'static str,
    pub saved: &'static str,
    pub saved_text: &'static str,
    pub png_files: &'static str,
    pub jpeg_files: &'static str,
    pub menu_settings: &'static str,
    pub settings_title: &'static str,
    pub general: &'static str,
    pub saving: &'static str,
    pub capturing: &'static str,
    pub language: &'static str,
    pub theme: &'static str,
    pub themes: [&'static str; 3],
    pub startup: &'static str,
    pub version: &'static str,
    pub version_hint: &'static str,
    pub check_version: &'static str,
    pub browser_failed: &'static str,
    pub notifications: &'static str,
    pub notifications_hint: &'static str,
    pub folder: &'static str,
    pub change: &'static str,
    pub choose_folder: &'static str,
    pub format: &'static str,
    pub quality: &'static str,
    pub capture_key: &'static str,
    pub instant_key: &'static str,
    pub off: &'static str,
    pub press_key: &'static str,
    pub capture_key_help: &'static str,
    pub instant_key_help: &'static str,
    pub key_same: &'static str,
    pub key_needs_modifier: &'static str,
    pub blur: &'static str,
    pub levels: [&'static str; 5],
    pub saved_at_once: &'static str,
    pub settings_failed: &'static str,
    pub startup_failed: &'static str,
    pub install_title: &'static str,
    pub install_text: &'static str,
    pub install: &'static str,
    pub update_title: &'static str,
    pub update_text: &'static str,
    pub update: &'static str,
    pub run_once: &'static str,
    pub cancel: &'static str,
    pub installed: &'static str,
    pub install_failed: &'static str,
    pub still_running: &'static str,
    pub remove_title: &'static str,
    pub remove_text: &'static str,
    pub remove: &'static str,
    pub remove_failed: &'static str,
}

static ENGLISH: Words = Words {
    tray_tip: "HazeShot: press {key}",
    hint: "Drag to select",
    hint_key: "Esc to close",
    pen: "Pen",
    line: "Line",
    arrow: "Arrow",
    rectangle: "Rectangle",
    ellipse: "Ellipse",
    marker: "Marker",
    text: "Text",
    blur_brush: "Blur brush",
    blur_box: "Blur box",
    cover: "Solid box",
    color: "Color",
    undo: "Undo",
    redo: "Redo",
    copy: "Copy",
    save: "Save",
    close: "Close",
    menu_save_as: "Save as\u{2026}",
    menu_select_all: "Select full screen",
    menu_capture: "Take screenshot",
    menu_exit: "Exit",
    save_title: "Save screenshot",
    hotkey_busy: "{key} is in use",
    hotkey_busy_text: "Close the other screenshot app and HazeShot will take over by itself.",
    hotkey_ready: "HazeShot is ready",
    hotkey_ready_text: "Press {key} to take a screenshot.",
    capture_failed: "Screenshot failed",
    capture_denied: "Windows did not allow the screen to be captured.",
    no_memory: "Not enough memory for the screenshot.",
    clipboard_busy: "Another program is using the clipboard. Please try again.",
    clipboard_refused: "Windows did not accept the picture on the clipboard.",
    bad_name: "The file name contains unsupported characters.",
    write_failed: "Could not write to:",
    write_failed_help: "Check the folder permissions and free space.",
    copied: "Copied",
    copied_text: "The screenshot is on the clipboard.",
    saved: "Saved",
    saved_text: "{file}\nClick to show it in its folder.",
    png_files: "PNG image",
    jpeg_files: "JPEG image",
    menu_settings: "Settings\u{2026}",
    settings_title: "HazeShot Settings",
    general: "General",
    saving: "Saving",
    capturing: "Capture",
    language: "Language",
    theme: "Theme",
    themes: ["Light", "Dark", "System"],
    startup: "Start with Windows",
    version: concat!("Version ", env!("CARGO_PKG_VERSION")),
    version_hint: "Opens the download page",
    check_version: "Check for updates",
    browser_failed: "The browser could not be opened.",
    notifications: "Notifications",
    notifications_hint: "After copying and saving",
    folder: "Folder",
    change: "Change",
    choose_folder: "Choose where screenshots are saved",
    format: "Format",
    quality: "JPG quality",
    capture_key: "Screenshot key",
    instant_key: "Save full screen instantly",
    off: "Off",
    press_key: "Press a key\u{2026}",
    capture_key_help: "Press the new key. Esc cancels.",
    instant_key_help: "Press the new key. Delete turns it off, Esc cancels.",
    key_same: "That key is already used by the other shortcut.",
    key_needs_modifier: "Add Ctrl, Alt or Win. Function keys work alone.",
    blur: "Background blur",
    levels: ["Off", "Light", "Medium", "Strong", "Very strong"],
    saved_at_once: "Changes are saved right away.",
    settings_failed: "The settings could not be saved to disk.",
    startup_failed: "Windows refused to change the startup setting.",
    install_title: "Install HazeShot?",
    install_text: "HazeShot copies itself to your programs folder, adds itself to the Start menu and starts with Windows. Administrator rights are not needed. You can delete the downloaded file afterwards.",
    install: "Install",
    update_title: "Update HazeShot?",
    update_text: "The installed version is replaced by this one. Your settings stay.",
    update: "Update",
    run_once: "Run without installing",
    cancel: "Cancel",
    installed: "HazeShot is installed",
    install_failed: "HazeShot could not be installed.",
    still_running: "HazeShot is still open. Close its windows and try again.",
    remove_title: "Remove HazeShot?",
    remove_text: "The program, its settings and its startup entry are removed. Your screenshots stay where they are.",
    remove: "Remove",
    remove_failed: "HazeShot could not be removed completely.",
};

static TURKISH: Words = Words {
    tray_tip: "HazeShot: {key} tuşuna bas",
    hint: "Alan seçmek için sürükle",
    hint_key: "Kapatmak için Esc",
    pen: "Kalem",
    line: "Çizgi",
    arrow: "Ok",
    rectangle: "Dikdörtgen",
    ellipse: "Daire",
    marker: "Marker",
    text: "Yazı",
    blur_brush: "Blur fırçası",
    blur_box: "Blur kutusu",
    cover: "Düz kutu",
    color: "Renk",
    undo: "Geri al",
    redo: "İleri al",
    copy: "Kopyala",
    save: "Kaydet",
    close: "Kapat",
    menu_save_as: "Farklı kaydet\u{2026}",
    menu_select_all: "Tüm ekranı seç",
    menu_capture: "Ekran görüntüsü al",
    menu_exit: "Çıkış",
    save_title: "Ekran görüntüsünü kaydet",
    hotkey_busy: "{key} kullanımda",
    hotkey_busy_text: "Diğer ekran görüntüsü uygulamasını kapat, HazeShot kendiliğinden devralır.",
    hotkey_ready: "HazeShot hazır",
    hotkey_ready_text: "Ekran görüntüsü almak için {key} tuşuna bas.",
    capture_failed: "Ekran görüntüsü alınamadı",
    capture_denied: "Windows ekranın yakalanmasına izin vermedi.",
    no_memory: "Ekran görüntüsü için yeterli bellek yok.",
    clipboard_busy: "Panoyu başka bir program kullanıyor. Lütfen tekrar dene.",
    clipboard_refused: "Windows görüntüyü panoya kabul etmedi.",
    bad_name: "Dosya adında desteklenmeyen karakterler var.",
    write_failed: "Şuraya yazılamadı:",
    write_failed_help: "Klasör izinlerini ve boş alanı kontrol et.",
    copied: "Kopyalandı",
    copied_text: "Ekran görüntüsü panoda.",
    saved: "Kaydedildi",
    saved_text: "{file}\nKlasörde göstermek için tıkla.",
    png_files: "PNG resmi",
    jpeg_files: "JPEG resmi",
    menu_settings: "Ayarlar\u{2026}",
    settings_title: "HazeShot Ayarlar",
    general: "Genel",
    saving: "Kayıt",
    capturing: "Yakalama",
    language: "Dil",
    theme: "Tema",
    themes: ["Açık", "Koyu", "Sistem"],
    startup: "Windows ile başlat",
    version: concat!("Sürüm ", env!("CARGO_PKG_VERSION")),
    version_hint: "İndirme sayfasını açar",
    check_version: "Yeni sürüme bak",
    browser_failed: "Tarayıcı açılamadı.",
    notifications: "Bildirimler",
    notifications_hint: "Kopyalayınca ve kaydedince haber ver",
    folder: "Klasör",
    change: "Değiştir",
    choose_folder: "Ekran görüntülerinin kaydedileceği klasörü seç",
    format: "Format",
    quality: "JPG kalitesi",
    capture_key: "Ekran görüntüsü tuşu",
    instant_key: "Tüm ekranı anında kaydet",
    off: "Kapalı",
    press_key: "Tuşa bas\u{2026}",
    capture_key_help: "Yeni tuşa bas. Esc vazgeçer.",
    instant_key_help: "Yeni tuşa bas. Delete kapatır, Esc vazgeçer.",
    key_same: "Bu tuşu zaten diğer kısayol kullanıyor.",
    key_needs_modifier: "Ctrl, Alt veya Win ekle ya da bir F tuşu kullan.",
    blur: "Arka plan blur\u{2019}u",
    levels: ["Kapalı", "Hafif", "Orta", "Güçlü", "Çok güçlü"],
    saved_at_once: "Değişiklikler anında kaydedilir.",
    settings_failed: "Ayarlar diske kaydedilemedi.",
    startup_failed: "Windows başlangıç ayarını değiştirmeye izin vermedi.",
    install_title: "HazeShot kurulsun mu?",
    install_text: "HazeShot kendini program klasörüne kopyalar, Başlat menüsüne eklenir ve Windows ile başlar. Yönetici izni gerekmez. Sonra indirdiğin dosyayı silebilirsin.",
    install: "Kur",
    update_title: "HazeShot güncellensin mi?",
    update_text: "Kurulu sürümün yerine bu sürüm geçer. Ayarların kalır.",
    update: "Güncelle",
    run_once: "Kurmadan aç",
    cancel: "Vazgeç",
    installed: "HazeShot kuruldu",
    install_failed: "HazeShot kurulamadı.",
    still_running: "HazeShot hâlâ açık. Pencerelerini kapatıp tekrar dene.",
    remove_title: "HazeShot kaldırılsın mı?",
    remove_text: "Program, ayarları ve başlangıç kaydı kaldırılır. Ekran görüntülerin yerinde kalır.",
    remove: "Kaldır",
    remove_failed: "HazeShot tamamen kaldırılamadı.",
};
