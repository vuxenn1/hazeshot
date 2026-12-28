//! User settings, kept in memory and in `%APPDATA%\HazeShot\settings.ini`.

use crate::output::{self, Format};
use crate::text::{self, Language};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, MapVirtualKeyW, VK_F1, VK_F24,
    VK_PAUSE, VK_SCROLL, VK_SNAPSHOT,
};

pub const MAX_BLUR: u32 = 4;

/// A key plus `MOD_*` flags, as `RegisterHotKey` takes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}

impl Hotkey {
    fn parse(s: &str) -> Option<Hotkey> {
        let (m, k) = s.split_once(',')?;
        let hotkey = Hotkey { modifiers: m.trim().parse().ok()?, key: k.trim().parse().ok()? };
        let known = MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN;
        (hotkey.modifiers & !known == 0 && (1..255).contains(&hotkey.key) && hotkey.is_safe()).then_some(hotkey)
    }

    /// Whether taking this key away from every other app leaves typing intact.
    pub fn is_safe(&self) -> bool {
        const STANDALONE: [u16; 3] = [VK_SNAPSHOT, VK_PAUSE, VK_SCROLL];
        self.modifiers & (MOD_CONTROL | MOD_ALT | MOD_WIN) != 0
            || (VK_F1 as u32..=VK_F24 as u32).contains(&self.key)
            || STANDALONE.iter().any(|k| *k as u32 == self.key)
    }

    /// Readable name such as "Ctrl + Shift + S".
    pub fn name(&self) -> String {
        let mut parts: Vec<String> = [(MOD_CONTROL, "Ctrl"), (MOD_ALT, "Alt"), (MOD_SHIFT, "Shift"), (MOD_WIN, "Win")]
            .iter()
            .filter(|(flag, _)| self.modifiers & flag != 0)
            .map(|(_, name)| name.to_string())
            .collect();
        parts.push(if self.key == VK_SNAPSHOT as u32 {
            "PrtSc".into()
        } else {
            let mut name = [0u16; 64];
            let len = unsafe {
                let code = MapVirtualKeyW(self.key, MAPVK_VK_TO_VSC_EX);
                // Bit 24 marks extended keys such as the arrows.
                let extended = if code & 0xFF00 != 0 { 1 << 24 } else { 0 };
                GetKeyNameTextW(((code & 0xFF) << 16) as i32 | extended, name.as_mut_ptr(), name.len() as i32)
            };
            if len > 0 { String::from_utf16_lossy(&name[..len as usize]) } else { format!("#{}", self.key) }
        });
        parts.join(" + ")
    }
}

/// Colors of the settings window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Light,
    Dark,
    System,
}

impl Theme {
    fn code(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::System => "system",
        }
    }

    fn from_code(code: &str) -> Option<Theme> {
        [Theme::Light, Theme::Dark, Theme::System].into_iter().find(|t| t.code() == code)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub language: Language,
    pub theme: Theme,
    /// `None` means the default folder.
    pub folder: Option<PathBuf>,
    pub format: Format,
    pub jpeg_quality: u32,
    /// 0 is off.
    pub blur: u32,
    pub capture: Hotkey,
    /// Saves every monitor at once, without the overlay. Off unless chosen.
    pub instant: Option<Hotkey>,
    pub notifications: bool,
    /// Start with Windows.
    pub autostart: bool,
}

impl Config {
    pub fn new(language: Language) -> Config {
        Config {
            language,
            theme: Theme::System,
            folder: None,
            format: Format::Png,
            jpeg_quality: 92,
            blur: 1,
            capture: Hotkey { modifiers: 0, key: VK_SNAPSHOT as u32 },
            instant: None,
            notifications: true,
            autostart: true,
        }
    }

    pub fn save_folder(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(output::default_folder)
    }

    /// Unknown or damaged lines keep their default value.
    fn parse(content: &str, language: Language) -> Config {
        let mut c = Config::new(language);
        for (key, value) in content.lines().filter_map(|l| l.trim_start_matches('\u{FEFF}').split_once('=')) {
            let value = value.trim();
            match key.trim() {
                "language" => c.language = Language::from_code(value).unwrap_or(c.language),
                "theme" => c.theme = Theme::from_code(value).unwrap_or(c.theme),
                "folder" => c.folder = Some(PathBuf::from(value)).filter(|p| p.is_absolute()),
                "format" => c.format = Format::from_extension(value).unwrap_or(c.format),
                "jpeg_quality" => c.jpeg_quality = value.parse().map_or(c.jpeg_quality, |q: u32| q.clamp(10, 100)),
                "blur" => c.blur = value.parse().map_or(c.blur, |b: u32| b.min(MAX_BLUR)),
                "capture_hotkey" => c.capture = Hotkey::parse(value).unwrap_or(c.capture),
                "instant_hotkey" => c.instant = Hotkey::parse(value).filter(|h| *h != c.capture),
                "notifications" => c.notifications = value != "0",
                "autostart" => c.autostart = value != "0",
                _ => {}
            }
        }
        c
    }

