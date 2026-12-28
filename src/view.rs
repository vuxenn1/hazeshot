//! Draws the overlay: backdrop, selection, shapes, handles, toolbars and labels.

use crate::capture::Capture;
use crate::drawing::{Kind, LINE_HEIGHT, Shape, TextEdit, Tool, arrow_head};
use crate::gdip::{Canvas, Font};
use crate::geometry::{Handle, Point, Rect};
use crate::layout::{Button, Layout, Target};
use crate::text;
use crate::theme::*;
use crate::win::{Monitor, Surface};

/// Everything that can change between two frames, in overlay coordinates.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub selection: Option<Rect>,
    pub cursor: Point,
    pub show_handles: bool,
    /// Monitor used to scale and place the size label and the hint.
    pub monitor: Monitor,
    pub shapes: &'a [Shape],
    /// The shape being drawn right now.
    pub current: Option<&'a Shape>,
    /// Text being typed and how it will look.
    pub edit: Option<(&'a TextEdit, &'a Shape)>,
    pub layout: Option<&'a Layout>,
    /// Monitor that holds the toolbars.
    pub tool_monitor: Rect,
    pub hover: Option<Target>,
    pub tool: Option<Tool>,
    pub color: u32,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Diameter of the brush preview around the mouse.
    pub brush: Option<f32>,
}

impl Scene<'_> {
    /// Generous area that contains everything drawn on top of the backdrop.
    pub fn dirty_area(&self) -> Rect {
        let s = self.monitor.scale;
        let px = |v: f32| (v * s).ceil() as i32;
        let area = match self.selection {
            Some(sel) => sel.inflate(px(180.0), px(48.0)),
            None => Rect::from_corners(self.cursor, self.cursor).inflate(px(300.0), px(72.0)),
        };
        self.layout.map_or(area, |l| area.union(&l.area()))
    }
}

pub fn paint(capture: &Capture, back: &Surface, area: &Rect, scene: &Scene) {
    let area = area.intersect(&capture.bounds());
    capture.dim.blit_to(back.dc, &area);
    if let Some(sel) = scene.selection {
        capture.bright.blit_to(back.dc, &sel.intersect(&area));
    }
    let s = scene.monitor.scale;
    let (Some(canvas), Some(font)) = (Canvas::on_dc(back.dc), Font::new(FONT, FONT_SIZE * s)) else {
        return;
    };
    canvas.clip(&area);
    let Some(sel) = scene.selection else {
        draw_hint(&canvas, &font, scene);
        return;
    };
    let visible = sel.intersect(&area);
    if !visible.is_empty() {
        canvas.clip(&visible);
        for shape in scene.shapes.iter().chain(scene.current) {
            draw_any(&canvas, back, Point::default(), capture, &visible, shape);
        }
        if let Some((edit, shape)) = scene.edit {
            draw_shape(&canvas, shape);
            draw_caret(&canvas, edit, shape, s);
        }
        if let Some(size) = scene.brush {
            draw_brush(&canvas, scene.cursor, size);
        }
        canvas.clip(&area);
    }
    draw_border(&canvas, &sel, s);
    if scene.show_handles {
        draw_handles(&canvas, &sel, s);
    }
    draw_size(&canvas, &font, &sel, &scene.monitor);
    if let Some(layout) = scene.layout {
        draw_toolbars(&canvas, layout, scene);
    }
}

/// The final picture: the selection with everything drawn on it, at its original size.
pub fn compose(capture: &Capture, sel: &Rect, shapes: &[Shape]) -> Option<Surface> {
    let out = Surface::new(sel.width(), sel.height())?;
    out.copy_from(&capture.bright, sel.l, sel.t);
    let canvas = Canvas::on_dc(out.dc)?;
    canvas.shift(-sel.l as f32, -sel.t as f32);
    for shape in shapes {
        draw_any(&canvas, &out, Point { x: sel.l, y: sel.t }, capture, sel, shape);
    }
    canvas.flush();
    Some(out)
}

/// Draws a shape of any kind onto `out`, whose top-left pixel is at `origin` in the capture.
fn draw_any(c: &Canvas, out: &Surface, origin: Point, capture: &Capture, visible: &Rect, shape: &Shape) {
    let area = shape.bounds().intersect(visible);
    if area.is_empty() {
        return;
    }
    match (&shape.kind, &capture.concealed) {
        (Kind::BlurBox(a, b), Some(concealed)) => {
            c.flush();
            let r = Rect::from_corners(*a, *b).intersect(visible);
            if !r.is_empty() {
                concealed.copy_to(out, &r, r.l - origin.x, r.t - origin.y);
            }
        }
        (Kind::BlurStroke(points), Some(concealed)) => {
            c.flush();
            if !draw_blur_stroke(out, origin, concealed, &area, points, shape.size) {
                draw_solid_stroke(c, points, shape.size);
            }
        }
        // Without memory for the concealed picture, cover the area: hiding nothing would be worse.
        (Kind::BlurBox(a, b), None) => draw_shape(c, &Shape { kind: Kind::Cover(*a, *b), color: INK, size: shape.size }),
        (Kind::BlurStroke(points), None) => draw_solid_stroke(c, points, shape.size),
        _ => draw_shape(c, shape),
    }
}

fn draw_solid_stroke(c: &Canvas, points: &[Point], size: f32) {
    draw_shape(c, &Shape { kind: Kind::Stroke(points.to_vec()), color: INK, size });
}

