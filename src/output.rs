//! Copying to the clipboard and saving to disk.

use crate::config;
use crate::gdip::Image;
use crate::geometry::Rect;
use crate::text;
use crate::win::{Object, Surface, com_call as call, wide};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL, HWND};
use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
use windows_sys::Win32::Graphics::GdiPlus::{
    EncoderParameter, EncoderParameterValueTypeLong, EncoderParameters, EncoderQuality, GdipSaveImageToFile,
    GdipSaveImageToStream,
};
use windows_sys::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows_sys::Win32::System::DataExchange::*;
use windows_sys::Win32::System::Memory::*;
use windows_sys::Win32::System::Ole::CF_DIB;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_Documents, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, SHCreateItemFromParsingName, SHGetKnownFolderPath,
    SIGDN_FILESYSPATH,
};
use windows_sys::core::GUID;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    Bmp,
}

impl Format {
    pub fn from_path(path: &Path) -> Option<Format> {
        Format::from_extension(path.extension()?.to_str()?)
    }

    pub fn from_extension(extension: &str) -> Option<Format> {
        match extension.to_ascii_lowercase().as_str() {
            "png" => Some(Format::Png),
            "jpg" | "jpeg" => Some(Format::Jpeg),
            "bmp" => Some(Format::Bmp),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Bmp => "bmp",
        }
    }

    /// Fixed ids of the encoders built into GDI+.
    fn encoder(self) -> GUID {
        let first = match self {
            Format::Bmp => 0x557cf400,
            Format::Jpeg => 0x557cf401,
            Format::Png => 0x557cf406,
        };
        GUID { data1: first, data2: 0x1a04, data3: 0x11d3, data4: [0x9a, 0x73, 0x00, 0x00, 0xf8, 0x1e, 0xf3, 0x2e] }
    }
}

/// The selected part of a surface, without copying it.
pub fn crop<'a>(source: &'a Surface, area: &Rect) -> Option<Image<'a>> {
    let area = area.intersect(&Rect::new(0, 0, source.width, source.height));
    if area.is_empty() {
        return None;
    }
    let start = (area.t * source.width + area.l) as usize;
    Image::over(&source.pixels()[start..], area.width(), area.height(), source.width)
}

pub fn save_image(image: &Image, path: &Path, format: Format) -> Result<(), String> {
    let file = wide(path.to_str().ok_or(text::get().bad_name)?);
    let mut quality = config::get().jpeg_quality;
    let options = EncoderParameters {
        Count: 1,
        Parameter: [EncoderParameter {
            Guid: EncoderQuality,
            NumberOfValues: 1,
            Type: EncoderParameterValueTypeLong as u32,
            Value: (&raw mut quality).cast(),
        }],
    };
    let options = if format == Format::Jpeg { &raw const options } else { std::ptr::null() };
    match unsafe { GdipSaveImageToFile(image.raw, file.as_ptr(), &format.encoder(), options) } {
        0 => Ok(()),
        _ => Err(format!("{}\n{}\n\n{}", text::get().write_failed, path.display(), text::get().write_failed_help)),
    }
}

fn encode_png(image: &Image) -> Option<Vec<u8>> {
    unsafe {
        let mut stream: *mut c_void = null_mut();
        if CreateStreamOnHGlobal(null_mut(), 1, &mut stream) != 0 {
            return None;
        }
        let mut data = None;
        let mut memory: HGLOBAL = null_mut();
        if GdipSaveImageToStream(image.raw, stream, &Format::Png.encoder(), std::ptr::null()) == 0
            && GetHGlobalFromStream(stream, &mut memory) == 0
        {
            let start = GlobalLock(memory) as *const u8;
            if !start.is_null() {
                let all = std::slice::from_raw_parts(start, GlobalSize(memory));
                data = png_length(all).map(|n| all[..n].to_vec());
                GlobalUnlock(memory);
            }
        }
        // IUnknown::Release is the third entry of every COM vtable.
        let vtable = *(stream as *const *const unsafe extern "system" fn(*mut c_void) -> u32);
        (*vtable.add(2))(stream);
        data
    }
}

/// Real length of a PNG inside a larger buffer: walks the chunks up to IEND.
fn png_length(data: &[u8]) -> Option<usize> {
    let mut at = 8;
    loop {
        let head = data.get(at..at + 8)?;
        let size = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
        at = at.checked_add(size)?.checked_add(12)?;
        if &head[4..] == b"IEND" {
            return (at <= data.len()).then_some(at);
        }
    }
}

