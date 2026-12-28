//! The settings window. Every change applies and is saved right away.

use crate::config::{self, Config, Hotkey, MAX_BLUR, Theme};
use crate::gdip::{Canvas, Font, Session};
use crate::geometry::{Point, Rect};
use crate::output::{self, Format};
use crate::text::{self, Language};
use crate::theme::{self, Colors};
use crate::win::{Surface, monitor_at, wide, work_area};
use crate::{backdrop, startup};
use std::cell::RefCell;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "HazeShotSettings";
const MSG_FOLDER: u32 = WM_APP + 1;
const MSG_RELEASES: u32 = WM_APP + 2;
/// Opened in the user's browser. HazeShot itself never connects to it.
const RELEASES: &str = "https://github.com/vuxenn1/hazeshot/releases/latest";
const STYLE: WINDOW_STYLE = WS_CAPTION | WS_SYSMENU;

// Sizes in 96-DPI pixels.
const WIDTH: f32 = 420.0;
const ROW: f32 = 40.0;
const RADIUS: f32 = 5.0;
const FONT_SIZE: f32 = 14.0;
const MARGIN: f32 = 20.0;
const CONTROL: f32 = 28.0;
const SLIDER: f32 = 130.0;
const VALUE: f32 = 78.0;
const KNOB: f32 = 8.0;
const SAMPLE: f32 = 62.0;
const FOOT: f32 = 38.0;
/// The writing in the blur preview, the same in every language.
const SAMPLE_TEXT: &str =
    "Lorem ipsum dolor sit amet, consectetur adipiscing\nelit. Sed do eiusmod tempor incididunt ut labore et\ndolore magna aliqua. Ut enim ad minim veniam.";
const QUALITY: (u32, u32) = (10, 100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Control {
    Language,
    Theme,
    Startup,
    Notifications,
    Version,
    Folder,
    Format,
    Quality,
    CaptureKey,
    InstantKey,
    Blur,
}

enum Kind {
    Choice { labels: Vec<&'static str>, chosen: usize },
    Switch(bool),
    Button(String),
    Slider { value: u32, min: u32, max: u32, text: String },
}

const LANGUAGES: [Language; 2] = [Language::Turkish, Language::English];
const THEMES: [Theme; 3] = [Theme::Light, Theme::Dark, Theme::System];
const FORMATS: [Format; 2] = [Format::Png, Format::Jpeg];

struct State {
    config: Config,
    startup: bool,
    dark: bool,
    /// The hotkey button waiting for a key press.
    waiting: Option<Control>,
    hover: Option<(Control, usize)>,
    /// Set once the keyboard is used, so mouse users never see a focus frame.
    focus: Option<Control>,
    /// Replaces the bottom line when something needs explaining.
    message: Option<String>,
}

fn position<T: PartialEq>(all: &[T], value: &T) -> usize {
    all.iter().position(|v| v == value).unwrap_or(0)
}

impl State {
    fn new(config: Config) -> State {
        let dark = is_dark(config.theme);
        State { config, startup: startup::enabled(), dark, waiting: None, hover: None, focus: None, message: None }
    }

    fn sections(&self) -> Vec<(&'static str, Vec<Control>)> {
        use Control::*;
        let w = text::get();
        let mut saving = vec![Folder, Format];
        if self.config.format == output::Format::Jpeg {
            saving.push(Quality);
        }
        vec![
            (w.general, vec![Language, Theme, Startup, Notifications, Version]),
            (w.saving, saving),
            (w.capturing, vec![CaptureKey, InstantKey, Blur]),
        ]
    }

    fn label(&self, control: Control) -> &'static str {
        let w = text::get();
        match control {
            Control::Language => w.language,
            Control::Theme => w.theme,
            Control::Startup => w.startup,
            Control::Notifications => w.notifications,
            Control::Version => w.version,
            Control::Folder => w.folder,
            Control::Format => w.format,
            Control::Quality => w.quality,
            Control::CaptureKey => w.capture_key,
            Control::InstantKey => w.instant_key,
            Control::Blur => w.blur,
        }
    }

    /// Small second line under the label.
    fn detail(&self, control: Control) -> Option<String> {
        match control {
            Control::Notifications => Some(text::get().notifications_hint.into()),
            Control::Version => Some(text::get().version_hint.into()),
            Control::Folder => Some(self.config.save_folder().display().to_string()),
            _ => None,
        }
    }

    fn kind(&self, control: Control) -> Kind {
        let (w, c) = (text::get(), &self.config);
        let key = |hotkey: Option<Hotkey>| {
            Kind::Button(if self.waiting == Some(control) {
                w.press_key.into()
            } else {
                hotkey.map_or(w.off.into(), |h| h.name())
            })
        };
        match control {
            Control::Language => {
                Kind::Choice { labels: vec!["T\u{00fc}rk\u{00e7}e", "English"], chosen: position(&LANGUAGES, &c.language) }
            }
            Control::Theme => Kind::Choice { labels: w.themes.to_vec(), chosen: position(&THEMES, &c.theme) },
            Control::Format => Kind::Choice { labels: vec!["PNG", "JPG"], chosen: position(&FORMATS, &c.format) },
            Control::Startup => Kind::Switch(self.startup),
            Control::Notifications => Kind::Switch(c.notifications),
            Control::Version => Kind::Button(w.check_version.into()),
            Control::Folder => Kind::Button(w.change.into()),
            Control::CaptureKey => key(Some(c.capture)),
            Control::InstantKey => key(c.instant),
            Control::Quality => {
                Kind::Slider { value: c.jpeg_quality, min: QUALITY.0, max: QUALITY.1, text: format!("{}%", c.jpeg_quality) }
            }
            Control::Blur => Kind::Slider { value: c.blur, min: 0, max: MAX_BLUR, text: w.levels[c.blur as usize].into() },
        }
    }

    fn choose(&mut self, control: Control, index: usize) {
        match control {
            Control::Language => self.config.language = LANGUAGES[index],
            Control::Theme => self.config.theme = THEMES[index],
            Control::Format => self.config.format = FORMATS[index],
            _ => {}
        }
    }

    fn slide(&mut self, control: Control, value: u32) {
        match control {
            Control::Quality => self.config.jpeg_quality = value.clamp(QUALITY.0, QUALITY.1),
            Control::Blur => self.config.blur = value.min(MAX_BLUR),
            _ => {}
        }
    }

    /// Checks a pressed key for the waiting button. `Err` explains why it cannot be used.
    fn check_key(&self, control: Control, hotkey: Hotkey) -> Result<(), &'static str> {
        let other = if control == Control::CaptureKey { self.config.instant } else { Some(self.config.capture) };
        if other == Some(hotkey) {
            Err(text::get().key_same)
        } else if !hotkey.is_safe() {
            Err(text::get().key_needs_modifier)
        } else {
            Ok(())
        }
    }
}

