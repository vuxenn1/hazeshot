//! The full-screen window shown while selecting an area.
//!
//! State lives in a thread-local cell. Dialogs and menus run nested message loops, so they are
//! only opened from posted messages, while nothing is borrowed.

use crate::capture::Capture;
use crate::drawing::{Caret, Drawing, Shape, Style, TextEdit, Tool};
use crate::gdip::Session;
use crate::geometry::{Handle, Hit, Point, Rect, hit_test};
use crate::layout::{Button, Layout, Target};
use crate::win::{Monitor, Surface, from_rect, monitor_at, to_rect, wide};
use crate::{Done, config, output, report, text, theme, view};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "HazeShotOverlay";
const MSG_COMMAND: u32 = WM_APP + 1;
const MSG_MENU: u32 = WM_APP + 2;

/// A drag shorter than this is a click and leaves the old selection alone.
const MIN_DRAG: i32 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
enum Command {
    Copy = 1,
    Save,
    SaveAs,
    SelectAll,
    PickColor,
    Close,
}

impl Command {
    fn from_id(id: usize) -> Option<Command> {
        use Command::*;
        [Copy, Save, SaveAs, SelectAll, PickColor, Close].into_iter().find(|c| *c as usize == id)
    }
}

enum Drag {
    Select { anchor: Point, previous: Option<Rect> },
    Move { start: Point, rect: Rect },
    Resize { start: Point, rect: Rect, handle: Handle },
    /// The shape itself is in `Overlay::current`.
    Draw,
}

struct Overlay {
    hwnd: HWND,
    capture: Capture,
    back: Surface,
    selection: Option<Rect>,
    cursor: Point,
    drag: Option<Drag>,
    tool: Option<Tool>,
    drawing: Drawing,
    current: Option<Shape>,
    edit: Option<TextEdit>,
    palette_open: bool,
    hover: Option<Target>,
    /// Toolbars, present while they are visible.
    layout: Option<Layout>,
    tool_monitor: Rect,
    /// Wheel movement not yet turned into a step; touchpads send small amounts.
    wheel: i32,
    /// What the previous frame covered, so it can be erased.
    painted: Rect,
    _gdip: Session, // last: everything above may still use it while dropping
}