/// Bottom-up 32-bit bitmap, the format every Windows program can paste.
fn encode_dib(source: &Surface, area: &Rect) -> Vec<u8> {
    let header = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: area.width(),
        biHeight: area.height(),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: (area.width() * area.height() * 4) as u32,
        ..Default::default()
    };
    let mut out = Vec::with_capacity(header.biSize as usize + header.biSizeImage as usize);
    out.extend_from_slice(unsafe {
        std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<BITMAPINFOHEADER>())
    });
    let pixels = source.pixels();
    for y in (area.t..area.b).rev() {
        let row = (y * source.width) as usize;
        for p in &pixels[row + area.l as usize..row + area.r as usize] {
            // Mark every pixel opaque: some programs read the unused byte as alpha.
            out.extend_from_slice(&(p | 0xFF00_0000).to_le_bytes());
        }
    }
    out
}

unsafe fn put(format: u32, data: &[u8]) -> bool {
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len());
        if memory.is_null() {
            return false;
        }
        let target = GlobalLock(memory) as *mut u8;
        if !target.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
            GlobalUnlock(memory);
            // On success the clipboard owns the memory.
            if !SetClipboardData(format, memory).is_null() {
                return true;
            }
        }
        GlobalFree(memory);
        false
    }
}

pub fn copy(owner: HWND, source: &Surface, area: &Rect) -> Result<(), String> {
    let area = area.intersect(&Rect::new(0, 0, source.width, source.height));
    let png = crop(source, &area).as_ref().and_then(encode_png);
    let dib = encode_dib(source, &area);
    unsafe {
        // Another program can hold the clipboard for a moment, so try a few times.
        if !(0..10).any(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            OpenClipboard(owner) != 0
        }) {
            return Err(text::get().clipboard_busy.into());
        }
        EmptyClipboard();
        // Keep the picture on this computer: no sync to the user's other devices.
        put(RegisterClipboardFormatW(wide("CanUploadToCloudClipboard").as_ptr()), &0u32.to_le_bytes());
        let ok = put(CF_DIB as u32, &dib);
        if let Some(png) = png {
            put(RegisterClipboardFormatW(wide("PNG").as_ptr()), &png);
        }
        CloseClipboard();
        if ok { Ok(()) } else { Err(text::get().clipboard_refused.into()) }
    }
}

fn documents_folder() -> PathBuf {
    unsafe {
        let mut p = null_mut();
        let mut found = PathBuf::from("C:\\");
        if SHGetKnownFolderPath(&FOLDERID_Documents, 0, null_mut(), &mut p) == 0 {
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            found = PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(p, len)));
        }
        CoTaskMemFree(p.cast());
        found
    }
}

pub fn default_folder() -> PathBuf {
    documents_folder().join("HazeShot")
}

/// One above the highest `Screenshot_N` in `folder`, whatever the file type.
fn next_number(folder: &Path) -> u64 {
    let highest = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| Path::new(&f.file_name()).file_stem()?.to_str()?.strip_prefix("Screenshot_")?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    highest as u64 + 1
}

/// Path for saving without a dialog. Creates the folder when needed.
pub fn next_path(folder: &Path, format: Format) -> PathBuf {
    // If this fails, saving reports the error with the full path.
    let _ = std::fs::create_dir_all(folder);
    let mut number = next_number(folder);
    loop {
        let path = folder.join(format!("Screenshot_{number}.{}", format.extension()));
        // The folder may not be listable and an older picture must never be overwritten.
        if !path.exists() {
            return path;
        }
        number += 1;
    }
}

/// In the order of the Save dialog's type list.
const FORMATS: [Format; 3] = [Format::Png, Format::Jpeg, Format::Bmp];

/// Shows the Save dialog. Runs a nested message loop, so hold no borrows while calling it.
pub fn ask_path(owner: HWND, folder: &Path, preferred: Format) -> Option<(PathBuf, Format)> {
    let com = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let answer = ask_path_inner(owner, folder, preferred);
    if com >= 0 {
        unsafe { CoUninitialize() };
    }
    answer
}