/// Draws the stroke as a mask, then uses it to mix the concealed picture into `out`.
/// Returns false, with nothing hidden, when there is not enough memory.
#[must_use]
fn draw_blur_stroke(out: &Surface, origin: Point, concealed: &Surface, area: &Rect, points: &[Point], size: f32) -> bool {
    let Some(mut mask) = Surface::new(area.width(), area.height()) else { return false };
    {
        let Some(c) = Canvas::on_dc(mask.dc) else { return false };
        c.shift(-area.l as f32, -area.t as f32);
        draw_shape(&c, &Shape { kind: Kind::Stroke(points.to_vec()), color: WHITE, size });
        c.flush();
    }
    let w = area.width() as usize;
    let row = |s: &Surface, x: i32, y: i32| (y * s.width + x) as usize;
    let (under, hidden) = (out.pixels(), concealed.pixels());
    for (i, line) in mask.pixels_mut().chunks_mut(w).enumerate() {
        let y = area.t + i as i32;
        let under = &under[row(out, area.l - origin.x, y - origin.y)..][..w];
        let hidden = &hidden[row(concealed, area.l, y)..][..w];
        for ((m, u), h) in line.iter_mut().zip(under).zip(hidden) {
            *m = mix(*u, *h, *m & 0xFF);
        }
    }
    mask.copy_to(out, &Rect::new(0, 0, mask.width, mask.height), area.l - origin.x, area.t - origin.y);
    true
}

/// `t` of 255 gives `b`, 0 gives `a`.
fn mix(a: u32, b: u32, t: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |out, shift| {
        let (a, b) = ((a >> shift) & 0xFF, (b >> shift) & 0xFF);
        out | ((a * (255 - t) + b * t + 127) / 255) << shift
    })
}

/// Center of a pixel.
fn center(p: Point) -> (f32, f32) {
    (p.x as f32 + 0.5, p.y as f32 + 0.5)
}

fn draw_shape(c: &Canvas, shape: &Shape) {
    let (color, size) = (shape.color, shape.size);
    let span = |a: &Point, b: &Point| {
        let ((ax, ay), (bx, by)) = (center(*a), center(*b));
        (ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs())
    };
    match &shape.kind {
        Kind::Stroke(points) if points.len() == 1 => {
            let (x, y) = center(points[0]);
            c.dot(x, y, size / 2.0, color);
        }
        Kind::Stroke(points) => {
            // One call for the whole stroke, so a see-through marker does not darken where it overlaps.
            let points: Vec<_> = points.iter().map(|p| center(*p)).collect();
            c.polyline(&points, size, color);
        }
        Kind::Line(a, b) => c.polyline(&[center(*a), center(*b)], size, color),
        Kind::Arrow(a, b) if a != b => {
            let (shaft, head) = arrow_head(center(*a), center(*b), size);
            c.polyline(&[center(*a), shaft], size, color);
            c.polygon(&head, color);
        }
        Kind::Arrow(..) => {}
        Kind::Rectangle(a, b) => {
            let (x, y, w, h) = span(a, b);
            c.frame(x, y, w, h, size, color);
        }
        Kind::Ellipse(a, b) => {
            let (x, y, w, h) = span(a, b);
            c.ring(x, y, w, h, size, color);
        }
        Kind::Cover(a, b) => {
            let r = Rect::from_corners(*a, *b);
            c.round_rect(r.l as f32, r.t as f32, r.width() as f32, r.height() as f32, 0.0, color);
        }
        // These need the concealed picture; see `draw_any`.
        Kind::BlurStroke(_) | Kind::BlurBox(..) => {}
        Kind::Text(at, text) => {
            if let Some(font) = Font::new(DRAW_FONT, size) {
                for (i, line) in text.split('\n').enumerate() {
                    c.text(line, &font, at.x as f32, at.y as f32 + i as f32 * size * LINE_HEIGHT, color);
                }
            }
        }
    }
}

fn draw_caret(c: &Canvas, edit: &TextEdit, shape: &Shape, s: f32) {
    let (Kind::Text(at, text), Some(font)) = (&shape.kind, Font::new(DRAW_FONT, shape.size)) else { return };
    let step = shape.size * LINE_HEIGHT;
    let width = text.split('\n').map(|l| c.measure(l, &font).0).fold(0.0, f32::max);
    let pad = 5.0 * s;
    let (x, y) = (at.x as f32, at.y as f32);
    let h = text.split('\n').count() as f32 * step;
    c.frame(x - pad, y - pad, width + pad * 2.0 + 2.0 * s, h + pad * 2.0, 1.0 * s, FRAME);
    let (line, before) = edit.caret_position();
    let cx = x + c.measure(&before, &font).0 + s;
    let cy = y + line as f32 * step;
    c.polyline(&[(cx, cy + 2.0 * s), (cx, cy + step - 2.0 * s)], 1.5 * s, FRAME);
}

/// Shows the stroke width before drawing. Two rings keep it visible on any background.
fn draw_brush(c: &Canvas, p: Point, size: f32) {
    let (x, y) = center(p);
    let r = (size / 2.0).max(2.0);
    c.ring(x - r - 1.0, y - r - 1.0, r * 2.0 + 2.0, r * 2.0 + 2.0, 1.0, WHITE);
    c.ring(x - r, y - r, r * 2.0, r * 2.0, 1.0, INK);
}