thread_local! {
    static OVERLAY: RefCell<Option<Overlay>> = const { RefCell::new(None) };
    static LAST_FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static STYLE: Cell<Style> = const { Cell::new(Style::DEFAULT) };
    static CUSTOM_COLORS: Cell<[u32; 16]> = const { Cell::new([0x00FF_FFFF; 16]) };
    static OPENING: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` on the open overlay. `None` when it is closed or already in use.
fn with<R>(f: impl FnOnce(&mut Overlay) -> R) -> Option<R> {
    OVERLAY.with(|o| o.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn register_class() {
    let name = wide(CLASS);
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: unsafe { GetModuleHandleW(std::ptr::null()) },
        lpszClassName: name.as_ptr(),
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
}

pub fn is_open() -> bool {
    OPENING.get() || OVERLAY.with(|o| o.try_borrow().map_or(true, |o| o.is_some()))
}

/// Freezes the screen and shows the overlay. Does nothing if it is already open.
pub fn open() -> Result<(), &'static str> {
    if is_open() {
        return Ok(());
    }
    OPENING.set(true);
    let result = open_inner();
    OPENING.set(false);
    result
}

fn open_inner() -> Result<(), &'static str> {
    let failed = text::get().capture_denied;
    let gdip = Session::start().ok_or(failed)?;
    let capture = Capture::take(config::get().blur).ok_or(failed)?;
    let (w, h) = (capture.bright.width, capture.bright.height);
    let back = Surface::new(w, h).ok_or(text::get().no_memory)?;
    let origin = capture.origin;
    let mut cursor = POINT::default();
    unsafe {
        GetCursorPos(&mut cursor);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            wide(CLASS).as_ptr(),
            wide(text::APP).as_ptr(),
            WS_POPUP,
            origin.x,
            origin.y,
            w,
            h,
            null_mut(),
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return Err(failed);
        }
        // No fade: the frozen picture must replace the live screen at once.
        let off: i32 = 1;
        DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED as u32, (&raw const off).cast(), 4);
        let overlay = Overlay {
            hwnd,
            cursor: Point { x: cursor.x - origin.x, y: cursor.y - origin.y },
            painted: capture.bounds(),
            capture,
            back,
            selection: None,
            drag: None,
            tool: None,
            drawing: Drawing::default(),
            current: None,
            edit: None,
            palette_open: false,
            hover: None,
            layout: None,
            tool_monitor: Rect::default(),
            wheel: 0,
            _gdip: gdip,
        };
        OVERLAY.with(|o| *o.borrow_mut() = Some(overlay));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
        UpdateWindow(hwnd);
    }
    Ok(())
}

pub fn close() {
    // Take the state out first: destroying the window sends messages back to us.
    let state = OVERLAY.with(|o| o.try_borrow_mut().ok().and_then(|mut o| o.take()));
    if let Some(state) = state {
        unsafe { DestroyWindow(state.hwnd) };
    }
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(key as i32) < 0 }
}

impl Overlay {
    fn monitor_near(&self, p: Point) -> Monitor {
        let o = self.capture.origin;
        let m = monitor_at(Point { x: p.x + o.x, y: p.y + o.y });
        let r = m.rect;
        Monitor { rect: Rect::new(r.l - o.x, r.t - o.y, r.r - o.x, r.b - o.y), scale: m.scale }
    }

    fn size_monitor(&self) -> Monitor {
        self.monitor_near(self.selection.map_or(self.cursor, |s| Point { x: s.l, y: s.t }))
    }

    /// Passes the current frame to `f`.
    fn with_scene<R>(&self, f: impl FnOnce(&view::Scene) -> R) -> R {
        let style = STYLE.get();
        let typed = self.edit.as_ref().map(|e| (e, self.typed_shape(e)));
        f(&view::Scene {
            selection: self.selection,
            cursor: self.cursor,
            show_handles: !matches!(self.drag, Some(Drag::Select { .. })),
            monitor: self.size_monitor(),
            shapes: &self.drawing.shapes,
            current: self.current.as_ref(),
            edit: typed.as_ref().map(|(e, s)| (*e, s)),
            layout: self.layout.as_ref(),
            tool_monitor: self.tool_monitor,
            hover: self.hover,
            tool: self.tool,
            color: style.color(self.tool),
            can_undo: self.drawing.can_undo(),
            can_redo: self.drawing.can_redo(),
            brush: self.brush(),
        })
    }

    fn scaled_size(&self, tool: Tool) -> f32 {
        STYLE.get().size(tool) * self.layout.as_ref().map_or(1.0, |l| l.scale)
    }

    fn typed_shape(&self, edit: &TextEdit) -> Shape {
        edit.shape(STYLE.get().color(Some(Tool::Text)), self.scaled_size(Tool::Text))
    }

    /// Diameter of the brush preview, when the mouse is where drawing would start.
    fn brush(&self) -> Option<f32> {
        let tool = self.tool.filter(|t| t.has_tip())?;
        let ready = self.drag.is_none() && self.hover.is_none() && self.selection?.contains(self.cursor);
        ready.then(|| self.scaled_size(tool))
    }

    fn update_layout(&mut self) {
        let hidden = matches!(self.drag, Some(Drag::Select { .. } | Drag::Move { .. } | Drag::Resize { .. }));
        self.layout = self.selection.filter(|_| !hidden).map(|sel| {
            let monitor = self.monitor_near(Point { x: sel.r - 1, y: sel.b - 1 });
            self.tool_monitor = monitor.rect;
            let label = view::label_area(&sel, &self.size_monitor());
            Layout::new(&sel, &monitor.rect, monitor.scale, &label, self.palette_open)
        });
        self.update_hover();
    }

    /// Returns whether the mouse is now over something else.
    fn update_hover(&mut self) -> bool {
        let now = if self.drag.is_some() { None } else { self.layout.as_ref().and_then(|l| l.hit(self.cursor)) };
        std::mem::replace(&mut self.hover, now) != now
    }

    fn invalidate(&self, area: &Rect) {
        unsafe { InvalidateRect(self.hwnd, &from_rect(area), 0) };
    }

    fn invalidate_brush(&self, at: Point) {
        let reach = self.tool.map_or(0.0, |t| self.scaled_size(t) / 2.0) as i32 + 5;
        self.invalidate(&Rect::from_corners(at, at).inflate(reach, reach));
    }

    /// Lays everything out again and repaints what was visible before and what is visible now.
    fn refresh(&mut self) {
        self.update_layout();
        let now = self.with_scene(|s| s.dirty_area());
        self.invalidate(&self.painted.union(&now));
        self.painted = now;
    }

    fn paint(&mut self) {
        let mut ps = PAINTSTRUCT::default();
        unsafe {
            let dc = BeginPaint(self.hwnd, &mut ps);
            let area = to_rect(&ps.rcPaint);
            self.with_scene(|s| view::paint(&self.capture, &self.back, &area, s));
            self.back.blit_to(dc, &area);
            EndPaint(self.hwnd, &ps);
        }
    }

    fn hit(&self, p: Point) -> Hit {
        self.selection.map_or(Hit::Outside, |s| {
            let radius = theme::GRAB_RADIUS * self.monitor_near(p).scale;
            hit_test(&s, p, radius.round() as i32)
        })
    }

    fn mouse_down(&mut self, p: Point) {
        self.cursor = p;
        self.update_hover();
        if let Some(target) = self.hover {
            return self.press(target);
        }
        if self.palette_open {
            // A click elsewhere only closes the palette.
            self.palette_open = false;
            return self.refresh();
        }
        self.finish_text();
        let hit = self.hit(p);
        self.drag = match (self.tool, self.selection) {
            (Some(Tool::Text), Some(s)) if s.contains(p) => {
                // Center the first line on the mouse.
                let lift = (self.scaled_size(Tool::Text) * 0.7) as i32;
                self.edit = Some(TextEdit::new(Point { x: p.x, y: p.y - lift }));
                None
            }
            (Some(tool), Some(s)) if s.contains(p) => {
                self.current = Some(Shape::begin(tool, p, STYLE.get().color(Some(tool)), self.scaled_size(tool)));
                Some(Drag::Draw)
            }
            (_, Some(rect)) if matches!(hit, Hit::Handle(_)) => {
                let Hit::Handle(handle) = hit else { unreachable!() };
                Some(Drag::Resize { start: p, rect, handle })
            }
            // With a tool active, a stray click outside must not throw the selection away.
            (Some(_), Some(_)) => None,
            (None, Some(rect)) if hit == Hit::Inside => Some(Drag::Move { start: p, rect }),
            (_, previous) => Some(Drag::Select { anchor: p, previous }),
        };
        if self.drag.is_some() {
            unsafe { SetCapture(self.hwnd) };
        }
        self.refresh();
    }

    fn press(&mut self, target: Target) {
        match target {
            Target::Panel => return,
            Target::Swatch(i) => {
                self.palette_open = false;
                match theme::PALETTE.get(i) {
                    Some(color) => self.set_color(*color),
                    None => self.post(Command::PickColor),
                }
            }
            Target::Button(Button::Color) => self.palette_open = !self.palette_open,
            Target::Button(button) => {
                self.palette_open = false;
                match button {
                    Button::Tool(tool) => {
                        self.finish_text();
                        self.tool = (self.tool != Some(tool)).then_some(tool);
                        if tool.blurs() {
                            let scale = self.layout.as_ref().map_or(1.0, |l| l.scale);
                            self.capture.conceal((theme::CONCEAL_BLOCK * scale).round() as usize);
                        }
                    }
                    Button::Undo => self.undo(),
                    Button::Redo => self.redo(),
                    Button::Copy => self.post(Command::Copy),
                    Button::Save => self.post(Command::Save),
                    Button::Close => self.post(Command::Close),
                    Button::Color => {}
                }
            }
        }
        self.refresh();
    }

    fn set_color(&mut self, color: u32) {
        let mut style = STYLE.get();
        style.set_color(self.tool, color);
        STYLE.set(style);
        self.refresh();
    }

    fn undo(&mut self) {
        // Text still being typed is the most recent thing, so it goes first.
        if self.edit.take().is_none() {
            self.drawing.undo();
        }
        self.refresh();
    }

    fn redo(&mut self) {
        if self.edit.is_none() {
            self.drawing.redo();
        }
        self.refresh();
    }

    fn finish_text(&mut self) {
        if let Some(edit) = self.edit.take() {
            let shape = self.typed_shape(&edit);
            if shape.is_worth_keeping() {
                self.drawing.add(shape);
            }
        }
    }

    fn finish_shape(&mut self) {
        if let Some(shape) = self.current.take().filter(|s| s.is_worth_keeping()) {
            self.drawing.add(shape);
        }
    }

    /// The final picture, including anything not finished yet.
    fn compose(&mut self) -> Option<Surface> {
        self.finish_shape();
        self.finish_text();
        view::compose(&self.capture, &self.selection?, &self.drawing.shapes)
    }

    fn mouse_move(&mut self, p: Point) {
        if p == self.cursor {
            return;
        }
        let old = std::mem::replace(&mut self.cursor, p);
        let bounds = self.capture.bounds();
        match &self.drag {
            Some(Drag::Draw) => {
                if let Some(area) = self.current.as_mut().map(|s| s.extend(p)) {
                    self.invalidate(&area);
                }
                return;
            }
            Some(Drag::Select { anchor, .. }) => {
                let r = Rect::from_corners(*anchor, p).intersect(&bounds);
                if !r.is_empty() && (r.width() > MIN_DRAG || r.height() > MIN_DRAG) {
                    self.selection = Some(r);
                }
            }
            Some(Drag::Move { start, rect }) => {
                self.selection = Some(rect.moved(p.x - start.x, p.y - start.y, &bounds));
            }
            Some(Drag::Resize { start, rect, handle }) => {
                self.selection = Some(rect.resized(*handle, p.x - start.x, p.y - start.y, &bounds));
            }
            None if self.selection.is_some() => {
                if self.update_hover()
                    && let Some(layout) = &self.layout
                {
                    self.invalidate(&layout.area());
                }
                if self.tool.is_some() {
                    self.invalidate_brush(old);
                    self.invalidate_brush(p);
                }
                return;
            }
            None => {}
        }
        self.refresh();
    }

    fn mouse_up(&mut self, p: Point) {
        self.mouse_move(p);
        match self.drag.take() {
            None => return,
            Some(Drag::Select { anchor, previous }) => {
                if (p.x - anchor.x).abs() < MIN_DRAG && (p.y - anchor.y).abs() < MIN_DRAG {
                    self.selection = previous;
                }
            }
            Some(Drag::Draw) => self.finish_shape(),
            Some(_) => {}
        }
        unsafe { ReleaseCapture() };
        self.refresh();
    }

    /// Ends a drag that Windows interrupted, keeping what was done so far.
    fn cancel_drag(&mut self) {
        if self.drag.take().is_some() {
            self.finish_shape();
            self.refresh();
        }
    }

    fn turn_wheel(&mut self, delta: i32) {
        self.wheel += delta;
        let steps = self.wheel / WHEEL_DELTA as i32;
        self.wheel -= steps * WHEEL_DELTA as i32;
        // Down is thicker.
        self.change_level(-steps);
    }

    fn change_level(&mut self, by: i32) {
        let Some(tool) = self.tool else { return };
        let mut style = STYLE.get();
        if by != 0 && style.change_level(by) {
            self.invalidate_brush(self.cursor); // the old, maybe larger, preview
            STYLE.set(style);
            let size = self.scaled_size(tool);
            if let Some(shape) = &mut self.current {
                shape.size = size;
            }
            self.refresh();
        }
    }

    fn set_pointer(&self) {
        let shape = match &self.drag {
            Some(Drag::Select { .. } | Drag::Draw) => IDC_CROSS,
            Some(Drag::Move { .. }) => IDC_SIZEALL,
            Some(Drag::Resize { handle, .. }) => pointer_for(*handle),
            None => match (self.hover, self.hit(self.cursor), self.tool) {
                (Some(Target::Panel), ..) => IDC_ARROW,
                (Some(_), ..) => IDC_HAND,
                (_, _, Some(tool)) if self.selection.is_some_and(|s| s.contains(self.cursor)) => {
                    if tool == Tool::Text { IDC_IBEAM } else { IDC_CROSS }
                }
                (_, Hit::Handle(h), _) => pointer_for(h),
                (_, _, Some(_)) => IDC_ARROW,
                (_, Hit::Inside, _) => IDC_SIZEALL,
                (_, Hit::Outside, _) => IDC_CROSS,
            },
        };
        unsafe { SetCursor(LoadCursorW(null_mut(), shape)) };
    }

    fn nudge(&mut self, dx: i32, dy: i32, resize: bool) {
        // During a drag the mouse decides.
        let (Some(s), None) = (self.selection, &self.drag) else { return };
        let bounds = self.capture.bounds();
        self.selection = Some(if !resize {
            s.moved(dx, dy, &bounds)
        } else {
            Rect::new(s.l, s.t, (s.r + dx).clamp(s.l + 1, bounds.r), (s.b + dy).clamp(s.t + 1, bounds.b))
        });
        self.refresh();
    }

    /// Steps back once: palette, unfinished shape, tool and finally the whole overlay.
    fn escape(&mut self) {
        if self.palette_open {
            self.palette_open = false;
        } else if self.current.take().is_some() {
            self.drag = None;
            unsafe { ReleaseCapture() };
        } else if self.tool.is_some() {
            self.finish_text();
            self.tool = None;
        } else {
            return self.post(Command::Close);
        }
        self.refresh();
    }

    /// Keys that work on the text being typed. Returns whether the key was used.
    fn edit_key(&mut self, key: VIRTUAL_KEY) -> bool {
        let Some(edit) = &mut self.edit else { return false };
        match key {
            VK_LEFT => edit.move_caret(Caret::Left),
            VK_RIGHT => edit.move_caret(Caret::Right),
            VK_HOME => edit.move_caret(Caret::LineStart),
            VK_END => edit.move_caret(Caret::LineEnd),
            VK_DELETE => edit.delete(),
            // Not supported, but they must not move the selection meanwhile.
            VK_UP | VK_DOWN => return true,
            _ => return false,
        }
        self.refresh();
        true
    }

    fn character(&mut self, unit: u16) {
        if self.edit.as_mut().is_some_and(|e| e.type_unit(unit)) {
            self.refresh();
        }
    }

    fn select_all(&mut self) {
        // First the monitor under the mouse; pressing again takes every monitor.
        let monitor = self.monitor_near(self.cursor).rect.intersect(&self.capture.bounds());
        self.finish_shape();
        if self.drag.take().is_some() {
            unsafe { ReleaseCapture() };
        }
        self.selection = Some(if self.selection == Some(monitor) { self.capture.bounds() } else { monitor });
        self.refresh();
    }

    fn key(&mut self, key: VIRTUAL_KEY) {
        let (ctrl, shift) = (key_down(VK_CONTROL), key_down(VK_SHIFT));
        // AltGr on Turkish and other keyboards reports Ctrl+Alt; it is not a shortcut.
        if key_down(VK_MENU) {
            return;
        }
        if !ctrl && self.edit_key(key) {
            return;
        }
        match key {
            VK_ESCAPE => self.escape(),
            VK_Z if ctrl => self.undo(),
            VK_Y if ctrl => self.redo(),
            VK_ADD if ctrl => self.change_level(1),
            VK_SUBTRACT if ctrl => self.change_level(-1),
            VK_S if ctrl && shift => self.post(Command::SaveAs),
            VK_C if ctrl => self.post(Command::Copy),
            VK_S if ctrl => self.post(Command::Save),
            VK_A if ctrl => self.post(Command::SelectAll),
            VK_X if ctrl => self.post(Command::Close),
            VK_LEFT if !ctrl => self.nudge(-1, 0, shift),
            VK_RIGHT if !ctrl => self.nudge(1, 0, shift),
            VK_UP if !ctrl => self.nudge(0, -1, shift),
            VK_DOWN if !ctrl => self.nudge(0, 1, shift),
            _ => {}
        }
    }

    fn post(&self, command: Command) {
        unsafe { PostMessageW(self.hwnd, MSG_COMMAND, command as usize, 0) };
    }
}

fn pointer_for(h: Handle) -> *const u16 {
    match h {
        Handle::NorthWest | Handle::SouthEast => IDC_SIZENWSE,
        Handle::NorthEast | Handle::SouthWest => IDC_SIZENESW,
        Handle::North | Handle::South => IDC_SIZENS,
        Handle::East | Handle::West => IDC_SIZEWE,
    }
}

fn show_error(owner: HWND, text: &str) {
    unsafe { MessageBoxW(owner, wide(text).as_ptr(), wide(text::APP).as_ptr(), MB_OK | MB_ICONWARNING) };
}

fn run(hwnd: HWND, command: Command) {
    match command {
        Command::Close => close(),
        Command::SelectAll => {
            with(|o| o.select_all());
        }
        Command::Copy => {
            if with(|o| o.selection.is_some()) != Some(true) {
                return;
            }
            let result = with(|o| {
                let p = o.compose().ok_or(text::get().no_memory)?;
                output::copy(o.hwnd, &p, &Rect::new(0, 0, p.width, p.height))
            });
            finish(hwnd, result, Done::Copied);
        }
        Command::Save => {
            if with(|o| o.selection.is_some()) != Some(true) {
                return;
            }
            let config = config::get();
            let path = output::next_path(&config.save_folder(), config.format);
            finish(hwnd, save_to(&path, config.format), Done::Saved(path));
        }
        Command::SaveAs => {
            if with(|o| o.selection.is_some()) != Some(true) {
                return;
            }
            let folder = LAST_FOLDER.with_borrow(|f| f.clone()).unwrap_or_else(|| config::get().save_folder());
            if let Some((path, format)) = output::ask_path(hwnd, &folder, config::get().format) {
                LAST_FOLDER.set(path.parent().map(|p| p.to_path_buf()));
                finish(hwnd, save_to(&path, format), Done::Saved(path));
            }
        }
        Command::PickColor => pick_color(hwnd),
    }
}

/// Closes the overlay after success or keeps it open and explains the problem.
fn finish(hwnd: HWND, result: Option<Result<(), String>>, done: Done) {
    match result {
        Some(Ok(())) => {
            close();
            report(done);
        }
        Some(Err(e)) => show_error(hwnd, &e),
        None => {}
    }
}

fn save_to(path: &std::path::Path, format: output::Format) -> Option<Result<(), String>> {
    with(|o| {
        let no_memory = text::get().no_memory;
        let picture = o.compose().ok_or(no_memory)?;
        let image = output::crop(&picture, &Rect::new(0, 0, picture.width, picture.height)).ok_or(no_memory)?;
        output::save_image(&image, path, format)
    })
}

/// Swaps red and blue: Windows color dialogs use 0x00BBGGRR.
fn swap_channels(c: u32) -> u32 {
    (c & 0xFF) << 16 | (c & 0xFF00) | (c >> 16) & 0xFF
}

fn pick_color(hwnd: HWND) {
    let Some(tool) = with(|o| o.tool) else { return };
    let mut custom = CUSTOM_COLORS.get();
    let mut dialog = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: hwnd,
        rgbResult: swap_channels(STYLE.get().color(tool)),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    let chosen = unsafe { ChooseColorW(&mut dialog) } != 0;
    CUSTOM_COLORS.set(custom);
    if chosen {
        with(|o| o.set_color(swap_channels(dialog.rgbResult)));
    }
}

fn show_menu(hwnd: HWND) {
    let Some(selected) = with(|o| o.selection.is_some()) else { return };
    let needs_selection = if selected { MF_STRING } else { MF_STRING | MF_GRAYED };
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        let add = |flags, command: Command, text: &str| {
            AppendMenuW(menu, flags, command as usize, wide(text).as_ptr());
        };
        add(needs_selection, Command::Copy, &format!("{}\tCtrl+C", text::get().copy));
        add(needs_selection, Command::Save, &format!("{}\tCtrl+S", text::get().save));
        add(needs_selection, Command::SaveAs, &format!("{}\tCtrl+Shift+S", text::get().menu_save_as));
        add(MF_STRING, Command::SelectAll, &format!("{}\tCtrl+A", text::get().menu_select_all));
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        add(MF_STRING, Command::Close, &format!("{}\tEsc", text::get().close));
        let mut p = POINT::default();
        GetCursorPos(&mut p);
        let id = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        id as usize
    };
    if let Some(command) = Command::from_id(chosen) {
        run(hwnd, command);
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
        WM_LBUTTONUP => with(|o| o.mouse_up(point(l))).is_some(),
        WM_CAPTURECHANGED => with(|o| o.cancel_drag()).is_some(),
        WM_SETCURSOR => {
            if with(|o| o.set_pointer()).is_some() {
                return 1;
            }
            false
        }
        WM_KEYDOWN => with(|o| o.key(w as VIRTUAL_KEY)).is_some(),
        WM_CHAR => with(|o| o.character(w as u16)).is_some(),
        WM_MOUSEWHEEL => with(|o| o.turn_wheel((w >> 16) as i16 as i32)).is_some(),
        WM_RBUTTONUP => {
            unsafe { PostMessageW(hwnd, MSG_MENU, 0, 0) };
            true
        }
        MSG_MENU => {
            show_menu(hwnd);
            true
        }
        MSG_COMMAND => {
            if let Some(command) = Command::from_id(w) {
                run(hwnd, command);
            }
            true
        }
        // The picture no longer matches the monitors.
        WM_DISPLAYCHANGE | WM_CLOSE => {
            close();
            true
        }
        // We span monitors with different scaling and must keep our exact size.
        WM_DPICHANGED => true,
        _ => false,
    };
    if handled { 0 } else { unsafe { DefWindowProcW(hwnd, msg, w, l) } }
}
