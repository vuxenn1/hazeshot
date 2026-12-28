//! Pure selection geometry. No Windows calls, so everything here is unit tested.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// Half-open rectangle: `r` and `b` are one past the last pixel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { l, t, r, b }
    }

    /// Rectangle covering both corner pixels, in any order.
    pub fn from_corners(a: Point, b: Point) -> Self {
        Self::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x) + 1, a.y.max(b.y) + 1)
    }

    pub fn width(&self) -> i32 {
        self.r - self.l
    }

    pub fn height(&self) -> i32 {
        self.b - self.t
    }

    pub fn is_empty(&self) -> bool {
        self.r <= self.l || self.b <= self.t
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.l && p.x < self.r && p.y >= self.t && p.y < self.b
    }

    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect::new(self.l.max(o.l), self.t.max(o.t), self.r.min(o.r), self.b.min(o.b));
        if r.is_empty() { Rect::default() } else { r }
    }

    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect::new(self.l.min(o.l), self.t.min(o.t), self.r.max(o.r), self.b.max(o.b))
    }

    pub fn inflate(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.l - dx, self.t - dy, self.r + dx, self.b + dy)
    }

    /// Moves the rectangle, stopping at the edges of `bounds` without resizing it.
    pub fn moved(&self, dx: i32, dy: i32, bounds: &Rect) -> Rect {
        let dx = dx.min(bounds.r - self.r).max(bounds.l - self.l);
        let dy = dy.min(bounds.b - self.b).max(bounds.t - self.t);
        Rect::new(self.l + dx, self.t + dy, self.r + dx, self.b + dy)
    }

    /// Drags one handle. Crossing the opposite edge flips the rectangle.
    pub fn resized(&self, h: Handle, dx: i32, dy: i32, bounds: &Rect) -> Rect {
        let (hx, hy) = h.direction();
        let (mut l, mut t, mut r, mut b) = (self.l, self.t, self.r, self.b);
        match hx {
            -1 => l += dx,
            1 => r += dx,
            _ => {}
        }
        match hy {
            -1 => t += dy,
            1 => b += dy,
            _ => {}
        }
        if l > r {
            std::mem::swap(&mut l, &mut r);
        }
        if t > b {
            std::mem::swap(&mut t, &mut b);
        }
        l = l.clamp(bounds.l, bounds.r - 1);
        t = t.clamp(bounds.t, bounds.b - 1);
        Rect::new(l, t, r.clamp(l + 1, bounds.r), b.clamp(t + 1, bounds.b))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    NorthWest,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
}

impl Handle {
    /// Corners come first so they win over edges on tiny selections.
    pub const ALL: [Handle; 8] = [
        Handle::SouthEast,
        Handle::NorthWest,
        Handle::NorthEast,
        Handle::SouthWest,
        Handle::North,
        Handle::East,
        Handle::South,
        Handle::West,
    ];

    pub fn direction(self) -> (i32, i32) {
        match self {
            Handle::NorthWest => (-1, -1),
            Handle::North => (0, -1),
            Handle::NorthEast => (1, -1),
            Handle::East => (1, 0),
            Handle::SouthEast => (1, 1),
            Handle::South => (0, 1),
            Handle::SouthWest => (-1, 1),
            Handle::West => (-1, 0),
        }
    }