fn draw_panel(c: &Canvas, r: &Rect, s: f32) {
    let (x, y, w, h) = (r.l as f32, r.t as f32, r.width() as f32, r.height() as f32);
    c.round_rect(x - 0.5 * s, y + 1.5 * s, w + s, h, PANEL_RADIUS * s, SHADOW);
    c.round_rect(x, y, w, h, PANEL_RADIUS * s, PANEL);
}

fn draw_toolbars(c: &Canvas, layout: &Layout, scene: &Scene) {
    let s = layout.scale;
    draw_panel(c, &layout.draw_bar, s);
    draw_panel(c, &layout.action_bar, s);
    for r in &layout.separators {
        let (cx, cy) = ((r.l + r.r) as f32 / 2.0, (r.t + r.b) as f32 / 2.0);
        let reach = 9.0 * s;
        let line = if r.width() > r.height() {
            [(cx - reach, cy), (cx + reach, cy)]
        } else {
            [(cx, cy - reach), (cx, cy + reach)]
        };
        c.polyline(&line, s, DIVIDER);
    }
    for (button, r) in &layout.buttons {
        let enabled = match button {
            Button::Undo => scene.can_undo,
            Button::Redo => scene.can_redo,
            _ => true,
        };
        let active = match button {
            Button::Tool(t) => scene.tool == Some(*t),
            Button::Color => layout.palette.is_some(),
            _ => false,
        };
        let background = if active {
            Some(ACTIVE)
        } else if enabled && scene.hover == Some(Target::Button(*button)) {
            Some(HOVER)
        } else {
            None
        };
        if let Some(color) = background {
            let i = s;
            c.round_rect(r.l as f32 + i, r.t as f32 + i, r.width() as f32 - i * 2.0, r.height() as f32 - i * 2.0, BUTTON_RADIUS * s, color);
        }
        draw_icon(c, *button, r, s, if enabled { INK } else { INK_FAINT }, scene.color);
    }
    if let Some(palette) = &layout.palette {
        draw_panel(c, &palette.panel, s);
        for (i, r) in palette.swatches.iter().enumerate() {
            let (x, y) = ((r.l + r.r) as f32 / 2.0, (r.t + r.b) as f32 / 2.0);
            if scene.hover == Some(Target::Swatch(i)) {
                c.dot(x, y, 14.0 * s, HOVER);
            }
            match PALETTE.get(i) {
                Some(color) => draw_color(c, x, y, 9.0 * s, *color, s),
                None => {
                    // "Custom": a plus sign in a ring.
                    let (r, a) = (9.0 * s, 4.0 * s);
                    c.ring(x - r, y - r, r * 2.0, r * 2.0, 1.5 * s, INK_SOFT);
                    c.polyline(&[(x - a, y), (x + a, y)], 1.5 * s, INK_SOFT);
                    c.polyline(&[(x, y - a), (x, y + a)], 1.5 * s, INK_SOFT);
                }
            }
            if PALETTE.get(i) == Some(&scene.color) {
                c.ring(x - 12.0 * s, y - 12.0 * s, 24.0 * s, 24.0 * s, 1.75 * s, FRAME);
            }
        }
    } else if let Some(Target::Button(button)) = scene.hover {
        draw_tooltip(c, layout, button, &scene.tool_monitor);
    }
}

fn draw_color(c: &Canvas, x: f32, y: f32, r: f32, color: u32, s: f32) {
    c.dot(x, y, r, color);
    // A thin outline keeps white visible on the light panel.
    c.ring(x - r, y - r, r * 2.0, r * 2.0, s, 0x2E000000);
}

/// Button name and its shortcut, if any.
fn describe(button: Button) -> (&'static str, &'static str) {
    match button {
        Button::Tool(Tool::Pen) => (text::get().pen, ""),
        Button::Tool(Tool::Line) => (text::get().line, ""),
        Button::Tool(Tool::Arrow) => (text::get().arrow, ""),
        Button::Tool(Tool::Rectangle) => (text::get().rectangle, ""),
        Button::Tool(Tool::Ellipse) => (text::get().ellipse, ""),
        Button::Tool(Tool::Marker) => (text::get().marker, ""),
        Button::Tool(Tool::Text) => (text::get().text, ""),
        Button::Tool(Tool::BlurBrush) => (text::get().blur_brush, ""),
        Button::Tool(Tool::BlurBox) => (text::get().blur_box, ""),
        Button::Tool(Tool::Cover) => (text::get().cover, ""),
        Button::Color => (text::get().color, ""),
        Button::Undo => (text::get().undo, "Ctrl+Z"),
        Button::Redo => (text::get().redo, "Ctrl+Y"),
        Button::Copy => (text::get().copy, "Ctrl+C"),
        Button::Save => (text::get().save, "Ctrl+S"),
        Button::Close => (text::get().close, "Esc"),
    }
}