    fn to_text(&self) -> String {
        let hotkey = |h: &Hotkey| format!("{},{}", h.modifiers, h.key);
        format!(
            "language={}\ntheme={}\nfolder={}\nformat={}\njpeg_quality={}\nblur={}\ncapture_hotkey={}\ninstant_hotkey={}\nnotifications={}\nautostart={}\n",
            self.language.code(),
            self.theme.code(),
            self.folder.as_ref().map_or(String::new(), |f| f.display().to_string()),
            self.format.extension(),
            self.jpeg_quality,
            self.blur,
            hotkey(&self.capture),
            self.instant.as_ref().map_or(String::new(), hotkey),
            self.notifications as u8,
            self.autostart as u8,
        )
    }

    /// Writes a new file first, so a crash can never leave half a settings file.
    fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let new = path.with_extension("new");
        std::fs::write(&new, self.to_text())?;
        std::fs::rename(&new, path)
    }
}

thread_local! {
    static CONFIG: RefCell<Option<Config>> = const { RefCell::new(None) };
}

fn file() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("HazeShot").join("settings.ini"))
}

/// Loads the settings. The file appears once something is changed.
pub fn load() {
    let content = file().and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    let config = Config::parse(&content, Language::of_windows());
    text::set(config.language);
    CONFIG.set(Some(config));
}

/// Deletes the settings file and its folder when nothing else is in it.
pub fn remove() {
    if let Some(file) = file() {
        let _ = std::fs::remove_file(&file);
        if let Some(folder) = file.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

/// Replaces the settings. They apply even when writing the file fails.
pub fn set(config: Config) -> std::io::Result<()> {
    text::set(config.language);
    let written = file().map_or(Err(std::io::ErrorKind::NotFound.into()), |f| config.write(&f));
    CONFIG.set(Some(config));
    written
}

pub fn get() -> Config {
    CONFIG.with_borrow(|c| c.clone()).unwrap_or_else(|| Config::new(Language::English))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_round_trip() {
        let c = Config {
            language: Language::Turkish,
            theme: Theme::Dark,
            folder: Some(PathBuf::from("D:\\Resimler\\\u{0131}\u{015f}\u{0131}k = a")),
            format: Format::Jpeg,
            jpeg_quality: 70,
            blur: 3,
            capture: Hotkey { modifiers: MOD_CONTROL | MOD_SHIFT, key: 0x53 },
            instant: Some(Hotkey { modifiers: MOD_SHIFT, key: VK_SNAPSHOT as u32 }),
            notifications: false,
            autostart: false,
        };
        assert_eq!(Config::parse(&c.to_text(), Language::English), c);
        let defaults = Config::new(Language::English);
        assert_eq!(Config::parse(&defaults.to_text(), Language::English), defaults);
    }

    #[test]
    fn damaged_settings_fall_back_to_defaults() {
        let text = "blur=99\njpeg_quality=abc\ncapture_hotkey=0,0\ninstant_hotkey=x\nformat=gif\nfolder=relative\nlanguage=xx\ntheme=pink\n=\n???";
        let want = Config { blur: MAX_BLUR, ..Config::new(Language::English) };
        assert_eq!(Config::parse(text, Language::English), want);
        assert_eq!(Config::parse("", Language::Turkish), Config::new(Language::Turkish));
        // Version 0.1.0 could also save BMP.
        assert_eq!(Config::parse("format=bmp", Language::English).format, Format::Png);
        let letter = Config::parse("capture_hotkey=0,65\ninstant_hotkey=4,66", Language::English);
        assert_eq!(letter, Config::new(Language::English), "a plain letter would make typing impossible");
    }

    #[test]
    fn writing_replaces_the_old_file() {
        let dir = std::env::temp_dir().join(format!("hazeshot-config-{}", std::process::id()));
        let path = dir.join("settings.ini");
        let mut c = Config::new(Language::English);
        c.write(&path).unwrap();
        c.blur = 2;
        c.write(&path).unwrap();
        assert_eq!(Config::parse(&std::fs::read_to_string(&path).unwrap(), Language::English), c);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hotkey_names() {
        assert_eq!(Hotkey { modifiers: 0, key: VK_SNAPSHOT as u32 }.name(), "PrtSc");
        assert!(Hotkey { modifiers: MOD_CONTROL | MOD_SHIFT, key: 0x74 }.name().starts_with("Ctrl + Shift + F5"));
    }
}
