//! What the user draws: shapes, text being typed and undo history. No Windows calls.

use crate::geometry::{Point, Rect};
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Pen,
    Line,
    Arrow,
    Rectangle,
    Ellipse,
    Marker,
    Text,
    BlurBrush,
    BlurBox,
    /// A filled box: the only tool that leaves nothing of the original.
    Cover,
}

impl Tool {
    /// Whether the tool shows the concealed picture.
    pub fn blurs(self) -> bool {
        matches!(self, Tool::BlurBrush | Tool::BlurBox)
    }

    /// Whether the mouse draws with a round tip of the current thickness.
    pub fn has_tip(self) -> bool {
        !matches!(self, Tool::Text | Tool::BlurBox | Tool::Cover)
    }
}

/// Color and thickness, kept between captures while the app runs.
#[derive(Clone, Copy)]
pub struct Style {
    level: i32,
    color: u32,
    marker_color: u32,
    cover_color: u32,
}

impl Style {
    pub const DEFAULT: Style = Style { level: 0, color: theme::PALETTE[0], marker_color: theme::PALETTE[2], cover_color: theme::PALETTE[7] };
    const MAX_LEVEL: i32 = 10;

    /// Returns whether anything changed.
    pub fn change_level(&mut self, by: i32) -> bool {
        let old = self.level;
        self.level = (old + by).clamp(0, Self::MAX_LEVEL);
        self.level != old
    }

    /// Stroke width (font size for text) in 96-DPI pixels.
    pub fn size(&self, tool: Tool) -> f32 {
        (match tool {
            Tool::Marker => 16 + 2 * self.level,
            Tool::Text => 16 + 4 * self.level,
            Tool::BlurBrush => 24 + 4 * self.level,
            _ => 3 + 2 * self.level,
        }) as f32
    }

    pub fn color(&self, tool: Option<Tool>) -> u32 {
        match tool {
            Some(Tool::Marker) => self.marker_color,
            Some(Tool::Cover) => self.cover_color,
            _ => self.color,
        }
    }

    pub fn set_color(&mut self, tool: Option<Tool>, color: u32) {
        let target = match tool {
            Some(Tool::Marker) => &mut self.marker_color,
            Some(Tool::Cover) => &mut self.cover_color,
            _ => &mut self.color,
        };
        *target = 0xFF00_0000 | color;
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Stroke(Vec<Point>),
    Line(Point, Point),
    Arrow(Point, Point),
    Rectangle(Point, Point),
    Ellipse(Point, Point),
    Text(Point, String),
    BlurStroke(Vec<Point>),
    BlurBox(Point, Point),
    Cover(Point, Point),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    /// 0xAARRGGBB. The marker is see-through.
    pub color: u32,
    pub size: f32,
}

impl Shape {
    pub fn begin(tool: Tool, p: Point, color: u32, size: f32) -> Shape {
        let kind = match tool {
            Tool::Pen | Tool::Marker => Kind::Stroke(vec![p]),
            Tool::Line => Kind::Line(p, p),
            Tool::Arrow => Kind::Arrow(p, p),
            Tool::Rectangle => Kind::Rectangle(p, p),
            Tool::Ellipse => Kind::Ellipse(p, p),
            Tool::Text => Kind::Text(p, String::new()),
            Tool::BlurBrush => Kind::BlurStroke(vec![p]),
            Tool::BlurBox => Kind::BlurBox(p, p),
            Tool::Cover => Kind::Cover(p, p),
        };
        let color = if tool == Tool::Marker { (color & 0x00FF_FFFF) | theme::MARKER_ALPHA } else { color };
        Shape { kind, color, size }
    }

    /// Follows the mouse and returns the area that needs repainting.
    pub fn extend(&mut self, p: Point) -> Rect {
        let before = self.bounds();
        match &mut self.kind {
            Kind::Stroke(points) | Kind::BlurStroke(points) => {
                let last = *points.last().unwrap();
                if last != p {
                    points.push(p);
                }
                return self.padded(Rect::from_corners(last, p));
            }
            Kind::Line(_, b)
            | Kind::Arrow(_, b)
            | Kind::Rectangle(_, b)
            | Kind::Ellipse(_, b)
            | Kind::BlurBox(_, b)
            | Kind::Cover(_, b) => *b = p,
            Kind::Text(..) => {}
        }
        before.union(&self.bounds())
    }

    /// False for shapes too small to be intentional.
    pub fn is_worth_keeping(&self) -> bool {
        match &self.kind {
            Kind::Stroke(_) | Kind::BlurStroke(_) => true,
            Kind::Line(a, b)
            | Kind::Arrow(a, b)
            | Kind::Rectangle(a, b)
            | Kind::Ellipse(a, b)
            | Kind::BlurBox(a, b)
            | Kind::Cover(a, b) => {
                (a.x - b.x).abs() >= 3 || (a.y - b.y).abs() >= 3
            }
            Kind::Text(_, t) => !t.trim().is_empty(),
        }
    }

