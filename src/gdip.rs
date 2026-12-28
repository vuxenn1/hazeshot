//! Thin safe-ish wrappers around the parts of GDI+ we use.

use crate::geometry::Rect;
use crate::theme::SMOOTHING;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::*;
use windows_sys::Win32::UI::WindowsAndMessaging::HICON;

pub const FORMAT_32_RGB: i32 = 0x0002_2009;
const FORMAT_32_ARGB: i32 = 0x0026_200A;

/// Keeps GDI+ running. Started per capture so the idle app stays small.
pub struct Session(usize);

impl Session {
    pub fn start() -> Option<Session> {
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        let mut token = 0;
        let status = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        (status == 0).then_some(Session(token))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) }
    }
}

/// A drawing surface. Must be dropped before the [`Session`] that was active when it was made.
pub struct Canvas(*mut GpGraphics);

impl Canvas {
    pub fn on_dc(dc: HDC) -> Option<Canvas> {
        let mut g = null_mut();
        let status = unsafe { GdipCreateFromHDC(dc, &mut g) };
        (status == 0).then(|| Self::configure(g))
    }

    fn configure(g: *mut GpGraphics) -> Canvas {
        unsafe {
            GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
            GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
        }
        Canvas(g)
    }

    fn with_brush(&self, color: u32, f: impl FnOnce(*mut GpBrush)) {
        let mut b = null_mut();
        unsafe {
            if GdipCreateSolidFill(color, &mut b) == 0 {
                f(b.cast());
                GdipDeleteBrush(b.cast());
            }
        }
    }

    /// All strokes have rounded ends and corners.
    fn with_pen(&self, color: u32, width: f32, f: impl FnOnce(*mut GpPen)) {
        let mut p = null_mut();
        unsafe {
            if GdipCreatePen1(color, width, UnitPixel, &mut p) == 0 {
                GdipSetPenStartCap(p, LineCapRound);
                GdipSetPenEndCap(p, LineCapRound);
                GdipSetPenLineJoin(p, LineJoinRound);
                f(p);
                GdipDeletePen(p);
            }
        }
    }

    /// Rectangle with soft corners; `SMOOTHING` sets how far each curve runs along the edges.
    pub fn round_rect(&self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        let stretch = 1.0 + 0.6 * SMOOTHING;
        let reach = (radius * stretch).min(w / 2.0).min(h / 2.0);
        // Distance of the control points from the corner. 0.4477 makes a circle when not stretched.
        let k = reach / stretch * 0.4477 * (1.0 - 0.55 * SMOOTHING);
        let (r, b) = (x + w, y + h);
        let mut path = null_mut();
        unsafe {
            if GdipCreatePath(FillModeAlternate, &mut path) != 0 {
                return;
            }
            // GDI+ joins consecutive curves with straight lines.
            GdipAddPathBezier(path, r - reach, y, r - k, y, r, y + k, r, y + reach);
            GdipAddPathBezier(path, r, b - reach, r, b - k, r - k, b, r - reach, b);
            GdipAddPathBezier(path, x + reach, b, x + k, b, x, b - k, x, b - reach);
            GdipAddPathBezier(path, x, y + reach, x, y + k, x + k, y, x + reach, y);
            GdipClosePathFigure(path);
            self.with_brush(color, |b| {
                GdipFillPath(self.0, b, path);
            });
            GdipDeletePath(path);
        }
    }

    pub fn frame(&self, x: f32, y: f32, w: f32, h: f32, width: f32, color: u32) {
        self.with_pen(color, width, |p| unsafe {
            GdipDrawRectangle(self.0, p, x, y, w, h);
        });
    }

    pub fn polyline(&self, points: &[(f32, f32)], width: f32, color: u32) {
        let points: Vec<PointF> = points.iter().map(|p| PointF { X: p.0, Y: p.1 }).collect();
        self.with_pen(color, width, |p| unsafe {
            GdipDrawLines(self.0, p, points.as_ptr(), points.len() as i32);
        });
    }

    pub fn polygon(&self, points: &[(f32, f32)], color: u32) {
        let points: Vec<PointF> = points.iter().map(|p| PointF { X: p.0, Y: p.1 }).collect();
        self.with_brush(color, |b| unsafe {
            GdipFillPolygon(self.0, b, points.as_ptr(), points.len() as i32, FillModeAlternate);
        });
    }

    #[allow(clippy::too_many_arguments)]
    /// Part of an ellipse outline. Angles are in degrees, clockwise from the right.
    pub fn arc(&self, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32, width: f32, color: u32) {
        self.with_pen(color, width, |p| unsafe {
            GdipDrawArc(self.0, p, x, y, w, h, start, sweep);
        });
    }

    pub fn ring(&self, x: f32, y: f32, w: f32, h: f32, width: f32, color: u32) {
        self.with_pen(color, width, |p| unsafe {
            GdipDrawEllipse(self.0, p, x, y, w, h);
        });
    }

    /// Finishes pending drawing, so the pixels can be used directly.
    pub fn flush(&self) {
        unsafe {
            GdipFlush(self.0, FlushIntentionSync);
        }
    }

    /// Limits drawing to `area` until the next call.
    pub fn clip(&self, area: &Rect) {
        unsafe {
            GdipSetClipRectI(self.0, area.l, area.t, area.width().max(0), area.height().max(0), CombineModeReplace);
        }
    }

    /// Shifts everything drawn from now on.
    pub fn shift(&self, dx: f32, dy: f32) {
        unsafe {
            GdipTranslateWorldTransform(self.0, dx, dy, MatrixOrderPrepend);
        }
    }

