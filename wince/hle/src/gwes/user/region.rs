//! Update regions as a list of non-overlapping rectangles.

use crate::gwes::Rect;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RectList {
    pub rects: Vec<Rect>,
}

/// Parts of `a` not covered by `b` (up to four rectangles).
pub fn subtract(a: &Rect, b: &Rect) -> Vec<Rect> {
    let i = a.intersect(b);
    if i.is_empty() {
        return vec![*a];
    }
    let mut out = Vec::new();
    if a.top < i.top {
        out.push(Rect::new(a.left, a.top, a.right, i.top));
    }
    if i.bottom < a.bottom {
        out.push(Rect::new(a.left, i.bottom, a.right, a.bottom));
    }
    if a.left < i.left {
        out.push(Rect::new(a.left, i.top, i.left, i.bottom));
    }
    if i.right < a.right {
        out.push(Rect::new(i.right, i.top, a.right, i.bottom));
    }
    out
}

/// Above this many rectangles the list collapses into its bounding box.
const MAX_RECTS: usize = 32;

impl RectList {
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }
    pub fn clear(&mut self) {
        self.rects.clear();
    }
    pub fn bounds(&self) -> Rect {
        self.rects.iter().fold(Rect::default(), |acc, r| acc.union(r))
    }
    /// Adds `r`, keeping the rectangles disjoint.
    pub fn add(&mut self, r: Rect) {
        if r.is_empty() {
            return;
        }
        let mut pieces = vec![r];
        for have in &self.rects {
            pieces = pieces.iter().flat_map(|p| subtract(p, have)).collect();
            if pieces.is_empty() {
                return;
            }
        }
        self.rects.extend(pieces);
        if self.rects.len() > MAX_RECTS {
            let b = self.bounds();
            self.rects = vec![b];
        }
    }
    pub fn subtract(&mut self, r: &Rect) {
        if r.is_empty() {
            return;
        }
        self.rects = self.rects.iter().flat_map(|p| subtract(p, r)).collect();
    }
    /// Keeps only the parts inside `clip`.
    pub fn clip(&mut self, clip: &Rect) {
        self.rects = self.rects.iter().map(|r| r.intersect(clip)).filter(|r| !r.is_empty()).collect();
    }
    pub fn offset(&mut self, dx: i32, dy: i32) {
        for r in &mut self.rects {
            *r = r.offset(dx, dy);
        }
    }
    pub fn area(&self) -> i64 {
        self.rects.iter().map(|r| r.width() as i64 * r.height() as i64).sum()
    }
    /// NULLREGION (1), SIMPLEREGION (2) or COMPLEXREGION (3).
    pub fn complexity(&self) -> u32 {
        match self.rects.len() {
            0 => 1,
            1 => 2,
            _ => 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_subtract_keep_area() {
        let mut l = RectList::default();
        l.add(Rect::new(0, 0, 10, 10));
        l.add(Rect::new(5, 5, 15, 15));
        assert_eq!(l.area(), 100 + 100 - 25);
        assert_eq!(l.bounds(), Rect::new(0, 0, 15, 15));
        l.subtract(&Rect::new(0, 0, 15, 5));
        assert_eq!(l.area(), 50 + 75);
        l.add(Rect::new(1, 1, 2, 2));
        assert_eq!(l.area(), 126);
        l.subtract(&Rect::new(-100, -100, 100, 100));
        assert!(l.is_empty());
        assert_eq!(l.complexity(), 1);
    }

    #[test]
    fn contained_rect_is_not_duplicated() {
        let mut l = RectList::default();
        l.add(Rect::new(0, 0, 100, 100));
        l.add(Rect::new(10, 10, 20, 20));
        assert_eq!(l.rects.len(), 1);
        assert_eq!(l.complexity(), 2);
    }
}