fn ask_path_inner(owner: HWND, folder: &Path, preferred: Format) -> Option<(PathBuf, Format)> {
    let words = text::get();
    let filter = format!(
        "{} (*.png)\0*.png\0{} (*.jpg)\0*.jpg;*.jpeg\0{} (*.bmp)\0*.bmp\0",
        words.png_files, words.jpeg_files, words.bmp_files
    );
    let filter = wide(&filter);
    let (title, extension, start) = (wide(text::get().save_title), wide(preferred.extension()), wide(&folder.to_string_lossy()));
    let mut index = FORMATS.iter().position(|f| *f == preferred).unwrap_or(0) as u32 + 1;
    let mut name = format!("Screenshot_{}", next_number(folder));
    loop {
        let mut file = wide(&name);
        file.resize(32 * 1024, 0);
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: owner,
            lpstrFilter: filter.as_ptr(),
            nFilterIndex: index,
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            lpstrInitialDir: start.as_ptr(),
            lpstrTitle: title.as_ptr(),
            lpstrDefExt: extension.as_ptr(),
            Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_HIDEREADONLY,
            ..Default::default()
        };
        if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
            return None;
        }
        index = dialog.nFilterIndex;
        let len = file.iter().position(|&c| c == 0).unwrap_or(0);
        let path = PathBuf::from(String::from_utf16_lossy(&file[..len]));
        if let Some(format) = Format::from_path(&path) {
            return Some((path, format));
        }
        // Unknown extension: add the chosen one and ask again only if that would overwrite a file.
        let format = FORMATS[(index.clamp(1, 3) - 1) as usize];
        let fixed = PathBuf::from(format!("{}.{}", path.display(), format.extension()));
        if !fixed.exists() {
            return Some((fixed, format));
        }
        name = fixed.to_string_lossy().into_owned();
    }
}

/// Shows the folder dialog. Runs a nested message loop, so hold no borrows while calling it.
pub fn ask_folder(owner: HWND, start: &Path) -> Option<PathBuf> {
    let com = unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) };
    let answer = unsafe { ask_folder_inner(owner, start) };
    if com >= 0 {
        unsafe { CoUninitialize() };
    }
    answer
}