    pub fn position(self, s: &Rect) -> Point {
        let (x, y) = self.direction();
        let pick = |d: i32, lo: i32, hi: i32| match d {
            -1 => lo,
            1 => hi,
            _ => lo + (hi - lo) / 2,
        };
        Point { x: pick(x, s.l, s.r), y: pick(y, s.t, s.b) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Handle(Handle),
    Inside,
    Outside,
}

/// Finds what is under `p`. `radius` is the grab distance around handles and edges.
pub fn hit_test(s: &Rect, p: Point, radius: i32) -> Hit {
    for h in Handle::ALL {
        let c = h.position(s);
        if (p.x - c.x).abs() <= radius && (p.y - c.y).abs() <= radius {
            // Keep the middle of a tiny selection movable.
            let tiny = s.width() < radius * 3 || s.height() < radius * 3;
            if !(tiny && s.inflate(-1, -1).contains(p)) {
                return Hit::Handle(h);
            }
        }
    }
    let grip = (radius / 2).max(2);
    if s.inflate(grip, grip).contains(p) && !s.inflate(-grip, -grip).contains(p) && !s.contains(p) {
        let edge = if p.y < s.t {
            Handle::North
        } else if p.y >= s.b {
            Handle::South
        } else if p.x < s.l {
            Handle::West
        } else {
            Handle::East
        };
        return Hit::Handle(edge);
    }
    if s.contains(p) { Hit::Inside } else { Hit::Outside }
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: Rect = Rect { l: 0, t: 0, r: 1000, b: 800 };

    fn p(x: i32, y: i32) -> Point {
        Point { x, y }
    }

    #[test]
    fn corners_work_in_any_direction() {
        let want = Rect::new(10, 20, 31, 41);
        assert_eq!(Rect::from_corners(p(10, 20), p(30, 40)), want);
        assert_eq!(Rect::from_corners(p(30, 40), p(10, 20)), want);
        assert_eq!(Rect::from_corners(p(30, 20), p(10, 40)), want);
    }

    #[test]
    fn drag_to_screen_edges_covers_every_pixel() {
        assert_eq!(Rect::from_corners(p(0, 0), p(999, 799)), B);
    }

    #[test]
    fn move_keeps_size_at_edges() {
        let s = Rect::new(10, 10, 110, 60);
        assert_eq!(s.moved(-50, 5000, &B), Rect::new(0, 750, 100, 800));
        assert_eq!(s.moved(1, 0, &B), Rect::new(11, 10, 111, 60));
    }

    #[test]
    fn resize_moves_only_the_dragged_edges() {
        let s = Rect::new(100, 100, 200, 200);
        assert_eq!(s.resized(Handle::SouthEast, 5, 7, &B), Rect::new(100, 100, 205, 207));
        assert_eq!(s.resized(Handle::North, 50, -10, &B), Rect::new(100, 90, 200, 200));
    }

    #[test]
    fn resize_flips_and_clamps() {
        let s = Rect::new(100, 100, 200, 200);
        assert_eq!(s.resized(Handle::East, -150, 0, &B), Rect::new(50, 100, 100, 200));
        assert_eq!(s.resized(Handle::SouthEast, 9999, 9999, &B), Rect::new(100, 100, 1000, 800));
        assert_eq!(s.resized(Handle::East, -100, 0, &B).width(), 1);
    }

    #[test]
    fn resize_never_leaves_an_empty_or_outside_selection() {
        let s = Rect::new(990, 790, 1000, 800);
        for h in Handle::ALL {
            for d in [-5000, -10, -1, 0, 1, 10, 5000] {
                let r = s.resized(h, d, d, &B);
                assert!(!r.is_empty() && r.intersect(&B) == r, "{h:?} {d} {r:?}");
            }
        }
    }

    #[test]
    fn hit_testing() {
        let s = Rect::new(100, 100, 300, 300);
        assert_eq!(hit_test(&s, p(101, 99), 8), Hit::Handle(Handle::NorthWest));
        assert_eq!(hit_test(&s, p(300, 200), 8), Hit::Handle(Handle::East));
        assert_eq!(hit_test(&s, p(150, 97), 8), Hit::Handle(Handle::North));
        assert_eq!(hit_test(&s, p(200, 180), 8), Hit::Inside);
        assert_eq!(hit_test(&s, p(50, 50), 8), Hit::Outside);
        assert_eq!(hit_test(&Rect::new(100, 100, 110, 110), p(105, 105), 8), Hit::Inside);
    }
}