fn draw_tooltip(c: &Canvas, layout: &Layout, button: Button, monitor: &Rect) {
    let s = layout.scale;
    let Some(font) = Font::new(FONT, 12.0 * s) else { return };
    let (name, key) = describe(button);
    let (w1, th) = c.measure(name, &font);
    let space = if key.is_empty() { 0.0 } else { 8.0 * s };
    let w = w1 + space + c.measure(key, &font).0 + 20.0 * s;
    let h = 26.0 * s;
    let b = layout.rect_of(button);
    let gap = 10.0 * s;
    let vertical = layout.draw_bar.intersect(&b) == b;
    let (x, y) = if vertical {
        let right = layout.draw_bar.r as f32 + gap;
        let x = if right + w < monitor.r as f32 { right } else { layout.draw_bar.l as f32 - gap - w };
        (x, (b.t + b.b) as f32 / 2.0 - h / 2.0)
    } else {
        let below = layout.action_bar.b as f32 + gap * 0.8;
        let y = if below + h < monitor.b as f32 { below } else { layout.action_bar.t as f32 - gap * 0.8 - h };
        let x = (b.l + b.r) as f32 / 2.0 - w / 2.0;
        (x.min(monitor.r as f32 - w - 4.0).max(monitor.l as f32 + 4.0), y)
    };
    let (x, y) = (x.round(), y.round());
    c.round_rect(x, y, w, h, TOOLTIP_RADIUS * s, TOOLTIP);
    let ty = y + (h - th) / 2.0;
    c.text(name, &font, x + 10.0 * s, ty, WHITE);
    c.text(key, &font, x + 10.0 * s + w1 + space, ty, ACCENT_PALE);
}

/// Icons are drawn on a 20 x 20 grid centered in the button.
fn draw_icon(c: &Canvas, button: Button, r: &Rect, s: f32, ink: u32, color: u32) {
    let ox = (r.l + r.r) as f32 / 2.0 - 10.0 * s;
    let oy = (r.t + r.b) as f32 / 2.0 - 10.0 * s;
    let w = ICON_STROKE * s;
    let path = |points: &[(f32, f32)]| {
        let points: Vec<_> = points.iter().map(|(x, y)| (ox + x * s, oy + y * s)).collect();
        c.polyline(&points, w, ink);
    };
    // Undo and redo are mirror images.
    let turn = |flip: bool| {
        let fx = |x: f32| if flip { 20.0 - x } else { x };
        path(&[(fx(7.5), 4.0), (fx(4.0), 7.5), (fx(7.5), 11.0)]);
        path(&[(fx(4.0), 7.5), (fx(12.0), 7.5)]);
        let left = if flip { 4.0 } else { 8.0 };
        let sweep = if flip { -180.0 } else { 180.0 };
        c.arc(ox + left * s, oy + 7.5 * s, 8.0 * s, 8.0 * s, 270.0, sweep, w, ink);
        path(&[(fx(12.0), 15.5), (fx(8.5), 15.5)]);
    };
    match button {
        Button::Tool(Tool::Pen) => {
            path(&[(4.0, 16.0), (4.8, 12.4), (13.2, 4.0), (16.0, 6.8), (7.6, 15.2), (4.0, 16.0)]);
            path(&[(11.2, 6.0), (14.0, 8.8)]);
        }
        Button::Tool(Tool::Line) => path(&[(4.5, 15.5), (15.5, 4.5)]),
        Button::Tool(Tool::Arrow) => {
            path(&[(4.5, 15.5), (15.5, 4.5)]);
            path(&[(8.5, 4.5), (15.5, 4.5), (15.5, 11.5)]);
        }
        Button::Tool(Tool::Rectangle) => {
            path(&[(3.5, 5.0), (16.5, 5.0), (16.5, 15.0), (3.5, 15.0), (3.5, 5.0)]);
        }
        Button::Tool(Tool::Ellipse) => c.ring(ox + 3.0 * s, oy + 4.5 * s, 14.0 * s, 11.0 * s, w, ink),
        Button::Tool(Tool::Marker) => {
            path(&[(7.0, 9.0), (12.8, 3.2), (16.2, 6.6), (10.4, 12.4), (7.0, 9.0)]);
            path(&[(7.0, 9.0), (6.0, 13.2), (10.4, 12.4)]);
            path(&[(3.5, 16.8), (16.5, 16.8)]);
        }
        Button::Tool(Tool::Text) => {
            path(&[(4.5, 6.2), (4.5, 4.2), (15.5, 4.2), (15.5, 6.2)]);
            path(&[(10.0, 4.2), (10.0, 15.8)]);
            path(&[(7.8, 15.8), (12.2, 15.8)]);
        }
        Button::Tool(Tool::BlurBrush) => {
            // A drop: a point on top of a round belly.
            let mut points = vec![(10.0, 3.0)];
            for i in 0..=20 {
                let (y, x) = (-25.0 + 230.0 * i as f32 / 20.0).to_radians().sin_cos();
                points.push((10.0 + 4.9 * x, 11.8 + 4.9 * y));
            }
            points.push((10.0, 3.0));
            path(&points);
        }
        Button::Tool(Tool::BlurBox) => {
            path(&[(3.5, 5.0), (16.5, 5.0), (16.5, 15.0), (3.5, 15.0), (3.5, 5.0)]);
            for (x, y) in [(7.0, 8.4), (10.0, 8.4), (13.0, 8.4), (7.0, 11.6), (10.0, 11.6), (13.0, 11.6)] {
                c.dot(ox + x * s, oy + y * s, 0.85 * s, ink);
            }
        }
        Button::Tool(Tool::Cover) => c.round_rect(ox + 2.8 * s, oy + 4.3 * s, 14.4 * s, 11.4 * s, 1.5 * s, ink),
        Button::Color => draw_color(c, ox + 10.0 * s, oy + 10.0 * s, 7.0 * s, color, s),
        Button::Undo => turn(false),
        Button::Redo => turn(true),
        Button::Copy => {
            path(&[(7.5, 7.5), (16.0, 7.5), (16.0, 16.0), (7.5, 16.0), (7.5, 7.5)]);
            path(&[(4.8, 12.5), (4.0, 12.5), (4.0, 4.0), (12.5, 4.0), (12.5, 4.8)]);
        }
        Button::Save => {
            path(&[(10.0, 3.5), (10.0, 12.0)]);
            path(&[(6.5, 8.5), (10.0, 12.0), (13.5, 8.5)]);
            path(&[(4.0, 12.8), (4.0, 16.2), (16.0, 16.2), (16.0, 12.8)]);
        }
        Button::Close => {
            path(&[(5.5, 5.5), (14.5, 14.5)]);
            path(&[(14.5, 5.5), (5.5, 14.5)]);
        }
    }
}