fn is_dark(theme: Theme) -> bool {
    match theme {
        Theme::Light => false,
        Theme::Dark => true,
        Theme::System => startup::windows_is_dark(),
    }
}

/// Something clickable. `index` is the option for choices, otherwise 0.
struct Part {
    control: Control,
    index: usize,
    rect: Rect,
}

struct Page {
    parts: Vec<Part>,
    /// Top of each row.
    rows: Vec<(Control, f32)>,
    headers: Vec<(&'static str, f32)>,
    dividers: Vec<f32>,
    sample: Rect,
    height: i32,
}

struct Fonts {
    normal: Font,
    small: Font,
    header: Font,
}

impl Fonts {
    fn new(s: f32) -> Option<Fonts> {
        Some(Fonts {
            normal: Font::new(theme::DRAW_FONT, FONT_SIZE * s)?,
            small: Font::new(theme::DRAW_FONT, (FONT_SIZE - 2.0) * s)?,
            header: Font::new(theme::FONT, (FONT_SIZE - 1.0) * s)?,
        })
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x.round() as i32, y.round() as i32, (x + w).round() as i32, (y + h).round() as i32)
}

fn arrange(c: &Canvas, fonts: &Fonts, state: &State, s: f32) -> Page {
    let right = (WIDTH - MARGIN) * s;
    let mut page =
        Page { parts: vec![], rows: vec![], headers: vec![], dividers: vec![], sample: Rect::default(), height: 0 };
    let mut y = 2.0 * s;
    for (n, (title, controls)) in state.sections().into_iter().enumerate() {
        if n > 0 {
            y += 8.0 * s;
            page.dividers.push(y);
        }
        y += 12.0 * s;
        page.headers.push((title, y));
        y += 20.0 * s;
        for control in controls {
            page.rows.push((control, y));
            let top = y + (ROW - CONTROL) / 2.0 * s;
            match state.kind(control) {
                Kind::Choice { labels, .. } => {
                    let widths: Vec<f32> = labels.iter().map(|l| c.measure(l, &fonts.normal).0 + 22.0 * s).collect();
                    let mut x = right - 2.0 * s - widths.iter().sum::<f32>();
                    for (index, w) in widths.into_iter().enumerate() {
                        page.parts.push(Part { control, index, rect: rect(x, top + 2.0 * s, w, (CONTROL - 4.0) * s) });
                        x += w;
                    }
                }
                Kind::Switch(_) => {
                    let (w, h) = (36.0 * s, 20.0 * s);
                    page.parts.push(Part { control, index: 0, rect: rect(right - w, y + (ROW * s - h) / 2.0, w, h) });
                }
                Kind::Button(label) => {
                    let w = (c.measure(&label, &fonts.normal).0 + 26.0 * s).max(84.0 * s);
                    page.parts.push(Part { control, index: 0, rect: rect(right - w, top, w, CONTROL * s) });
                }
                Kind::Slider { .. } => {
                    let area = rect(right - (VALUE + SLIDER) * s, top, SLIDER * s, CONTROL * s);
                    page.parts.push(Part { control, index: 0, rect: area });
                }
            }
            y += ROW * s;
        }
    }
    page.sample = rect(MARGIN * s, y + 4.0 * s, (WIDTH - 2.0 * MARGIN) * s, SAMPLE * s);
    y += (SAMPLE + 18.0) * s;
    page.dividers.push(y);
    page.height = (y + FOOT * s).round() as i32;
    page
}

impl Page {
    fn hit(&self, p: Point) -> Option<(Control, usize)> {
        self.parts.iter().find(|part| part.rect.contains(p)).map(|part| (part.control, part.index))
    }

