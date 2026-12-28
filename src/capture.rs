//! Takes the frozen picture of every monitor.

use crate::{backdrop, conceal};
use crate::geometry::{Point, Rect};
use crate::win::Surface;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub struct Capture {
    /// Screen position of the picture's top-left pixel. Can be negative.
    pub origin: Point,
    pub bright: Surface,
    /// Darkened and lightly blurred, shown outside the selection.
    pub dim: Surface,
    /// What the blur tools reveal. Built when one is first used.
    pub concealed: Option<Surface>,
}

impl Capture {
    pub fn take(blur: u32) -> Option<Capture> {
        let (origin, bright) = grab()?;
        Capture::from_surface(origin, bright, blur)
    }

    pub fn from_surface(origin: Point, bright: Surface, blur: u32) -> Option<Capture> {
        let mut dim = Surface::new(bright.width, bright.height)?;
        let width = bright.width as usize;
        backdrop::build(bright.pixels(), dim.pixels_mut(), width, blur);
        Some(Capture { origin, bright, dim, concealed: None })
    }

    /// Prepares [`Capture::concealed`]. `block` is in pixels.
    pub fn conceal(&mut self, block: usize) {
        if self.concealed.is_none() {
            self.concealed = Surface::new(self.bright.width, self.bright.height);
            if let Some(out) = &mut self.concealed {
                conceal::build(self.bright.pixels(), out.pixels_mut(), self.bright.width as usize, block);
            }
        }
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.bright.width, self.bright.height)
    }
}

/// Copies every monitor. Also returns the screen position of the top-left pixel.
pub fn grab() -> Option<(Point, Surface)> {
    unsafe {
        let origin = Point { x: GetSystemMetrics(SM_XVIRTUALSCREEN), y: GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let picture = Surface::new(GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN))?;
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return None;
        }
        let ok = BitBlt(picture.dc, 0, 0, picture.width, picture.height, screen, origin.x, origin.y, SRCCOPY);
        ReleaseDC(null_mut(), screen);
        (ok != 0).then_some((origin, picture))
    }
}
