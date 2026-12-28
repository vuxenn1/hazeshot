//! Places the toolbars and the color palette around the selection. No Windows calls.

use crate::drawing::Tool;
use crate::geometry::{Point, Rect};
use crate::theme::{CUSTOM_SWATCH, PALETTE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Tool(Tool),
    Color,
    Undo,
    Redo,
    Copy,
    Save,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Button(Button),
    /// Index into the palette; [`CUSTOM_SWATCH`] opens the color dialog.
    Swatch(usize),
    /// The panel background: blocks drawing but does nothing.
    Panel,
}

const DRAW: [Option<Button>; 15] = [
    Some(Button::Tool(Tool::Pen)),
    Some(Button::Tool(Tool::Line)),
    Some(Button::Tool(Tool::Arrow)),
    Some(Button::Tool(Tool::Rectangle)),
    Some(Button::Tool(Tool::Ellipse)),
    Some(Button::Tool(Tool::Marker)),
    Some(Button::Tool(Tool::Text)),
    None, // separator
    Some(Button::Tool(Tool::BlurBrush)),
    Some(Button::Tool(Tool::BlurBox)),
    Some(Button::Tool(Tool::Cover)),
    None,
    Some(Button::Color),
    Some(Button::Undo),
    Some(Button::Redo),
];
const ACTIONS: [Option<Button>; 4] = [Some(Button::Copy), Some(Button::Save), None, Some(Button::Close)];

const BUTTON: f32 = 26.0;
const SEPARATOR: f32 = 9.0;
const PADDING: f32 = 2.0;
/// Leaves room for the resize handles.
const GAP: f32 = 12.0;
const MARGIN: f32 = 4.0;
const SWATCH: f32 = 30.0;
const COLUMNS: usize = 5;

pub struct Palette {
    pub panel: Rect,
    pub swatches: Vec<Rect>,
}

pub struct Layout {
    pub scale: f32,
    pub draw_bar: Rect,
    pub action_bar: Rect,
    pub buttons: Vec<(Button, Rect)>,
    pub separators: Vec<Rect>,
    pub palette: Option<Palette>,
}

fn length(items: &[Option<Button>], px: impl Fn(f32) -> i32) -> i32 {
    px(PADDING) * 2 + items.iter().map(|i| px(if i.is_some() { BUTTON } else { SEPARATOR })).sum::<i32>()
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    !a.intersect(b).is_empty()
}

impl Layout {
    /// `label` is the size label, avoided when there is any other choice.
    pub fn new(sel: &Rect, monitor: &Rect, scale: f32, label: &Rect, palette_open: bool) -> Layout {
        let px = |v: f32| (v * scale).round() as i32;
        let gap = px(GAP);
        let thickness = px(BUTTON) + px(PADDING) * 2;
        let room = monitor.inflate(-px(MARGIN), -px(MARGIN));
        let inside = |r: &Rect| r.intersect(&room) == *r;
        let at = |x: i32, y: i32, w: i32, h: i32| Rect::new(x, y, x + w, y + h);
        let fit = |v: i32, len: i32, lo: i32, hi: i32| v.min(hi - len).max(lo);

        let (dw, dh) = (thickness, length(&DRAW, px));
        let dy = fit(sel.b - dh, dh, room.t, room.b);
        let draw_bar = [sel.r + gap, sel.l - gap - dw, sel.r - gap - dw]
            .into_iter()
            .map(|x| at(x, dy, dw, dh))
            .find(inside)
            .unwrap_or_else(|| at(fit(sel.r + gap, dw, room.l, room.r), dy, dw, dh));

        let (aw, ah) = (length(&ACTIONS, px), thickness);
        let columns = [fit(sel.r - aw, aw, room.l, room.r), draw_bar.l - gap - aw, draw_bar.r + gap];
        let rows = [sel.b + gap, sel.t - gap - ah, sel.b - gap - ah];
        let corners = [(room.l, room.t), (room.r - aw, room.t), (room.l, room.b - ah), (room.r - aw, room.b - ah)];
        let spots: Vec<Rect> = rows
            .iter()
            .flat_map(|&y| columns.iter().map(move |&x| (x, y)))
            .chain(corners)
            .map(|(x, y)| at(x, y, aw, ah))
            .filter(|r| inside(r) && !overlaps(r, &draw_bar))
            .collect();
        let action_bar = spots
            .iter()
            .find(|r| !overlaps(r, label))
            .or(spots.first())
            .copied()
            .unwrap_or_else(|| at(room.l, room.t, aw, ah));

        let mut layout =
            Layout { scale, draw_bar, action_bar, buttons: Vec::new(), separators: Vec::new(), palette: None };
        layout.fill(&DRAW, draw_bar, true, px);
        layout.fill(&ACTIONS, action_bar, false, px);
        if palette_open {
            let cell = px(SWATCH);
            let pad = px(6.0);
            let count = PALETTE.len() + 1;
            let (w, h) = (cell * COLUMNS as i32 + pad * 2, cell * count.div_ceil(COLUMNS) as i32 + pad * 2);
            let button = layout.rect_of(Button::Color);
            let y = fit((button.t + button.b - h) / 2, h, room.t, room.b);
            let left = at(draw_bar.l - px(8.0) - w, y, w, h);
            let panel = if inside(&left) { left } else { at(draw_bar.r + px(8.0), y, w, h) };
            let swatches = (0..count as i32)
                .map(|i| at(panel.l + pad + i % COLUMNS as i32 * cell, panel.t + pad + i / COLUMNS as i32 * cell, cell, cell))
                .collect();
            layout.palette = Some(Palette { panel, swatches });
        }
        layout
    }