    /// Everything that belongs to one control.
    fn area(&self, control: Control) -> Rect {
        self.parts.iter().filter(|p| p.control == control).fold(Rect::default(), |a, p| a.union(&p.rect))
    }
}

/// Shortens a path from the left until it fits: the end tells folders apart.
fn shorten(c: &Canvas, font: &Font, text: &str, width: f32) -> String {
    if c.measure(text, font).0 <= width {
        return text.into();
    }
    let starts = text.char_indices().skip(1).map(|(i, _)| format!("\u{2026}{}", &text[i..]));
    starts.into_iter().find(|t| c.measure(t, font).0 <= width).unwrap_or_default()
}

fn fill(c: &Canvas, r: &Rect, radius: f32, color: u32) {
    c.round_rect(r.l as f32, r.t as f32, r.width() as f32, r.height() as f32, radius, color);
}

/// A filled box with a one-pixel outline.
fn outlined(c: &Canvas, r: &Rect, radius: f32, s: f32, line: u32, inside: u32) {
    let w = s.round().max(1.0);
    fill(c, r, radius, line);
    fill(c, &r.inflate(-w as i32, -w as i32), radius - w, inside);
}

fn centered(c: &Canvas, r: &Rect, text: &str, font: &Font, color: u32) {
    let (w, h) = c.measure(text, font);
    c.text(text, font, (r.l + r.r) as f32 / 2.0 - w / 2.0, (r.t + r.b) as f32 / 2.0 - h / 2.0, color);
}

fn paint(out: &Surface, state: &State, page: &Page, fonts: &Fonts, s: f32) {
    let Some(c) = Canvas::on_dc(out.dc) else { return };
    let colors = if state.dark { &theme::DARK } else { &theme::LIGHT };
    c.round_rect(-1.0, -1.0, out.width as f32 + 2.0, out.height as f32 + 2.0, 0.0, colors.background);
    let left = MARGIN * s;
    for y in &page.dividers {
        let y = y.round() + 0.5;
        c.polyline(&[(0.0, y), (out.width as f32, y)], s.round().max(1.0), colors.line);
    }
    for (title, y) in &page.headers {
        c.text(title, &fonts.header, left, *y, colors.soft);
    }
    for (control, y) in &page.rows {
        let label = state.label(*control);
        let (_, h) = c.measure(label, &fonts.normal);
        let middle = y + ROW * s / 2.0;
        match state.detail(*control) {
            None => c.text(label, &fonts.normal, left, middle - h / 2.0, colors.ink),
            Some(detail) => {
                let room = page.area(*control).l as f32 - left - 12.0 * s;
                c.text(label, &fonts.normal, left, middle - h, colors.ink);
                c.text(&shorten(&c, &fonts.small, &detail, room), &fonts.small, left, middle + s, colors.soft);
            }
        }
        draw_control(&c, state, page, fonts, *control, colors, s);
    }
    draw_sample(&c, out, page, fonts, state.config.blur, s);
    let foot = state.message.as_deref().unwrap_or(match state.waiting {
        Some(Control::InstantKey) => text::get().instant_key_help,
        Some(_) => text::get().capture_key_help,
        None => text::get().saved_at_once,
    });
    let color = if state.message.is_some() { colors.ink } else { colors.soft };
    let (_, h) = c.measure(foot, &fonts.small);
    c.text(foot, &fonts.small, left, out.height as f32 - FOOT * s / 2.0 - h / 2.0, color);
}

fn draw_control(c: &Canvas, state: &State, page: &Page, fonts: &Fonts, control: Control, colors: &Colors, s: f32) {
    let area = page.area(control);
    let hovered = |index| state.hover == Some((control, index));
    if state.focus == Some(control) {
        // A frame around the whole control, with a gap in the background color.
        let gap = (2.0 * s).round() as i32;
        let line = (1.5 * s).round().max(1.0) as i32;
        fill(c, &area.inflate(gap + line + gap, gap + line + gap), (RADIUS + 4.0) * s, colors.accent);
        fill(c, &area.inflate(gap + gap, gap + gap), (RADIUS + 3.0) * s, colors.background);
    }
    match state.kind(control) {
        Kind::Choice { labels, chosen } => {
            let edge = (2.0 * s).round() as i32;
            fill(c, &area.inflate(edge, edge), RADIUS * s, colors.line);
            for (part, label) in page.parts.iter().filter(|p| p.control == control).zip(labels) {
                let on = part.index == chosen;
                if on {
                    fill(c, &part.rect, (RADIUS - 1.0) * s, colors.chosen);
                } else if hovered(part.index) {
                    fill(c, &part.rect, (RADIUS - 1.0) * s, colors.hover);
                }
                centered(c, &part.rect, label, &fonts.normal, if on { colors.chosen_ink } else { colors.ink });
            }
        }
        Kind::Switch(on) => {
            let r = area.height() as f32 / 2.0;
            fill(c, &area, r, if on { colors.accent } else { colors.off });
            let x = if on { area.r as f32 - r } else { area.l as f32 + r };
            c.dot(x, area.t as f32 + r, r - 2.0 * s, theme::WHITE);
        }
        Kind::Button(label) => {
            let waiting = state.waiting == Some(control);
            let line = if waiting { colors.accent } else { colors.outline };
            outlined(c, &area, RADIUS * s, s, line, if hovered(0) { colors.hover } else { colors.field });
            centered(c, &area, &label, &fonts.normal, if waiting { colors.soft } else { colors.ink });
        }
        Kind::Slider { value, min, max, text } => {
            let knob = KNOB * s;
            let y = (area.t + area.b) as f32 / 2.0;
            let (l, r) = (area.l as f32 + knob, area.r as f32 - knob);
            let x = l + (r - l) * (value - min) as f32 / (max - min) as f32;
            c.polyline(&[(l, y), (r, y)], 4.0 * s, colors.off);
            c.polyline(&[(l, y), (x.max(l + 0.01), y)], 4.0 * s, colors.accent);
            c.dot(x, y, if hovered(0) { knob } else { knob - s }, colors.accent);
            let (w, h) = c.measure(&text, &fonts.normal);
            c.text(&text, &fonts.normal, (WIDTH - MARGIN) * s - w, y - h / 2.0, colors.soft);
        }
    }
}

/// A small desktop run through the real backdrop code, so the preview cannot differ from a capture.
fn draw_sample(c: &Canvas, out: &Surface, page: &Page, fonts: &Fonts, blur: u32, s: f32) {
    let area = &page.sample;
    let (Some(sharp), Some(mut dim)) = (Surface::new(area.width(), area.height()), Surface::new(area.width(), area.height()))
    else {
        return;
    };
    if let Some(inner) = Canvas::on_dc(sharp.dc) {
        inner.round_rect(-1.0, -1.0, sharp.width as f32 + 2.0, sharp.height as f32 + 2.0, 0.0, theme::SAMPLE);
        for (i, line) in SAMPLE_TEXT.split('\n').enumerate() {
            inner.text(line, &fonts.small, 12.0 * s, (6.0 + 17.0 * i as f32) * s, theme::SAMPLE_INK);
        }
    }
    backdrop::build(sharp.pixels(), dim.pixels_mut(), sharp.width as usize, blur);
    let (w, h) = (area.width(), area.height());
    let sel = Rect::new(w * 34 / 100, (5.0 * s) as i32, w * 66 / 100, h - (5.0 * s) as i32);
    unsafe {
        BitBlt(dim.dc, sel.l, sel.t, sel.width(), sel.height(), sharp.dc, sel.l, sel.t, SRCCOPY);
        BitBlt(out.dc, area.l, area.t, w, h, dim.dc, 0, 0, SRCCOPY);
    }
    let line = theme::BORDER * s;
    c.frame(
        (area.l + sel.l) as f32 - line / 2.0,
        (area.t + sel.t) as f32 - line / 2.0,
        sel.width() as f32 + line,
        sel.height() as f32 + line,
        line,
        theme::FRAME,
    );
}

struct Window {
    hwnd: HWND,
    state: State,
    page: Page,
    fonts: Fonts,
    scale: f32,
    /// The slider being dragged.
    drag: Option<Control>,
    /// Whether Windows will tell us when the mouse leaves.
    tracking: bool,
    _gdip: Session, // last: the fonts must go first
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn register_class() {
    let name = wide(CLASS);
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        lpszClassName: name.as_ptr(),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
}

/// The scale to draw at: smaller than the monitor's when the window would not fit.
fn fitting_scale(scale: f32, work: &Rect) -> f32 {
    // The tallest page, with the JPG quality row, plus the title bar.
    const TALLEST: f32 = 740.0;
    scale.min(work.height() as f32 / TALLEST)
}

fn measure(state: &State, scale: f32) -> Option<(Page, Fonts)> {
    let fonts = Fonts::new(scale)?;
    let scratch = Surface::new(1, 1)?;
    let page = arrange(&Canvas::on_dc(scratch.dc)?, &fonts, state, scale);
    Some((page, fonts))
}

fn outer_size(page: &Page, scale: f32, dpi: u32) -> (i32, i32) {
    let mut r = RECT { left: 0, top: 0, right: (WIDTH * scale).round() as i32, bottom: page.height };
    unsafe { AdjustWindowRectExForDpi(&mut r, STYLE, 0, 0, dpi) };
    (r.right - r.left, r.bottom - r.top)
}

/// Opens the window or brings it to the front.
pub fn open(icon: HICON) {
    if let Some(hwnd) = with(|w| w.hwnd) {
        unsafe {
            ShowWindow(hwnd, SW_RESTORE);
            SetForegroundWindow(hwnd);
        }
        return;
    }
    let Some(gdip) = Session::start() else { return };
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) };
    let at = Point { x: p.x, y: p.y };
    let (monitor, work) = (monitor_at(at), work_area(at));
    let scale = fitting_scale(monitor.scale, &work);
    let state = State::new(config::get());
    let Some((page, fonts)) = measure(&state, scale) else { return };
    let (w, h) = outer_size(&page, scale, (monitor.scale * 96.0).round() as u32);
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            wide(CLASS).as_ptr(),
            wide(text::get().settings_title).as_ptr(),
            STYLE,
            (work.l + work.r - w) / 2,
            ((work.t + work.b - h) / 2).max(work.t),
            w,
            h,
            null_mut(),
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, icon as isize);
        let window = Window { hwnd, state, page, fonts, scale, drag: None, tracking: false, _gdip: gdip };
        window.color_title_bar();
        WINDOW.set(Some(window));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