    pub fn dot(&self, cx: f32, cy: f32, radius: f32, color: u32) {
        self.with_brush(color, |b| unsafe {
            GdipFillEllipse(self.0, b, cx - radius, cy - radius, radius * 2.0, radius * 2.0);
        });
    }

    pub fn text(&self, text: &str, font: &Font, x: f32, y: f32, color: u32) {
        let s: Vec<u16> = text.encode_utf16().collect();
        let area = RectF { X: x, Y: y, Width: 0.0, Height: 0.0 };
        self.with_brush(color, |b| unsafe {
            GdipDrawString(self.0, s.as_ptr(), s.len() as i32, font.font, &area, font.format, b);
        });
    }

    pub fn measure(&self, text: &str, font: &Font) -> (f32, f32) {
        let s: Vec<u16> = text.encode_utf16().collect();
        let (area, mut out) = (RectF::default(), RectF::default());
        unsafe {
            GdipMeasureString(
                self.0, s.as_ptr(), s.len() as i32, font.font, &area, font.format, &mut out, null_mut(), null_mut(),
            );
        }
        (out.Width, out.Height)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteGraphics(self.0);
        }
    }
}

pub struct Font {
    family: *mut GpFontFamily,
    font: *mut GpFont,
    format: *mut GpStringFormat,
}

impl Font {
    pub fn new(name: &str, size: f32) -> Option<Font> {
        let (mut family, mut font) = (null_mut(), null_mut());
        unsafe {
            // Arial ships with every Windows edition, so it is a safe fallback.
            if GdipCreateFontFamilyFromName(crate::win::wide(name).as_ptr(), null_mut(), &mut family) != 0
                && GdipCreateFontFamilyFromName(crate::win::wide("Arial").as_ptr(), null_mut(), &mut family) != 0
            {
                return None;
            }
            if GdipCreateFont(family, size, FontStyleRegular, UnitPixel, &mut font) != 0 {
                GdipDeleteFontFamily(family);
                return None;
            }
        }
        let (mut shared, mut format) = (null_mut(), null_mut());
        unsafe {
            // The generic format belongs to GDI+, so change a copy: exact widths, trailing spaces included.
            GdipStringFormatGetGenericTypographic(&mut shared);
            GdipCloneStringFormat(shared, &mut format);
            GdipSetStringFormatFlags(
                format,
                StringFormatFlagsMeasureTrailingSpaces | StringFormatFlagsNoWrap | StringFormatFlagsNoClip,
            );
        }
        Some(Font { family, font, format })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe {
            GdipDeleteStringFormat(self.format);
            GdipDeleteFont(self.font);
            GdipDeleteFontFamily(self.family);
        }
    }
}

/// An image that may borrow its pixels from elsewhere.
pub struct Image<'a> {
    pub raw: *mut GpImage,
    _pixels: std::marker::PhantomData<&'a [u32]>,
}

impl<'a> Image<'a> {
    /// Wraps top-down 32-bit pixels without copying. `stride` is in pixels.
    pub fn over(pixels: &'a [u32], width: i32, height: i32, stride: i32) -> Option<Image<'a>> {
        let needed = (height as usize - 1) * stride as usize + width as usize;
        assert!(width > 0 && height > 0 && stride >= width && pixels.len() >= needed);
        let mut b = null_mut();
        let status = unsafe {
            GdipCreateBitmapFromScan0(width, height, stride * 4, FORMAT_32_RGB, pixels.as_ptr().cast(), &mut b)
        };
        (status == 0).then_some(Image { raw: b.cast(), _pixels: std::marker::PhantomData })
    }
}

impl Drop for Image<'_> {
    fn drop(&mut self) {
        unsafe {
            GdipDisposeImage(self.raw);
        }
    }
}

/// Like [`make_icon`], but returns a PNG file. Only used to build the icon of the exe.
#[cfg(test)]
pub fn draw_png(size: i32, draw: impl FnOnce(&Canvas, f32)) -> Option<Vec<u8>> {
    let path = std::env::temp_dir().join(format!("hazeshot-icon-{}-{size}.png", std::process::id()));
    let (mut bitmap, mut g) = (null_mut(), null_mut());
    unsafe {
        if GdipCreateBitmapFromScan0(size, size, 0, FORMAT_32_ARGB, null(), &mut bitmap) != 0 {
            return None;
        }
        if GdipGetImageGraphicsContext(bitmap.cast(), &mut g) == 0 {
            draw(&Canvas::configure(g), size as f32);
        }
        let png = windows_sys::core::GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
        GdipSaveImageToFile(bitmap.cast(), crate::win::wide(path.to_str()?).as_ptr(), &png, null());
        GdipDisposeImage(bitmap.cast());
    }
    let data = std::fs::read(&path).ok();
    let _ = std::fs::remove_file(&path);
    data
}

/// Draws an icon with `draw`, which receives the canvas and the icon size in pixels.
pub fn make_icon(size: i32, draw: impl FnOnce(&Canvas, f32)) -> HICON {
    let (mut bitmap, mut g, mut icon) = (null_mut(), null_mut(), null_mut());
    unsafe {
        if GdipCreateBitmapFromScan0(size, size, 0, FORMAT_32_ARGB, null(), &mut bitmap) != 0 {
            return null_mut();
        }
        if GdipGetImageGraphicsContext(bitmap.cast(), &mut g) == 0 {
            draw(&Canvas::configure(g), size as f32);
        }
        GdipCreateHICONFromBitmap(bitmap, &mut icon);
        GdipDisposeImage(bitmap.cast());
    }
    icon
}
