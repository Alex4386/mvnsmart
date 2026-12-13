//! The rasteriser: fills, blits, stretch, transparent blits, gradients, glyphs. Works on `Surf` with a clip list in
//! surface coordinates (already intersected with the surface bounds). Independent of Emu.

use super::pixfmt::{blue, green, red, rgb};
use super::surface::{rop2, rop3, rop_uses_dst, Surf};
use crate::gwes::Rect;

/// A brush resolved to the destination's native format.
#[derive(Clone, Debug, PartialEq)]
pub enum Pat {
    None,
    Solid(u32),
    /// Tiled pattern; (org_x, org_y) = surface position of pattern pixel (0, 0).
    Tiled { w: i32, h: i32, px: Vec<u32>, org_x: i32, org_y: i32 },
}

impl Pat {
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> u32 {
        match self {
            Pat::None => 0,
            Pat::Solid(v) => *v,
            Pat::Tiled { w, h, px, org_x, org_y } => {
                let tx = (x - org_x).rem_euclid(*w);
                let ty = (y - org_y).rem_euclid(*h);
                px[(ty * w + tx) as usize]
            }
        }
    }
    pub fn is_none(&self) -> bool {
        matches!(self, Pat::None)
    }
}

/// Source pixels already converted to the destination's native format, row-major `w * h`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Img {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// Per-pixel "draw this pixel" (colour-keyed or masked sources). None = all opaque.
    pub opaque: Option<Vec<bool>>,
}

impl Img {
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> u32 {
        self.px[(y * self.w + x) as usize]
    }
    #[inline]
    pub fn visible(&self, x: i32, y: i32) -> bool {
        self.opaque.as_ref().is_none_or(|m| m[(y * self.w + x) as usize])
    }
}

/// Union of the parts of `r` that are inside the clip list (for dirty tracking).
pub fn clipped_bounds(clip: &[Rect], r: &Rect) -> Rect {
    clip.iter().fold(Rect::default(), |a, c| a.union(&c.intersect(r)))
}

#[inline]
pub fn in_clip(clip: &[Rect], x: i32, y: i32) -> bool {
    clip.iter().any(|c| c.contains(x, y))
}

/// PatBlt-style fill of `r` with a ROP3 that does not read a source.
pub fn fill_rect(s: &mut Surf, clip: &[Rect], r: &Rect, pat: &Pat, rop_idx: u8) {
    let mask = s.fmt().all_ones();
    let uses_dst = rop_uses_dst(rop_idx);
    for c in clip {
        let a = c.intersect(r);
        if a.is_empty() {
            continue;
        }
        // Fast path: solid PATCOPY.
        if let (0xF0, Pat::Solid(v)) = (rop_idx, pat) {
            fill_solid(s, &a, *v);
            continue;
        }
        for y in a.top..a.bottom {
            for x in a.left..a.right {
                let d = if uses_dst { s.get(x, y) } else { 0 };
                let v = rop3(rop_idx, pat.at(x, y), 0, d) & mask;
                s.set(x, y, v);
            }
        }
    }
}

fn fill_solid(s: &mut Surf, a: &Rect, v: u32) {
    if s.fmt().bpp == 16 {
        let b = (v as u16).to_le_bytes();
        for y in a.top..a.bottom {
            let o = s.d.row_offset(y);
            let row = &mut s.bits[o + a.left as usize * 2..o + a.right as usize * 2];
            for px in row.as_chunks_mut::<2>().0 {
                px.copy_from_slice(&b);
            }
        }
        return;
    }
    for y in a.top..a.bottom {
        for x in a.left..a.right {
            s.set(x, y, v);
        }
    }
}

/// Fills `r` with the brush using a ROP2 (Rectangle/Polygon interiors).
pub fn fill_rect_rop2(s: &mut Surf, clip: &[Rect], r: &Rect, pat: &Pat, op: u32) {
    if pat.is_none() || op == 11 {
        return;
    }
    let mask = s.fmt().all_ones();
    for c in clip {
        let a = c.intersect(r);
        if a.is_empty() {
            continue;
        }
        if let (13, Pat::Solid(v)) = (op, pat) {
            fill_solid(s, &a, *v);
            continue;
        }
        for y in a.top..a.bottom {
            for x in a.left..a.right {
                let v = rop2(op, pat.at(x, y), s.get(x, y)) & mask;
                s.set(x, y, v);
            }
        }
    }
}

/// Plots one pixel with a ROP2 if it is inside the clip.
#[inline]
pub fn plot(s: &mut Surf, clip: &[Rect], x: i32, y: i32, v: u32, op: u32) {
    if in_clip(clip, x, y) {
        let mask = s.fmt().all_ones();
        let d = s.get(x, y);
        s.set(x, y, rop2(op, v, d) & mask);
    }
}

/// Axis mapping for blits: destination index -> source index, with mirroring.
fn axis_map(dst_len: i32, src_len: i32, mirror: bool) -> Vec<i32> {
    (0..dst_len)
        .map(|i| {
            // GDI's COLORONCOLOR stretch: source index = floor(i * src / dst).
            let s = if dst_len == src_len { i } else { (i as i64 * src_len as i64 / dst_len as i64) as i32 };
            let s = s.clamp(0, src_len - 1);
            if mirror { src_len - 1 - s } else { s }
        })
        .collect()
}