pub fn close() {
    if let Some(hwnd) = with(|w| w.hwnd) {
        unsafe { DestroyWindow(hwnd) };
    }
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key as i32) < 0 }
}

impl Window {
    /// Makes the title bar one surface with the page. Windows 10 only honors the dark flag.
    fn color_title_bar(&self) {
        let colors = if self.state.dark { &theme::DARK } else { &theme::LIGHT };
        let bgr = |c: u32| (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16) & 0xFF;
        for (attribute, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, self.state.dark as u32),
            (DWMWA_CAPTION_COLOR, bgr(colors.background)),
            (DWMWA_TEXT_COLOR, bgr(colors.ink)),
        ] {
            unsafe { DwmSetWindowAttribute(self.hwnd, attribute as u32, (&raw const value).cast(), 4) };
        }
    }

    /// Lays the page out again and resizes the window if its height changed.
    fn refresh(&mut self) {
        let Some((page, fonts)) = measure(&self.state, self.scale) else { return };
        let resized = page.height != self.page.height;
        (self.page, self.fonts) = (page, fonts);
        unsafe {
            if resized {
                self.resize();
            }
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    unsafe fn resize(&self) {
        unsafe {
            let mut r = RECT::default();
            GetWindowRect(self.hwnd, &mut r);
            let at = Point { x: (r.left + r.right) / 2, y: r.top };
            let (monitor, work) = (monitor_at(at), work_area(at));
            let (w, h) = outer_size(&self.page, self.scale, (monitor.scale * 96.0).round() as u32);
            // Grow upwards when there is no room below.
            let y = r.top.min(work.b - h).max(work.t);
            SetWindowPos(self.hwnd, null_mut(), r.left, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    /// Applies the edited settings everywhere and writes them to disk.
    fn commit(&mut self) {
        let old = config::get();
        let new = &self.state.config;
        if *new != old {
            self.state.message = config::set(new.clone()).err().map(|_| text::get().settings_failed.into());
        }
        if new_language(&old) {
            unsafe { SetWindowTextW(self.hwnd, wide(text::get().settings_title).as_ptr()) };
        }
        if new_language(&old) || self.state.config.capture != old.capture {
            crate::update_tray_tip();
        }
        self.update_theme();
        self.refresh();
    }

    fn update_theme(&mut self) {
        let dark = is_dark(self.state.config.theme);
        if dark != self.state.dark {
            self.state.dark = dark;
            self.color_title_bar();
            unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
        }
    }

    fn paint(&mut self) {
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.hwnd, &mut ps);
            let mut r = RECT::default();
            GetClientRect(self.hwnd, &mut r);
            if let Some(back) = Surface::new(r.right, r.bottom) {
                paint(&back, &self.state, &self.page, &self.fonts, self.scale);
                back.blit_to(dc, &Rect::new(0, 0, r.right, r.bottom));
            }
            EndPaint(self.hwnd, &ps);
        }
    }

    fn mouse_down(&mut self, p: Point) {
        self.state.focus = None;
        let hit = self.page.hit(p);
        let was_waiting = self.state.waiting;
        self.stop_waiting();
        self.state.message = None;
        if let Some((control, index)) = hit {
            match self.state.kind(control) {
                Kind::Choice { .. } => self.state.choose(control, index),
                Kind::Slider { .. } => {
                    self.drag = Some(control);
                    unsafe { SetCapture(self.hwnd) };
                    self.slide_to(control, p.x);
                    return;
                }
                // A second click on a waiting button only cancels it.
                _ if was_waiting == Some(control) => {}
                _ => self.activate(control),
            }
        }
        self.commit();
    }

    fn slide_to(&mut self, control: Control, x: i32) {
        let Kind::Slider { min, max, .. } = self.state.kind(control) else { return };
        let (area, knob) = (self.page.area(control), KNOB * self.scale);
        let share = (x as f32 - area.l as f32 - knob) / (area.width() as f32 - 2.0 * knob);
        self.state.slide(control, min + (share.clamp(0.0, 1.0) * (max - min) as f32).round() as u32);
        unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
    }

    fn mouse_move(&mut self, p: Point) {
        if let Some(control) = self.drag {
            return self.slide_to(control, p.x);
        }
        if !self.tracking {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            self.tracking = unsafe { TrackMouseEvent(&mut track) } != 0;
        }
        self.set_hover(self.page.hit(p));
    }

    fn set_hover(&mut self, hover: Option<(Control, usize)>) {
        if hover != self.state.hover {
            self.state.hover = hover;
            unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
        }
    }

    /// Settings are written once, when the slider is released.
    fn end_drag(&mut self) {
        if self.drag.take().is_some() {
            self.commit();
        }
    }

    /// Presses a switch or a button.
    fn activate(&mut self, control: Control) {
        match control {
            Control::Startup => {
                let on = !self.state.startup;
                if startup::set(on) {
                    self.state.startup = on;
                    self.state.config.autostart = on;
                } else {
                    self.state.message = Some(text::get().startup_failed.into());
                }
            }
            Control::Notifications => self.state.config.notifications = !self.state.config.notifications,
            Control::Folder => unsafe {
                // The dialog runs its own message loop, so it must open outside this borrow.
                PostMessageW(self.hwnd, MSG_FOLDER, 0, 0);
            },
            // Opening a program can also handle messages.
            Control::Version => unsafe {
                PostMessageW(self.hwnd, MSG_RELEASES, 0, 0);
            },
            Control::CaptureKey | Control::InstantKey => {
                // Otherwise pressing the current key would take a screenshot.
                crate::pause_hotkeys();
                self.state.waiting = Some(control);
            }
            _ => {}
        }
    }

    fn stop_waiting(&mut self) {
        if self.state.waiting.take().is_some() {
            crate::resume_hotkeys();
        }
    }

    /// Handles a key while a hotkey button waits.
    fn choose_key(&mut self, control: Control, key: VIRTUAL_KEY) {
        if matches!(key, VK_CONTROL | VK_SHIFT | VK_MENU | VK_LWIN | VK_RWIN) {
            return;
        }
        let modifiers = [(VK_CONTROL, MOD_CONTROL), (VK_MENU, MOD_ALT), (VK_SHIFT, MOD_SHIFT), (VK_LWIN, MOD_WIN), (VK_RWIN, MOD_WIN)]
            .iter()
            .filter(|(k, _)| key_down(*k))
            .fold(0, |all, (_, flag)| all | flag);
        self.state.message = None;
        let old = self.state.config.clone();
        if modifiers == 0 && key == VK_ESCAPE {
            // Keep the old key.
        } else if modifiers == 0 && key == VK_DELETE && control == Control::InstantKey {
            self.state.config.instant = None;
        } else {
            let hotkey = Hotkey { modifiers, key: key as u32 };
            if let Err(reason) = self.state.check_key(control, hotkey) {
                self.state.message = Some(reason.into());
                return self.refresh();
            }
            match control {
                Control::CaptureKey => self.state.config.capture = hotkey,
                _ => self.state.config.instant = Some(hotkey),
            }
            if hotkey != old.capture && Some(hotkey) != old.instant && !crate::hotkey_is_free(hotkey) {
                self.state.config = old;
                self.state.message = Some(text::get().hotkey_busy.replace("{key}", &hotkey.name()));
                return self.refresh();
            }
        }
        self.commit();
        self.stop_waiting();
        self.refresh();
    }

    fn key(&mut self, key: VIRTUAL_KEY) {
        if let Some(control) = self.state.waiting {
            return self.choose_key(control, key);
        }
        let controls: Vec<Control> = self.page.rows.iter().map(|r| r.0).collect();
        match key {
            VK_ESCAPE => unsafe {
                PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
            },
            VK_TAB => {
                let n = controls.len();
                let now = self.state.focus.and_then(|f| controls.iter().position(|c| *c == f));
                let next = match (now, key_down(VK_SHIFT)) {
                    (None, false) => 0,
                    (None, true) => n - 1,
                    (Some(i), false) => (i + 1) % n,
                    (Some(i), true) => (i + n - 1) % n,
                };
                self.state.focus = Some(controls[next]);
                self.refresh();
            }
            VK_LEFT | VK_RIGHT => {
                let Some(control) = self.state.focus else { return };
                let step = |value: u32, min: u32, max: u32, by: u32| {
                    if key == VK_LEFT { value.saturating_sub(by).max(min) } else { (value + by).min(max) }
                };
                match self.state.kind(control) {
                    Kind::Choice { labels, chosen } => {
                        self.state.choose(control, step(chosen as u32, 0, labels.len() as u32 - 1, 1) as usize);
                    }
                    Kind::Slider { value, min, max, .. } => {
                        self.state.slide(control, step(value, min, max, if max > 10 { 5 } else { 1 }));
                    }
                    _ => return,
                }
                self.commit();
            }
            VK_SPACE | VK_RETURN => {
                if let Some(control) = self.state.focus {
                    self.state.message = None;
                    self.activate(control);
                    self.commit();
                }
            }
            _ => {}
        }
    }

    /// The window moved to a monitor with another scale.
    fn change_scale(&mut self, place: &RECT) {
        let at = Point { x: (place.left + place.right) / 2, y: (place.top + place.bottom) / 2 };
        self.scale = fitting_scale(monitor_at(at).scale, &work_area(at));
        unsafe {
            SetWindowPos(self.hwnd, null_mut(), place.left, place.top, 0, 0, SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOSIZE);
        }
        self.refresh();
        unsafe { self.resize() };
    }
}

fn new_language(old: &Config) -> bool {
    config::get().language != old.language
}

fn choose_folder(hwnd: HWND) {
    let Some(start) = with(|w| w.state.config.save_folder()) else { return };
    if let Some(folder) = output::ask_folder(hwnd, &start) {
        with(|w| {
            // Choosing the default again keeps following the Documents folder.
            w.state.config.folder = Some(folder).filter(|f| *f != output::default_folder());
            w.commit();
        });
    }
}

fn open_releases() {
    if !crate::open_page(RELEASES) {
        with(|w| {
            w.state.message = Some(text::get().browser_failed.into());
            w.refresh();
        });
    }
}

fn point(l: LPARAM) -> Point {
    Point { x: (l & 0xFFFF) as i16 as i32, y: ((l >> 16) & 0xFFFF) as i16 as i32 }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let handled = match msg {
        WM_PAINT => with(|o| o.paint()).is_some(),
        WM_ERASEBKGND => return 1,
        WM_LBUTTONDOWN => with(|o| o.mouse_down(point(l))).is_some(),
        WM_MOUSEMOVE => with(|o| o.mouse_move(point(l))).is_some(),
        WM_LBUTTONUP => {
            unsafe { ReleaseCapture() };
            with(|o| o.end_drag()).is_some()
        }
        WM_CAPTURECHANGED => with(|o| o.end_drag()).is_some(),
        WM_MOUSELEAVE => with(|o| {
            o.tracking = false;
            o.set_hover(None);
        })
        .is_some(),
        WM_KEYDOWN => with(|o| o.key(w as VIRTUAL_KEY)).is_some(),
        // Alt combinations only matter while choosing a key; otherwise Alt+F4 must keep working.
        WM_SYSKEYDOWN if with(|o| o.state.waiting.is_some()) == Some(true) => with(|o| o.key(w as VIRTUAL_KEY)).is_some(),
        // Windows reports PrtSc only when it is released.
        WM_KEYUP | WM_SYSKEYUP if w as VIRTUAL_KEY == VK_SNAPSHOT => {
            with(|o| o.state.waiting.map(|c| o.choose_key(c, VK_SNAPSHOT))).is_some()
        }
        WM_KILLFOCUS => with(|o| {
            o.stop_waiting();
            o.refresh();
        })
        .is_some(),
        WM_SETTINGCHANGE => with(|o| o.update_theme()).is_some(),
        WM_DPICHANGED => with(|o| o.change_scale(unsafe { &*(l as *const RECT) })).is_some(),
        MSG_FOLDER => {
            choose_folder(hwnd);
            true
        }
        MSG_RELEASES => {
            open_releases();
            true
        }
        WM_DESTROY => {
            // Take the state out first, so dropping it cannot meet a second borrow.
            if let Some(mut window) = WINDOW.with(|o| o.try_borrow_mut().ok().and_then(|mut o| o.take())) {
                window.stop_waiting();
            }
            true
        }
        _ => false,
    };
    if handled { 0 } else { unsafe { DefWindowProcW(hwnd, msg, w, l) } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdip::Image;

    fn state(format: Format, theme: Theme) -> State {
        let mut state = State::new(Config { format, theme, ..Config::new(Language::English) });
        state.startup = false;
        state
    }

    fn render(state: &State, s: f32) -> Surface {
        let (page, fonts) = measure(state, s).unwrap();
        let out = Surface::new((WIDTH * s).round() as i32, page.height).unwrap();
        paint(&out, state, &page, &fonts, s);
        out
    }

    fn save(name: &str, s: &Surface) {
        let image = Image::over(s.pixels(), s.width, s.height, s.width).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/preview");
        std::fs::create_dir_all(&dir).unwrap();
        output::save_image(&image, &dir.join(name), Format::Png).unwrap();
    }

    #[test]
    fn everything_fits_in_both_languages() {
        let _gdip = Session::start().unwrap();
        for language in LANGUAGES {
            for s in [1.0, 1.25, 1.5, 2.0] {
                let mut state = state(Format::Jpeg, Theme::Light);
                let words = text::of(language);
                text::set_for_test(Some(language));
                state.config.blur = MAX_BLUR;
                for waiting in [None, Some(Control::CaptureKey), Some(Control::InstantKey)] {
                    state.waiting = waiting;
                    let (page, fonts) = measure(&state, s).unwrap();
                    let scratch = Surface::new(1, 1).unwrap();
                    let c = Canvas::on_dc(scratch.dc).unwrap();
                    assert!(page.height as f32 <= 705.0 * s, "{} at {s}", page.height);
                    for (control, _) in &page.rows {
                        let end = MARGIN * s + c.measure(state.label(*control), &fonts.normal).0;
                        assert!(end + 6.0 * s < page.area(*control).l as f32, "{control:?} in {language:?} at {s}");
                    }
                    for (i, a) in page.parts.iter().enumerate() {
                        assert!(a.rect.r as f32 <= (WIDTH - MARGIN) * s + 1.0);
                        assert!(page.parts[i + 1..].iter().all(|b| a.rect.intersect(&b.rect).is_empty()));
                    }
                    let room = (WIDTH - 2.0 * MARGIN) * s;
                    for line in [
                        words.saved_at_once, words.capture_key_help, words.instant_key_help, words.key_same,
                        words.key_needs_modifier, words.startup_failed, words.settings_failed,
                        words.browser_failed,
                    ] {
                        assert!(c.measure(line, &fonts.small).0 <= room, "{line}");
                    }
                    for (control, hint) in [(Control::Notifications, words.notifications_hint), (Control::Version, words.version_hint)] {
                        let room = page.area(control).l as f32 - (MARGIN + 12.0) * s;
                        assert!(c.measure(hint, &fonts.small).0 <= room, "{hint} at {s}");
                    }
                    for level in words.levels {
                        assert!(c.measure(level, &fonts.normal).0 <= (VALUE - 4.0) * s, "{level}");
                    }
                }
            }
        }
        text::set_for_test(Some(Language::Turkish));
        save("settings-light.png", &render(&state(Format::Png, Theme::Light), 1.0));
        let mut dark = state(Format::Jpeg, Theme::Dark);
        dark.startup = true;
        dark.config.blur = 3;
        dark.hover = Some((Control::Folder, 0));
        dark.focus = Some(Control::Format);
        save("settings-dark.png", &render(&dark, 1.5));
        text::set_for_test(None);
    }

    /// `cargo test write_readme -- --ignored`
    #[test]
    #[ignore = "writes images/settings-*.png"]
    fn write_readme_settings() {
        let _gdip = Session::start().unwrap();
        text::set_for_test(Some(Language::English));
        for (theme, name) in [(Theme::Light, "light"), (Theme::Dark, "dark")] {
            let mut state = state(Format::Png, theme);
            state.startup = true;
            // A made-up path, so no real user name ends up in the picture.
            state.config.folder = Some("C:\\Users\\You\\Documents\\HazeShot".into());
            save(&format!("../../images/settings-{name}.png"), &render(&state, 1.5));
        }
        text::set_for_test(None);
    }

    #[test]
    fn controls_change_the_settings() {
        let mut s = state(Format::Png, Theme::System);
        s.choose(Control::Format, 1);
        s.choose(Control::Theme, 1);
        s.choose(Control::Language, 0);
        s.slide(Control::Quality, 500);
        s.slide(Control::Blur, 9);
        let c = &s.config;
        assert_eq!((c.format, c.theme, c.language), (Format::Jpeg, Theme::Dark, Language::Turkish));
        assert_eq!((c.jpeg_quality, c.blur), (100, MAX_BLUR));
    }

    #[test]
    fn unusable_hotkeys_are_refused() {
        let mut s = state(Format::Png, Theme::System);
        let key = |modifiers, key: u16| Hotkey { modifiers, key: key as u32 };
        // Plain or shifted letters would break typing everywhere.
        assert!(s.check_key(Control::CaptureKey, key(0, VK_A)).is_err());
        assert!(s.check_key(Control::CaptureKey, key(MOD_SHIFT, VK_A)).is_err());
        assert!(s.check_key(Control::CaptureKey, key(MOD_CONTROL | MOD_SHIFT, VK_A)).is_ok());
        assert!(s.check_key(Control::CaptureKey, key(0, VK_F9)).is_ok());
        assert!(s.check_key(Control::InstantKey, s.config.capture).is_err());
        s.config.instant = Some(key(0, VK_F8));
        assert!(s.check_key(Control::CaptureKey, key(0, VK_F8)).is_err());
    }
}