/// The method positions follow the declaration order in shobjidl_core.h.
unsafe fn ask_folder_inner(owner: HWND, start: &Path) -> Option<PathBuf> {
    const DIALOG_CLASS: GUID = GUID::from_u128(0xDC1C5A9C_E88A_4DDE_A5A1_60F82A20AEF7);
    const FILE_OPEN_DIALOG: GUID = GUID::from_u128(0xD57C7288_D4AD_4768_BE02_9D969532D960);
    const SHELL_ITEM: GUID = GUID::from_u128(0x43826D1E_E718_42EE_BC55_A1E261C37BFE);
    const RELEASE: usize = 2;
    const SHOW: usize = 3;
    const SET_OPTIONS: usize = 9;
    const GET_OPTIONS: usize = 10;
    const SET_FOLDER: usize = 12;
    const SET_TITLE: usize = 17;
    const GET_RESULT: usize = 20;
    const ITEM_GET_DISPLAY_NAME: usize = 5;

    unsafe {
        let mut dialog: Object = null_mut();
        if CoCreateInstance(&DIALOG_CLASS, null_mut(), CLSCTX_INPROC_SERVER, &FILE_OPEN_DIALOG, (&raw mut dialog).cast()) < 0 {
            return None;
        }
        let mut options = 0u32;
        call!(dialog, GET_OPTIONS, &mut options => *mut u32);
        call!(dialog, SET_OPTIONS, options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM => u32);
        let title = wide(text::get().choose_folder);
        call!(dialog, SET_TITLE, title.as_ptr() => *const u16);
        let mut folder: Object = null_mut();
        // Fails when the folder does not exist yet; the dialog then picks its own start.
        if SHCreateItemFromParsingName(wide(&start.to_string_lossy()).as_ptr(), null_mut(), &SHELL_ITEM, (&raw mut folder).cast()) >= 0 {
            call!(dialog, SET_FOLDER, folder => Object);
            call!(folder, RELEASE);
        }
        let mut path = None;
        let mut item: Object = null_mut();
        if call!(dialog, SHOW, owner => HWND) >= 0 && call!(dialog, GET_RESULT, &mut item => *mut Object) >= 0 {
            let mut name: *mut u16 = null_mut();
            if call!(item, ITEM_GET_DISPLAY_NAME, SIGDN_FILESYSPATH => i32, &mut name => *mut *mut u16) >= 0 {
                let len = (0..).take_while(|&i| *name.add(i) != 0).count();
                path = Some(PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(name, len))));
                CoTaskMemFree(name.cast());
            }
            call!(item, RELEASE);
        }
        call!(dialog, RELEASE);
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdip::Session;
    use windows_sys::Win32::System::StationsAndDesktops::*;

    fn sample() -> Surface {
        let mut s = Surface::new(40, 30).unwrap();
        for (i, p) in s.pixels_mut().iter_mut().enumerate() {
            *p = i as u32 * 7;
        }
        s
    }

    #[test]
    fn formats_follow_the_extension() {
        assert_eq!(Format::from_path(Path::new("a.PNG")), Some(Format::Png));
        assert_eq!(Format::from_path(Path::new("a.jpeg")), Some(Format::Jpeg));
        assert_eq!(Format::from_path(Path::new("v1.2 notes")), None);
    }

    #[test]
    fn every_format_is_written_with_the_right_signature() {
        let _gdip = Session::start().unwrap();
        let s = sample();
        let dir = std::env::temp_dir().join(format!("hazeshot-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (f, magic) in [(Format::Png, &b"\x89PNG"[..]), (Format::Jpeg, b"\xFF\xD8\xFF"), (Format::Bmp, b"BM")] {
            let path = dir.join(format!("\u{0131}\u{015f}\u{0131}k.{}", f.extension()));
            save_image(&crop(&s, &Rect::new(5, 6, 25, 16)).unwrap(), &path, f).unwrap();
            assert!(std::fs::read(&path).unwrap().starts_with(magic));
        }
        assert!(save_image(&crop(&s, &Rect::new(0, 0, 9, 9)).unwrap(), &dir.join("no/such/a.png"), Format::Png).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn numbering_continues_after_the_highest() {
        let dir = std::env::temp_dir().join(format!("hazeshot-names-{}", std::process::id()));
        assert_eq!(next_path(&dir, Format::Png), dir.join("Screenshot_1.png"));
        for name in ["Screenshot_2.png", "Screenshot_28.jpg", "Screenshot_x.png", "Screenshot_30 copy.png", "Other_99.png"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        assert_eq!(next_path(&dir, Format::Png), dir.join("Screenshot_29.png"));
        std::fs::write(dir.join("Screenshot_4294967295.png"), "").unwrap();
        assert!(!next_path(&dir, Format::Png).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn png_has_the_selected_size_and_no_trailing_bytes() {
        let _gdip = Session::start().unwrap();
        let png = encode_png(&crop(&sample(), &Rect::new(5, 6, 25, 16)).unwrap()).unwrap();
        assert_eq!(&png[16..24], &[0, 0, 0, 20, 0, 0, 0, 10]);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    /// Uses a private window station, which has its own clipboard, so the user's is untouched.
    #[test]
    fn clipboard_round_trip() {
        const ALL: u32 = 0x37F;
        unsafe {
            let station = CreateWindowStationW(std::ptr::null(), 0, ALL, std::ptr::null());
            assert!(!station.is_null());
            assert_ne!(SetProcessWindowStation(station), 0, "refusing to touch the real clipboard");
            let _gdip = Session::start().unwrap();
            let s = sample();
            copy(null_mut(), &s, &Rect::new(5, 6, 25, 16)).unwrap();
            assert_ne!(OpenClipboard(null_mut()), 0);
            let dib = GetClipboardData(CF_DIB as u32);
            assert!(!dib.is_null());
            let p = GlobalLock(dib) as *const u8;
            let bytes = std::slice::from_raw_parts(p, 40 + 20 * 10 * 4);
            // The first stored pixel is the bottom-left one.
            let first = u32::from_le_bytes(bytes[40..44].try_into().unwrap());
            assert_eq!(first, 0xFF00_0000 | ((15 * 40 + 5) * 7));
            GlobalUnlock(dib);
            for name in ["PNG", "CanUploadToCloudClipboard"] {
                assert_ne!(IsClipboardFormatAvailable(RegisterClipboardFormatW(wide(name).as_ptr())), 0, "{name}");
            }
            CloseClipboard();
        }
    }
}