    fn padded(&self, r: Rect) -> Rect {
        // Arrow heads are the widest decoration around a line.
        let pad = match self.kind {
            Kind::Arrow(..) => self.size * ARROW_HALF_WIDTH + 4.0,
            _ => self.size / 2.0 + 3.0,
        }
        .ceil() as i32;
        r.inflate(pad, pad)
    }

    /// Area that certainly contains the shape. Generous for text.
    pub fn bounds(&self) -> Rect {
        match &self.kind {
            Kind::Stroke(points) | Kind::BlurStroke(points) => {
                let first = Rect::from_corners(points[0], points[0]);
                self.padded(points.iter().fold(first, |r, p| r.union(&Rect::from_corners(*p, *p))))
            }
            Kind::Line(a, b)
            | Kind::Arrow(a, b)
            | Kind::Rectangle(a, b)
            | Kind::Ellipse(a, b)
            | Kind::BlurBox(a, b)
            | Kind::Cover(a, b) => {
                self.padded(Rect::from_corners(*a, *b))
            }
            Kind::Text(at, text) => {
                let longest = text.split('\n').map(|l| l.chars().count()).max().unwrap_or(0) as f32;
                let lines = text.split('\n').count() as f32;
                let (w, h) = (longest * self.size * 1.5, lines * self.size * LINE_HEIGHT);
                let pad = self.size.ceil() as i32;
                Rect::new(at.x, at.y, at.x + w.ceil() as i32, at.y + h.ceil() as i32).inflate(pad, pad)
            }
        }
    }
}

/// Text line spacing, relative to the font size.
pub const LINE_HEIGHT: f32 = 1.35;
const ARROW_HALF_WIDTH: f32 = 2.2;

/// Shaft end and the three corners of an arrow head, scaled down on short arrows.
pub fn arrow_head(a: (f32, f32), b: (f32, f32), width: f32) -> ((f32, f32), [(f32, f32); 3]) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy).max(0.001);
    let (ux, uy) = (dx / length, dy / length);
    let head = (width * 5.0).min(length);
    let half = head / 5.0 * ARROW_HALF_WIDTH;
    let base = (b.0 - ux * head, b.1 - uy * head);
    // The shaft stops inside the head so its square end never pokes out of the tip.
    let shaft = (b.0 - ux * head * 0.8, b.1 - uy * head * 0.8);
    (shaft, [b, (base.0 - uy * half, base.1 + ux * half), (base.0 + uy * half, base.1 - ux * half)])
}

/// Finished shapes plus undo history.
#[derive(Default)]
pub struct Drawing {
    pub shapes: Vec<Shape>,
    undone: Vec<Shape>,
}

impl Drawing {
    pub fn add(&mut self, shape: Shape) {
        self.shapes.push(shape);
        self.undone.clear();
    }

    pub fn undo(&mut self) -> bool {
        self.shapes.pop().map(|s| self.undone.push(s)).is_some()
    }

    pub fn redo(&mut self) -> bool {
        self.undone.pop().map(|s| self.shapes.push(s)).is_some()
    }

    pub fn can_undo(&self) -> bool {
        !self.shapes.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }
}

/// Text that is still being typed.
pub struct TextEdit {
    pub at: Point,
    text: Vec<char>,
    caret: usize,
    /// First half of a character that arrives in two messages, such as a musical symbol.
    high: Option<u16>,
}

#[derive(Clone, Copy)]
pub enum Caret {
    Left,
    Right,
    LineStart,
    LineEnd,
}

impl TextEdit {
    pub fn new(at: Point) -> TextEdit {
        TextEdit { at, text: Vec::new(), caret: 0, high: None }
    }

    /// Handles one UTF-16 unit from the keyboard. Returns whether the text changed.
    pub fn type_unit(&mut self, unit: u16) -> bool {
        match unit {
            8 => {
                if self.caret == 0 {
                    return false;
                }
                self.caret -= 1;
                self.text.remove(self.caret);
                return true;
            }
            13 => return self.insert('\n'),
            0..32 | 127 => return false,
            0xD800..0xDC00 => {
                self.high = Some(unit);
                return false;
            }
            _ => {}
        }
        let units = [self.high.take().unwrap_or(0), unit];
        let units = if units[0] == 0 { &units[1..] } else { &units[..] };
        match char::decode_utf16(units.iter().copied()).next() {
            Some(Ok(c)) => self.insert(c),
            _ => false,
        }
    }

    fn insert(&mut self, c: char) -> bool {
        self.text.insert(self.caret, c);
        self.caret += 1;
        true
    }

    pub fn delete(&mut self) {
        if self.caret < self.text.len() {
            self.text.remove(self.caret);
        }
    }

