//! Rectangle-list regions: a set of non-overlapping rectangles in y-x bands. Independent of Emu.

use super::constants::*;
use crate::gwes::Rect;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Region {
    pub rects: Vec<Rect>,
}

impl Region {
    pub fn empty() -> Region {
        Region { rects: Vec::new() }
    }
    pub fn from_rect(r: Rect) -> Region {
        if r.is_empty() { Region::empty() } else { Region { rects: vec![r] } }
    }
    /// Builds a normalised region from possibly overlapping rectangles.
    pub fn from_rects(rs: &[Rect]) -> Region {
        Region { rects: combine_rects(rs, &[], RGN_OR) }
    }
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }
    pub fn bbox(&self) -> Rect {
        self.rects.iter().fold(Rect::default(), |a, r| a.union(r))
    }
    /// NULLREGION, SIMPLEREGION or COMPLEXREGION.
    pub fn complexity(&self) -> u32 {
        match self.rects.len() {
            0 => NULLREGION,
            1 => SIMPLEREGION,
            _ => COMPLEXREGION,
        }
    }
    pub fn offset(&mut self, dx: i32, dy: i32) {
        for r in &mut self.rects {
            *r = r.offset(dx, dy);
        }
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.rects.iter().any(|r| r.contains(x, y))
    }
    pub fn intersects(&self, r: &Rect) -> bool {
        self.rects.iter().any(|q| !q.intersect(r).is_empty())
    }
    /// CombineRgn: returns the result; `b` is ignored for RGN_COPY.
    pub fn combine(a: &Region, b: &Region, mode: u32) -> Option<Region> {
        if !(RGN_AND..=RGN_COPY).contains(&mode) {
            return None;
        }
        if mode == RGN_COPY {
            return Some(a.clone());
        }
        Some(Region { rects: combine_rects(&a.rects, &b.rects, mode) })
    }
    pub fn intersect_rect(&self, r: &Rect) -> Region {
        Region { rects: self.rects.iter().map(|q| q.intersect(r)).filter(|q| !q.is_empty()).collect() }
    }
}

fn edges(a: &[Rect], b: &[Rect], f: impl Fn(&Rect) -> (i32, i32)) -> Vec<i32> {
    let mut v: Vec<i32> = Vec::with_capacity((a.len() + b.len()) * 2);
    for r in a.iter().chain(b.iter()).filter(|r| !r.is_empty()) {
        let (lo, hi) = f(r);
        v.push(lo);
        v.push(hi);
    }
    v.sort_unstable();
    v.dedup();
    v
}

fn inside(rs: &[Rect], x: i32, y: i32) -> bool {
    rs.iter().any(|r| r.contains(x, y))
}

/// Combines two rectangle lists with RGN_AND/OR/XOR/DIFF on the grid of all their edges, then merges cells into
/// maximal horizontal runs and identical vertical bands.
pub fn combine_rects(a: &[Rect], b: &[Rect], mode: u32) -> Vec<Rect> {
    let ys = edges(a, b, |r| (r.top, r.bottom));
    let xs = edges(a, b, |r| (r.left, r.right));
    let mut out: Vec<Rect> = Vec::new();
    // Runs of the previous band, for vertical merging: indices into `out`.
    let mut prev: Vec<usize> = Vec::new();
    for yi in 0..ys.len().saturating_sub(1) {
        let (y0, y1) = (ys[yi], ys[yi + 1]);
        let mut runs: Vec<(i32, i32)> = Vec::new();
        for xi in 0..xs.len().saturating_sub(1) {
            let (x0, x1) = (xs[xi], xs[xi + 1]);
            let ia = inside(a, x0, y0);
            let ib = inside(b, x0, y0);
            let v = match mode {
                RGN_AND => ia && ib,
                RGN_OR => ia || ib,
                RGN_XOR => ia != ib,
                RGN_DIFF => ia && !ib,
                _ => ia,
            };
            if v {
                match runs.last_mut() {
                    Some(last) if last.1 == x0 => last.1 = x1,
                    _ => runs.push((x0, x1)),
                }
            }
        }
        // Merge with the previous band when it ends here and has identical runs.
        let same = !prev.is_empty()
            && prev.len() == runs.len()
            && prev.iter().zip(runs.iter()).all(|(&i, &(l, r))| out[i].left == l && out[i].right == r && out[i].bottom == y0);
        if same {
            for &i in &prev {
                out[i].bottom = y1;
            }
        } else {
            prev.clear();
            for (l, r) in runs {
                prev.push(out.len());
                out.push(Rect::new(l, y0, r, y1));
            }
        }
    }
    out
}
