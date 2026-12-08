//! Persegi sederhana dalam piksel fisik.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct R {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl R {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> R {
        R { l, t, r, b }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn is_empty(&self) -> bool {
        self.w() <= 0 || self.h() <= 0
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.l && x < self.r && y >= self.t && y < self.b
    }
    pub fn contains_rect(&self, o: &R) -> bool {
        o.l >= self.l && o.r <= self.r && o.t >= self.t && o.b <= self.b
    }
    pub fn inter(&self, o: &R) -> R {
        let r = R::new(self.l.max(o.l), self.t.max(o.t), self.r.min(o.r), self.b.min(o.b));
        if r.is_empty() {
            R::default()
        } else {
            r
        }
    }
    pub fn union(&self, o: &R) -> R {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        R::new(self.l.min(o.l), self.t.min(o.t), self.r.max(o.r), self.b.max(o.b))
    }
    pub fn inset(&self, dx: i32, dy: i32) -> R {
        R::new(self.l + dx, self.t + dy, self.r - dx, self.b - dy)
    }
    pub fn offset(&self, dx: i32, dy: i32) -> R {
        R::new(self.l + dx, self.t + dy, self.r + dx, self.b + dy)
    }
}