    pub fn move_caret(&mut self, to: Caret) {
        self.caret = match to {
            Caret::Left => self.caret.saturating_sub(1),
            Caret::Right => (self.caret + 1).min(self.text.len()),
            Caret::LineStart => self.text[..self.caret].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1),
            Caret::LineEnd => {
                self.text[self.caret..].iter().position(|&c| c == '\n').map_or(self.text.len(), |i| self.caret + i)
            }
        };
    }

    /// Line number of the caret and the text before it on that line.
    pub fn caret_position(&self) -> (usize, String) {
        let before: String = self.text[..self.caret].iter().collect();
        let line = before.matches('\n').count();
        (line, before.rsplit('\n').next().unwrap_or("").to_string())
    }

    pub fn shape(&self, color: u32, size: f32) -> Shape {
        Shape { kind: Kind::Text(self.at, self.text.iter().collect()), color, size }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    fn typed(s: &str) -> TextEdit {
        let mut t = TextEdit::new(p(0, 0));
        s.encode_utf16().for_each(|u| {
            t.type_unit(u);
        });
        t
    }

    fn text_of(t: &TextEdit) -> String {
        t.text.iter().collect()
    }

    #[test]
    fn sizes_grow_with_the_level() {
        let mut s = Style::DEFAULT;
        assert_eq!((s.size(Tool::Pen), s.size(Tool::Marker), s.size(Tool::Text)), (3.0, 16.0, 16.0));
        assert!(!s.change_level(-1));
        for _ in 0..20 {
            s.change_level(1);
        }
        assert_eq!((s.size(Tool::Pen), s.size(Tool::Marker), s.size(Tool::Text)), (23.0, 36.0, 56.0));
    }

    #[test]
    fn marker_has_its_own_color() {
        let mut s = Style::DEFAULT;
        s.set_color(Some(Tool::Marker), 0x112233);
        assert_eq!(s.color(Some(Tool::Marker)), 0xFF112233);
        assert_eq!(s.color(Some(Tool::Pen)), Style::DEFAULT.color);
    }

    #[test]
    fn cover_starts_dark_and_is_always_opaque() {
        let mut s = Style::DEFAULT;
        assert_eq!(s.color(Some(Tool::Cover)), theme::PALETTE[7]);
        s.set_color(Some(Tool::Cover), 0x112233);
        assert_eq!(Shape::begin(Tool::Cover, p(0, 0), s.color(Some(Tool::Cover)), 3.0).color >> 24, 0xFF);
        assert_eq!(s.color(Some(Tool::Pen)), Style::DEFAULT.color);
    }

    #[test]
    fn undo_redo_and_a_new_shape_clears_redo() {
        let mut d = Drawing::default();
        let shape = |n| Shape::begin(Tool::Pen, p(n, n), 0, 3.0);
        d.add(shape(1));
        d.add(shape(2));
        assert!(d.undo() && d.can_redo());
        assert!(d.redo() && d.shapes.len() == 2 && !d.can_redo());
        d.undo();
        d.add(shape(3));
        assert!(!d.redo());
        assert!(d.undo() && d.undo() && !d.undo());
    }

    #[test]
    fn typing_turkish_and_two_unit_characters() {
        let mut t = typed("\u{0131}\u{015f}\u{0131}k \u{1D11E}");
        assert_eq!(text_of(&t), "\u{0131}\u{015f}\u{0131}k \u{1D11E}");
        t.type_unit(8);
        t.type_unit(8);
        assert_eq!(text_of(&t), "\u{0131}\u{015f}\u{0131}k");
        t.move_caret(Caret::LineStart);
        t.delete();
        t.type_unit(b'I' as u16);
        assert_eq!(text_of(&t), "I\u{015f}\u{0131}k");
        assert!(!t.type_unit(3) && !t.type_unit(127), "Ctrl combinations are not text");
    }

    #[test]
    fn caret_works_across_lines() {
        let mut t = typed("ab\rcd");
        assert_eq!(t.caret_position(), (1, "cd".into()));
        t.move_caret(Caret::LineStart);
        assert_eq!(t.caret_position(), (1, "".into()));
        t.move_caret(Caret::Left);
        assert_eq!(t.caret_position(), (0, "ab".into()));
        t.move_caret(Caret::LineStart);
        t.move_caret(Caret::LineEnd);
        assert_eq!(t.caret_position(), (0, "ab".into()));
        t.move_caret(Caret::Right);
        t.type_unit(8);
        assert_eq!(text_of(&t), "abcd");
    }

    #[test]
    fn accidental_clicks_are_dropped() {
        let mut s = Shape::begin(Tool::Rectangle, p(5, 5), 0, 3.0);
        assert!(!s.is_worth_keeping());
        s.extend(p(9, 5));
        assert!(s.is_worth_keeping());
        assert!(!typed("  ").shape(0, 16.0).is_worth_keeping());
        assert!(Shape::begin(Tool::Pen, p(1, 1), 0, 3.0).is_worth_keeping(), "a dot is fine");
    }

    #[test]
    fn short_arrow_head_never_passes_its_start() {
        let (_, corners) = arrow_head((0.0, 0.0), (4.0, 0.0), 10.0);
        assert!(corners.iter().all(|c| c.0 >= -0.001 && c.0 <= 4.001));
        arrow_head((1.0, 1.0), (1.0, 1.0), 3.0);
    }
}