    fn fill(&mut self, items: &[Option<Button>], bar: Rect, vertical: bool, px: impl Fn(f32) -> i32) {
        let pad = px(PADDING);
        let mut offset = pad;
        for item in items {
            let len = px(if item.is_some() { BUTTON } else { SEPARATOR });
            let cell = if vertical {
                Rect::new(bar.l + pad, bar.t + offset, bar.r - pad, bar.t + offset + len)
            } else {
                Rect::new(bar.l + offset, bar.t + pad, bar.l + offset + len, bar.b - pad)
            };
            match item {
                Some(b) => self.buttons.push((*b, cell)),
                None => self.separators.push(cell),
            }
            offset += len;
        }
    }

    pub fn rect_of(&self, button: Button) -> Rect {
        self.buttons.iter().find(|(b, _)| *b == button).map(|(_, r)| *r).unwrap_or_default()
    }

    pub fn hit(&self, p: Point) -> Option<Target> {
        if let Some(palette) = &self.palette {
            if let Some(i) = palette.swatches.iter().position(|r| r.contains(p)) {
                return Some(Target::Swatch(i.min(CUSTOM_SWATCH)));
            }
            if palette.panel.contains(p) {
                return Some(Target::Panel);
            }
        }
        if let Some((b, _)) = self.buttons.iter().find(|(_, r)| r.contains(p)) {
            return Some(Target::Button(*b));
        }
        (self.draw_bar.contains(p) || self.action_bar.contains(p)).then_some(Target::Panel)
    }

    /// Contains both bars, the palette and any tooltip.
    pub fn area(&self) -> Rect {
        let px = |v: f32| (v * self.scale).ceil() as i32;
        let bars = self.draw_bar.inflate(px(200.0), px(8.0)).union(&self.action_bar.inflate(px(100.0), px(48.0)));
        self.palette.as_ref().map_or(bars, |p| bars.union(&p.panel.inflate(px(6.0), px(6.0))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_always_fit_and_never_overlap() {
        for (monitor, scale) in [
            (Rect::new(0, 0, 1920, 1080), 1.0),
            (Rect::new(1920, 0, 3840, 1200), 1.25),
            (Rect::new(0, 0, 1366, 768), 1.5),
            (Rect::new(-2560, -300, 0, 1140), 2.0),
        ] {
            let (w, h) = (monitor.width(), monitor.height());
            let xs: Vec<i32> = (0..=12).map(|i| monitor.l + w * i / 12).collect();
            let ys: Vec<i32> = (0..=12).map(|i| monitor.t + h * i / 12).collect();
            for (i, &l) in xs.iter().enumerate() {
                for (j, &t) in ys.iter().enumerate() {
                    for r in xs[i..].iter().map(|r| (*r).max(l + 1)) {
                        for b in ys[j..].iter().map(|b| (*b).max(t + 1)) {
                            let sel = Rect::new(l, t, r, b).intersect(&monitor);
                            if sel.is_empty() {
                                continue;
                            }
                            let label = Rect::new(sel.l, sel.t - 38, sel.l + 110, sel.t - 10);
                            let y = Layout::new(&sel, &monitor, scale, &label, true);
                            let palette = y.palette.as_ref().unwrap().panel;
                            for bar in [y.draw_bar, y.action_bar, palette] {
                                assert_eq!(bar.intersect(&monitor), bar, "{sel:?} at {scale}");
                            }
                            assert!(!overlaps(&y.draw_bar, &y.action_bar), "{sel:?} at {scale}");
                            assert!(!overlaps(&y.draw_bar, &palette), "{sel:?} at {scale}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn usual_place_is_right_and_below() {
        let sel = Rect::new(300, 200, 1000, 700);
        let y = Layout::new(&sel, &Rect::new(0, 0, 1920, 1080), 1.0, &Rect::default(), false);
        assert!(y.draw_bar.l > sel.r && y.draw_bar.b == sel.b);
        assert!(y.action_bar.t > sel.b && y.action_bar.r == sel.r);
    }

    #[test]
    fn every_button_can_be_hit() {
        let sel = Rect::new(300, 200, 1000, 700);
        let y = Layout::new(&sel, &Rect::new(0, 0, 1920, 1080), 1.0, &Rect::default(), true);
        assert_eq!(y.buttons.len(), 16);
        for (b, r) in &y.buttons {
            let hit = y.hit(Point { x: (r.l + r.r) / 2, y: (r.t + r.b) / 2 });
            assert_eq!(hit, Some(Target::Button(*b)));
        }
        let last = y.palette.as_ref().unwrap().swatches[CUSTOM_SWATCH];
        assert_eq!(y.hit(Point { x: last.l + 3, y: last.t + 3 }), Some(Target::Swatch(CUSTOM_SWATCH)));
        assert_eq!(y.hit(Point { x: 400, y: 300 }), None);
    }
}