/// BitBlt / StretchBlt core. `dst` = destination rectangle (normalised, positive size); `src` covers the source
/// rectangle exactly; mirroring flips the source. Pixels of a keyed/masked source that are not visible are skipped.
#[allow(clippy::too_many_arguments)]
pub fn blit(s: &mut Surf, clip: &[Rect], dst: &Rect, src: &Img, mirror_x: bool, mirror_y: bool, pat: &Pat, rop_idx: u8) {
    if dst.is_empty() || src.w <= 0 || src.h <= 0 {
        return;
    }
    let xm = axis_map(dst.width(), src.w, mirror_x);
    let ym = axis_map(dst.height(), src.h, mirror_y);
    let mask = s.fmt().all_ones();
    let uses_dst = rop_uses_dst(rop_idx);
    for c in clip {
        let a = c.intersect(dst);
        if a.is_empty() {
            continue;
        }
        for y in a.top..a.bottom {
            let sy = ym[(y - dst.top) as usize];
            for x in a.left..a.right {
                let sx = xm[(x - dst.left) as usize];
                if !src.visible(sx, sy) {
                    continue;
                }
                let sv = src.at(sx, sy);
                let v = if rop_idx == 0xCC {
                    sv
                } else {
                    let d = if uses_dst { s.get(x, y) } else { 0 };
                    rop3(rop_idx, pat.at(x, y), sv, d) & mask
                };
                s.set(x, y, v);
            }
        }
    }
}

/// A gradient colour with 16-bit channels (TRIVERTEX).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color16 {
    pub r: u16,
    pub g: u16,
    pub b: u16,
}

fn lerp16(a: u16, b: u16, i: i64, n: i64) -> u32 {
    let v = a as i64 + (b as i64 - a as i64) * i / n.max(1);
    (v >> 8) as u32
}

/// GRADIENT_FILL_RECT_H (vertical = false) or _V over `r`: the first column/row gets `c0`, the colour then moves
/// linearly towards `c1` at the far edge.
pub fn gradient_rect(s: &mut Surf, clip: &[Rect], r: &Rect, c0: Color16, c1: Color16, vertical: bool) {
    let n = if vertical { r.height() } else { r.width() } as i64;
    let fmt = s.fmt().clone();
    for c in clip {
        let a = c.intersect(r);
        if a.is_empty() {
            continue;
        }
        for y in a.top..a.bottom {
            for x in a.left..a.right {
                let i = if vertical { y - r.top } else { x - r.left } as i64;
                let cr = rgb(lerp16(c0.r, c1.r, i, n), lerp16(c0.g, c1.g, i, n), lerp16(c0.b, c1.b, i, n));
                s.set(x, y, fmt.from_rgb(cr));
            }
        }
    }
}

/// Blends an alpha mask (`w * h` coverage bytes) at (x, y) with COLORREF `color`.
#[allow(clippy::too_many_arguments)]
pub fn draw_alpha(s: &mut Surf, clip: &[Rect], x: i32, y: i32, w: i32, h: i32, alpha: &[u8], color: u32) {
    let fmt = s.fmt().clone();
    let solid = fmt.from_rgb(color);
    let r = Rect::new(x, y, x + w, y + h);
    for c in clip {
        let a = c.intersect(&r);
        if a.is_empty() {
            continue;
        }
        for py in a.top..a.bottom {
            for px in a.left..a.right {
                let cov = alpha[((py - y) * w + (px - x)) as usize] as u32;
                match cov {
                    0 => {}
                    255 => s.set(px, py, solid),
                    _ => {
                        let d = fmt.to_rgb(s.get(px, py));
                        let mix = |cc: u32, dd: u32| (cc * cov + dd * (255 - cov) + 127) / 255;
                        let out = rgb(mix(red(color), red(d)), mix(green(color), green(d)), mix(blue(color), blue(d)));
                        s.set(px, py, fmt.from_rgb(out));
                    }
                }
            }
        }
    }
}

/// DrawFocusRect: XORs every other pixel of a one-pixel frame.
pub fn xor_dotted_frame(s: &mut Surf, clip: &[Rect], r: &Rect) {
    if r.is_empty() {
        return;
    }
    let mask = s.fmt().all_ones();
    let flip = |s: &mut Surf, x: i32, y: i32| {
        if (x + y) & 1 == 0 && in_clip(clip, x, y) {
            let d = s.get(x, y);
            s.set(x, y, (d ^ mask) & mask);
        }
    };
    for x in r.left..r.right {
        flip(s, x, r.top);
        if r.bottom - 1 != r.top {
            flip(s, x, r.bottom - 1);
        }
    }
    for y in r.top + 1..r.bottom - 1 {
        flip(s, r.left, y);
        if r.right - 1 != r.left {
            flip(s, r.right - 1, y);
        }
    }
}
