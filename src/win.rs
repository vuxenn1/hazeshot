//! Small Win32 helpers shared by the other modules.

use crate::geometry::{Point, Rect};
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

/// A COM object. windows-sys has no COM interfaces, so methods are called by their position in
/// the vtable: `com_call!(object, position, value => type, ...)`.
pub type Object = *mut *const *const std::ffi::c_void;

macro_rules! com_call {
    ($object:expr, $index:expr $(, $value:expr => $kind:ty)*) => {{
        let object: $crate::win::Object = $object;
        let method: unsafe extern "system" fn($crate::win::Object $(, $kind)*) -> i32 =
            std::mem::transmute(*(*object).add($index));
        method(object $(, $value)*)
    }};
}
pub(crate) use com_call;

/// NUL-terminated UTF-16 for Windows calls.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn to_rect(r: &RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

pub fn from_rect(r: &Rect) -> RECT {
    RECT { left: r.l, top: r.t, right: r.r, bottom: r.b }
}

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub rect: Rect,
    /// 1.0 at 96 DPI.
    pub scale: f32,
}

/// The monitor at a screen position (or the nearest one).
pub fn monitor_at(p: Point) -> Monitor {
    unsafe {
        let m = MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(m, &mut info);
        let (mut dx, mut dy) = (96, 96);
        GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        Monitor { rect: to_rect(&info.rcMonitor), scale: dx as f32 / 96.0 }
    }
}

/// The part of that monitor not covered by the taskbar.
pub fn work_area(p: Point) -> Rect {
    unsafe {
        let m = MonitorFromPoint(POINT { x: p.x, y: p.y }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        GetMonitorInfoW(m, &mut info);
        to_rect(&info.rcWork)
    }
}

/// An off-screen 32-bit bitmap whose pixels we can also reach directly.
pub struct Surface {
    pub dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut u32,
    pub width: i32,
    pub height: i32,
}

impl Surface {
    pub fn new(width: i32, height: i32) -> Option<Surface> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut info = BITMAPINFO::default();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height; // negative means top-down
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let previous = SelectObject(dc, bitmap);
            Some(Surface { dc, bitmap, previous, bits: bits.cast(), width, height })
        }
    }

    pub fn pixels(&self) -> &[u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts(self.bits, (self.width * self.height) as usize)
        }
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.width * self.height) as usize)
        }
    }

    /// Fills this surface from `source`, starting at the given source position.
    pub fn copy_from(&self, source: &Surface, x: i32, y: i32) {
        unsafe {
            BitBlt(self.dc, 0, 0, self.width, self.height, source.dc, x, y, SRCCOPY);
        }
    }

    /// Copies `area` to a position on another surface.
    pub fn copy_to(&self, target: &Surface, area: &Rect, x: i32, y: i32) {
        unsafe {
            BitBlt(target.dc, x, y, area.width(), area.height(), self.dc, area.l, area.t, SRCCOPY);
        }
    }

    /// Copies `area` to the same position on another device context.
    pub fn blit_to(&self, target: HDC, area: &Rect) {
        if !area.is_empty() {
            unsafe {
                BitBlt(target, area.l, area.t, area.width(), area.height(), self.dc, area.l, area.t, SRCCOPY);
            }
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