/// Where the size label goes. The real label is never wider than this.
pub fn label_area(sel: &Rect, monitor: &Monitor) -> Rect {
    let s = monitor.scale;
    let (w, h, gap) = ((120.0 * s) as i32, (PILL_HEIGHT * s) as i32, (10.0 * s) as i32);
    let (x, y) = if sel.t - gap - h >= monitor.rect.t + 2 { (sel.l, sel.t - gap - h) } else { (sel.l + gap, sel.t + gap) };
    let x = x.min(monitor.rect.r - w).max(monitor.rect.l);
    Rect::new(x, y, x + w, y + h)
}

fn draw_border(c: &Canvas, sel: &Rect, s: f32) {
    // Drawn just outside the selection so it never covers captured pixels.
    let w = BORDER * s;
    let ring = |offset: f32, width: f32, color: u32| {
        c.frame(
            sel.l as f32 - offset,
            sel.t as f32 - offset,
            sel.width() as f32 + offset * 2.0,
            sel.height() as f32 + offset * 2.0,
            width,
            color,
        );
    };
    ring(w + 1.0, 2.0, SHADOW);
    ring(w / 2.0, w, FRAME);
}

fn draw_handles(c: &Canvas, sel: &Rect, s: f32) {
    let r = HANDLE_RADIUS * s;
    let roomy = |len: i32| len as f32 > r * 6.0;
    for h in Handle::ALL {
        let (dx, dy) = h.direction();
        if (dx == 0 && !roomy(sel.width())) || (dy == 0 && !roomy(sel.height())) {
            continue;
        }
        let p = h.position(sel);
        let (x, y) = (p.x as f32, p.y as f32);
        c.dot(x, y + s, r + s, SHADOW);
        c.dot(x, y, r, WHITE);
        c.dot(x, y, r - 1.75 * s, FRAME);
    }
}

fn pill(c: &Canvas, x: f32, y: f32, w: f32, h: f32, s: f32) {
    c.round_rect(x, y + 1.5 * s, w, h, LABEL_RADIUS * s, SHADOW);
    c.round_rect(x, y, w, h, LABEL_RADIUS * s, CREAM);
}

fn draw_size(c: &Canvas, font: &Font, sel: &Rect, monitor: &Monitor) {
    let s = monitor.scale;
    let label = format!("{} \u{00D7} {}", sel.width(), sel.height());
    let (tw, th) = c.measure(&label, font);
    let (w, h) = ((tw + PILL_PADDING * 2.0 * s).ceil(), (PILL_HEIGHT * s).round());
    let gap = 10.0 * s;
    let m = &monitor.rect;
    let above = sel.t as f32 - gap - h;
    // Without room above, the label goes inside the selection.
    let (x, y) = if above >= m.t as f32 + 2.0 {
        (sel.l as f32, above)
    } else {
        (sel.l as f32 + gap, sel.t as f32 + gap)
    };
    let x = x.min(m.r as f32 - w - 2.0).max(m.l as f32 + 2.0).round();
    let y = y.round();
    pill(c, x, y, w, h, s);
    c.text(&label, font, x + PILL_PADDING * s, y + (h - th) / 2.0, INK);
}

fn draw_hint(c: &Canvas, font: &Font, scene: &Scene) {
    let s = scene.monitor.scale;
    let (w1, th) = c.measure(text::get().hint, font);
    let (w2, _) = c.measure(text::get().hint_key, font);
    let dot = 14.0 * s;
    let w = (PILL_PADDING * 2.0 * s + w1 + dot + w2).ceil();
    let h = (PILL_HEIGHT * s).round();
    let (cx, cy, m) = (scene.cursor.x as f32, scene.cursor.y as f32, &scene.monitor.rect);
    let offset = 18.0 * s;
    let x = if cx + offset + w < m.r as f32 { cx + offset } else { cx - offset - w }.round();
    let y = if cy + offset + h < m.b as f32 { cy + offset } else { cy - offset - h }.round();
    pill(c, x, y, w, h, s);
    let ty = y + (h - th) / 2.0;
    let tx = x + PILL_PADDING * s;
    c.text(text::get().hint, font, tx, ty, INK);
    c.dot(tx + w1 + dot / 2.0, y + h / 2.0, 1.75 * s, PEACH);
    c.text(text::get().hint_key, font, tx + w1 + dot, ty, INK_SOFT);
}

/// The app icon: a selection frame on a blue tile.
pub fn draw_app_icon(c: &Canvas, size: f32) {
    let u = size / 16.0;
    c.round_rect(0.0, 0.0, size, size, 4.5 * u, ACCENT);
    let w = 1.6 * u;
    let (a, b, len) = (3.6 * u, 12.4 * u, 3.2 * u);
    for (x, y, dx, dy) in [(a, a, 1.0, 1.0), (b, a, -1.0, 1.0), (a, b, 1.0, -1.0), (b, b, -1.0, -1.0)] {
        c.polyline(&[(x, y), (x + len * dx, y)], w, WHITE);
        c.polyline(&[(x, y), (x, y + len * dy)], w, WHITE);
    }
    c.dot(size / 2.0, size / 2.0, 1.9 * u, PEACH);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdip::{Image, Session, make_icon};
    use crate::output;

    const W: i32 = 1200;
    const H: i32 = 700;

    /// A made-up desktop: light and dark areas so contrast can be judged.
    fn desktop() -> Capture {
        let mut s = Surface::new(W, H).unwrap();
        for (i, p) in s.pixels_mut().iter_mut().enumerate() {
            let (x, y) = (i as i32 % W, i as i32 / W);
            *p = if x > W / 2 { 0x1E1E2E } else { 0xFAFAFA };
            if y % 24 > 8 && y % 24 < 16 && (x / 60) % 5 != 0 {
                *p = if x > W / 2 { 0x89B4FA } else { 0x333333 };
            }
        }
        let mut capture = Capture::from_surface(Point::default(), s, 1).unwrap();
        capture.conceal(14);
        capture
    }

    fn p(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    fn scene(selection: Option<Rect>, scale: f32) -> Scene<'static> {
        let monitor = Monitor { rect: Rect::new(0, 0, W, H), scale };
        Scene {
            selection,
            cursor: p(1100, 650),
            show_handles: true,
            monitor,
            shapes: &[],
            current: None,
            edit: None,
            layout: None,
            tool_monitor: monitor.rect,
            hover: None,
            tool: None,
            color: PALETTE[0],
            can_undo: true,
            can_redo: false,
            brush: None,
        }
    }

    fn layout_for(sel: &Rect, scale: f32, palette: bool) -> Layout {
        let monitor = Monitor { rect: Rect::new(0, 0, W, H), scale };
        Layout::new(sel, &monitor.rect, scale, &label_area(sel, &monitor), palette)
    }

    fn samples() -> Vec<Shape> {
        let line = |tool, a: Point, b: Point, color, size| {
            let mut s = Shape::begin(tool, a, color, size);
            s.extend(b);
            s
        };
        let mut wave = Shape::begin(Tool::Pen, p(330, 380), PALETTE[0], 5.0);
        let mut marker = Shape::begin(Tool::Marker, p(330, 240), PALETTE[2], 20.0);
        for i in 0..60 {
            wave.extend(p(330 + i * 4, 380 + ((i as f32 / 5.0).sin() * 25.0) as i32));
            marker.extend(p(330 + i * 3, 240));
        }
        let mut t = TextEdit::new(p(660, 400));
        "HazeShot: \u{011f}\u{00fc}\u{015f}\u{0131}\u{00f6}\u{00e7}".encode_utf16().for_each(|u| {
            t.type_unit(u);
        });
        vec![
            marker,
            wave,
            line(Tool::Line, p(330, 300), p(480, 330), PALETTE[4], 3.0),
            line(Tool::Arrow, p(520, 330), p(640, 230), PALETTE[3], 5.0),
            line(Tool::Rectangle, p(690, 230), p(800, 320), PALETTE[5], 4.0),
            line(Tool::Ellipse, p(820, 230), p(930, 320), PALETTE[6], 4.0),
            t.shape(PALETTE[1], 28.0),
            line(Tool::BlurBox, p(500, 390), p(630, 440), 0, 3.0),
            line(Tool::BlurBrush, p(690, 350), p(790, 380), 0, 28.0),
            line(Tool::Cover, p(820, 345), p(930, 385), PALETTE[7], 3.0),
        ]
    }

    fn save(name: &str, s: &Surface) {
        let image = Image::over(s.pixels(), s.width, s.height, s.width).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/preview");
        std::fs::create_dir_all(&dir).unwrap();
        output::save_image(&image, &dir.join(name), output::Format::Png).unwrap();
    }

    fn render(scene: &Scene) -> (Capture, Surface) {
        let cap = desktop();
        let back = Surface::new(W, H).unwrap();
        paint(&cap, &back, &cap.bounds(), scene);
        (cap, back)
    }

    #[test]
    fn selection_pixels_stay_untouched() {
        let _gdip = Session::start().unwrap();
        let sel = Rect::new(400, 200, 900, 520);
        let (cap, out) = render(&scene(Some(sel), 1.0));
        for y in sel.t + 12..sel.b - 12 {
            for x in sel.l + 12..sel.r - 12 {
                let i = (y * W + x) as usize;
                assert_eq!(out.pixels()[i] & 0xFFFFFF, cap.bright.pixels()[i] & 0xFFFFFF);
            }
        }
    }

    #[test]
    fn everything_drawn_is_inside_the_dirty_area() {
        let _gdip = Session::start().unwrap();
        for scale in [1.0, 1.5] {
            for selection in [
                None,
                Some(Rect::new(500, 300, 501, 301)),
                Some(Rect::new(1190, 300, 1200, 400)),
                Some(Rect::new(300, 0, 700, 400)),
                Some(Rect::new(500, 350, 800, 600)),
            ] {
                for hover in [None, Some(Button::Close), Some(Button::Tool(Tool::Rectangle)), Some(Button::Undo)] {
                    let layout = selection.map(|s| layout_for(&s, scale, hover.is_none()));
                    let hover = hover.map(Target::Button);
                    let scene = Scene { layout: layout.as_ref(), hover, ..scene(selection, scale) };
                    let (cap, back) = render(&scene);
                    let area = scene.dirty_area();
                    for (i, (a, b)) in back.pixels().iter().zip(cap.dim.pixels()).enumerate() {
                        let at = p(i as i32 % W, i as i32 / W);
                        assert!((a ^ b) & 0xFFFFFF == 0 || area.contains(at), "{selection:?} at {scale}: {at:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn shapes_stay_inside_their_bounds() {
        let _gdip = Session::start().unwrap();
        let cap = desktop();
        for shape in samples() {
            let out = compose(&cap, &cap.bounds(), std::slice::from_ref(&shape)).unwrap();
            let mut changed = 0;
            for (i, (a, b)) in out.pixels().iter().zip(cap.bright.pixels()).enumerate() {
                if (a ^ b) & 0xFFFFFF != 0 {
                    changed += 1;
                    let at = p(i as i32 % W, i as i32 / W);
                    assert!(shape.bounds().contains(at), "{:?} drew at {at:?}", shape.kind);
                }
            }
            assert!(changed > 50, "{:?} drew nothing", shape.kind);
        }
    }

    #[test]
    fn repainting_a_part_matches_a_full_repaint() {
        let _gdip = Session::start().unwrap();
        let shapes = samples();
        let scene = Scene { shapes: &shapes, ..scene(Some(Rect::new(310, 200, 950, 460)), 1.0) };
        let (cap, back) = render(&scene);
        let before = back.pixels().to_vec();
        for area in [Rect::new(400, 225, 470, 260), Rect::new(560, 260, 620, 330), Rect::new(300, 190, 360, 250)] {
            paint(&cap, &back, &area, &scene);
        }
        let differ = back.pixels().iter().zip(&before).filter(|(a, b)| (*a ^ *b) & 0xFFFFFF != 0).count();
        assert_eq!(differ, 0);
    }

    #[test]
    fn saved_picture_matches_the_screen() {
        let _gdip = Session::start().unwrap();
        let shapes = samples();
        let sel = Rect::new(310, 200, 950, 460);
        let (cap, back) = render(&Scene { shapes: &shapes, show_handles: false, ..scene(Some(sel), 1.0) });
        let out = compose(&cap, &sel, &shapes).unwrap();
        assert_eq!((out.width, out.height), (640, 260));
        save("composed.png", &out);
        for y in 0..260 {
            for x in 0..640 {
                let (a, b) = (out.pixels()[(y * 640 + x) as usize], back.pixels()[((y + 200) * W + x + 310) as usize]);
                assert_eq!(a & 0xFFFFFF, b & 0xFFFFFF, "{x},{y}");
            }
        }
    }

    #[test]
    fn hidden_areas_keep_nothing_of_the_original() {
        let _gdip = Session::start().unwrap();
        let cap = desktop();
        let concealed = cap.concealed.as_ref().unwrap().pixels();
        let area = Rect::new(400, 300, 520, 360);
        let shape = |tool, a, b, size| {
            let mut s = Shape::begin(tool, a, PALETTE[7], size);
            s.extend(b);
            s
        };
        // The stroke covers the checked area completely, away from its soft edge.
        let (a, b) = (p(area.l, area.t), p(area.r - 1, area.b - 1));
        let shapes = [
            shape(Tool::BlurBox, a, b, 3.0),
            shape(Tool::BlurBrush, p(area.l, 330), p(area.r, 330), 90.0),
            shape(Tool::Cover, a, b, 3.0),
        ];
        for s in shapes {
            let covers = matches!(s.kind, Kind::Cover(..));
            // Drawn on top of another shape, which must disappear too.
            let under = shape(Tool::Line, p(380, 330), p(540, 330), 8.0);
            let out = compose(&cap, &area, &[under, s]).unwrap();
            for y in 0..60 {
                for x in 0..120 {
                    let want = if covers { PALETTE[7] } else { concealed[((y + area.t) * W + x + area.l) as usize] };
                    assert_eq!(out.pixels()[(y * 120 + x) as usize] & 0xFFFFFF, want & 0xFFFFFF, "{x},{y}");
                }
            }
        }
    }

    /// A made-up document, so the pictures in the README never show anyone's real screen.
    fn demo_desktop() -> Capture {
        let s = Surface::new(W, H).unwrap();
        {
            let c = Canvas::on_dc(s.dc).unwrap();
            let (title, normal) = (Font::new(FONT, 26.0).unwrap(), Font::new(DRAW_FONT, 17.0).unwrap());
            let small = Font::new(DRAW_FONT, 13.0).unwrap();
            c.round_rect(-1.0, -1.0, W as f32 + 2.0, H as f32 + 2.0, 0.0, 0xFFC9D6EE);
            c.round_rect(60.0, 40.0, 1080.0, 620.0, 10.0, 0xFFFFFFFF);
            c.round_rect(60.0, 40.0, 1080.0, 40.0, 10.0, 0xFFE9EDF7);
            c.round_rect(60.0, 64.0, 1080.0, 16.0, 0.0, 0xFFE9EDF7);
            c.text("Garden club: spring plan", &small, 84.0, 51.0, 0xFF5B6380);
            c.text("Spring planting day", &title, 270.0, 150.0, 0xFF22263A);
            for (i, line) in [
                "Meet at the main gate at 10:00 on Saturday.",
                "Bring gloves, a small shovel and a bottle of water.",
                "Contact: sample.person@example.com",
                "Gate code: 0000-EXAMPLE",
            ]
            .iter()
            .enumerate()
            {
                c.text(line, &normal, 270.0, 205.0 + 34.0 * i as f32, 0xFF3B415A);
            }
            for (i, (name, share)) in [("Tomatoes", 0.9), ("Herbs", 0.6), ("Flowers", 0.75)].iter().enumerate() {
                let y = 385.0 + 42.0 * i as f32;
                c.text(name, &normal, 270.0, y, 0xFF3B415A);
                c.round_rect(370.0, y + 2.0, 330.0, 20.0, 5.0, 0xFFE9EDF7);
                c.round_rect(370.0, y + 2.0, 330.0 * share, 20.0, 5.0, 0xFF7FC8A0);
            }
            c.flush();
        }
        let mut capture = Capture::from_surface(Point::default(), s, 1).unwrap();
        capture.conceal(CONCEAL_BLOCK as usize);
        capture
    }

    /// `cargo test write_readme -- --ignored`
    #[test]
    #[ignore = "writes images/editor.png"]
    fn write_readme_editor() {
        let _gdip = Session::start().unwrap();
        text::set_for_test(Some(text::Language::English));
        let line = |tool, a: Point, b: Point, color, size| {
            let mut s = Shape::begin(tool, a, color, size);
            s.extend(b);
            s
        };
        let mut note = TextEdit::new(p(775, 335));
        "Most popular".encode_utf16().for_each(|u| {
            note.type_unit(u);
        });
        let shapes = [
            line(Tool::Marker, p(515, 217), p(610, 217), PALETTE[2], 24.0),
            line(Tool::BlurBox, p(334, 270), p(565, 302), 0, 3.0),
            line(Tool::Cover, p(352, 306), p(500, 332), PALETTE[7], 3.0),
            line(Tool::Rectangle, p(260, 378), p(715, 418), PALETTE[0], 3.0),
            line(Tool::Arrow, p(790, 365), p(722, 395), PALETTE[0], 4.0),
            note.shape(PALETTE[0], 20.0),
        ];
        let sel = Rect::new(235, 125, 925, 530);
        let layout = layout_for(&sel, 1.0, false);
        let scene = Scene {
            shapes: &shapes,
            layout: Some(&layout),
            tool: Some(Tool::Arrow),
            hover: Some(Target::Button(Button::Save)),
            ..scene(Some(sel), 1.0)
        };
        let capture = demo_desktop();
        let back = Surface::new(W, H).unwrap();
        paint(&capture, &back, &capture.bounds(), &scene);
        save("../../images/editor.png", &back);
        text::set_for_test(None);
    }

    /// Rebuilds the icon file after a change to `draw_app_icon`:
    /// `cargo test write_icon_file -- --ignored`
    #[test]
    #[ignore = "writes assets/hazeshot.ico"]
    fn write_icon_file() {
        let _gdip = Session::start().unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let sizes = [16, 20, 24, 32, 40, 48, 64, 256];
        let images = sizes.map(|size| crate::gdip::draw_png(size, draw_app_icon).unwrap());
        let mut file = vec![0, 0, 1, 0, sizes.len() as u8, 0];
        let mut at = 6 + 16 * sizes.len();
        for (size, image) in sizes.iter().zip(&images) {
            // 256 is stored as 0.
            file.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
            file.extend((image.len() as u32).to_le_bytes());
            file.extend((at as u32).to_le_bytes());
            at += image.len();
        }
        file.extend(images.concat());
        std::fs::create_dir_all(root.join("assets")).unwrap();
        std::fs::write(root.join("assets/hazeshot.ico"), file).unwrap();
    }

    #[test]
    fn previews() {
        let _gdip = Session::start().unwrap();
        let shapes = samples();
        let sel = Rect::new(310, 200, 950, 560);
        let layout = layout_for(&sel, 1.0, false);
        let base = Scene { shapes: &shapes, layout: Some(&layout), tool: Some(Tool::Arrow), ..scene(Some(sel), 1.0) };
        save("tools.png", &render(&Scene { hover: Some(Target::Button(Button::Copy)), ..base }).1);

        let mut edit = TextEdit::new(p(420, 300));
        "Typing\rtwo lines".encode_utf16().for_each(|u| {
            edit.type_unit(u);
        });
        let typed = edit.shape(PALETTE[5], 36.0);
        let sel = Rect::new(330, 60, 900, 520);
        let layout = layout_for(&sel, 1.5, true);
        let scaled = Scene {
            layout: Some(&layout),
            tool: Some(Tool::Text),
            edit: Some((&edit, &typed)),
            color: PALETTE[5],
            hover: Some(Target::Swatch(7)),
            ..scene(Some(sel), 1.5)
        };
        save("palette.png", &render(&scaled).1);
        save("hint.png", &render(&Scene { cursor: p(300, 200), ..scene(None, 1.0) }).1);
        assert!(!make_icon(16, draw_app_icon).is_null());
    }
}
