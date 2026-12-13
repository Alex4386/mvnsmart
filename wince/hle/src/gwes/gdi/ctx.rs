//! Glue between DCs and the rasteriser: pixel access to bitmaps (owned or guest memory), resolving brushes, pens
//! and colours to native values, and dirty tracking of the screen.

use super::constants::*;
use super::objects::{Bits, BrushKind};
use super::pixfmt::PixFmt;
use super::raster::Pat;
use super::shapes::PenDraw;
use super::surface::{Surf, SurfDesc};
use super::{sys_color, GdiState};
use crate::emu::Emu;
use crate::gwes::{Point, Rect};
use crate::{kernel, mem};

/// Runs `f` on a bitmap's pixels. Guest bits (DIB sections) are accessed in place through kernel::host_slice,
/// falling back to a copy through `mem` when the range is not one host block.
pub fn with_bitmap<R>(emu: &mut Emu, hbmp: u32, f: impl FnOnce(&mut Surf) -> R) -> Option<R> {
    enum Loc {
        Owned(Vec<u8>),
        Guest(u32, usize),
    }
    let (mut desc, loc) = {
        let b = emu.gdi.bitmap_mut(hbmp)?;
        let loc = match &mut b.bits {
            Bits::Owned(v) => Loc::Owned(std::mem::take(v)),
            Bits::Guest { addr, len } => Loc::Guest(*addr, *len),
        };
        (b.desc.clone(), loc)
    };
    match loc {
        Loc::Owned(mut v) => {
            fit(&mut desc, v.len());
            let r = f(&mut Surf::new(&desc, &mut v));
            if let Some(b) = emu.gdi.bitmap_mut(hbmp) {
                b.bits = Bits::Owned(v);
            }
            Some(r)
        }
        Loc::Guest(addr, len) => {
            if let Some(sl) = kernel::host_slice(emu, addr, len) {
                fit(&mut desc, sl.len());
                return Some(f(&mut Surf::new(&desc, sl)));
            }
            let mut v = mem::read(emu, addr, len);
            fit(&mut desc, v.len());
            let r = f(&mut Surf::new(&desc, &mut v));
            mem::write(emu, addr, &v);
            Some(r)
        }
    }
}

/// Shrinks the height so the rows fit in `len` bytes.
fn fit(d: &mut SurfDesc, len: usize) {
    if d.byte_len() > len && d.stride > 0 {
        d.height = (len / d.stride) as i32;
    }
}

/// Resolves COLORREF forms: CE system colour indices (SYS_COLOR_INDEX_FLAG), PALETTEINDEX and PALETTERGB.
pub fn resolve_color(g: &GdiState, c: u32, hpal: u32) -> u32 {
    if c & SYS_COLOR_INDEX_FLAG != 0 {
        return sys_color(c);
    }
    match c & 0xFF00_0000 {
        PALETTEINDEX_FLAG => {
            let pal = match g.obj(hpal) {
                Some(super::objects::GdiObj::Palette(p)) => p.clone(),
                _ => super::pixfmt::default_palette(),
            };
            pal.get((c & 0xFFFF) as usize).copied().unwrap_or(0)
        }
        _ => c & 0x00FF_FFFF,
    }
}

/// What a drawing call needs to know about its DC.
pub struct Target {
    pub hdc: u32,
    pub hbmp: u32,
    pub clip: Vec<Rect>,
    /// Logical -> surface offset.
    pub off: Point,
    pub fmt: PixFmt,
    pub mono_ddb: bool,
    pub text_color: u32,
    pub bk_color: u32,
    pub bk_mode: u32,
    pub rop2: u32,
}

impl Target {
    pub fn rect(&self, r: &Rect) -> Rect {
        r.offset(self.off.x, self.off.y)
    }
    /// A COLORREF to the target's native format.
    pub fn native(&self, c: u32) -> u32 {
        self.fmt.from_rgb(c)
    }
}

pub fn target(emu: &Emu, hdc: u32) -> Option<Target> {
    let g = &emu.gdi;
    let dc = g.dc(hdc)?;
    let b = g.bitmap(dc.st.bitmap)?;
    Some(Target {
        hdc,
        hbmp: dc.st.bitmap,
        clip: g.dc_clip(dc),
        off: dc.log_to_surf(),
        fmt: b.desc.fmt.clone(),
        mono_ddb: b.is_mono_ddb(),
        text_color: resolve_color(g, dc.st.text_color, dc.st.palette),
        bk_color: resolve_color(g, dc.st.bk_color, dc.st.palette),
        bk_mode: dc.st.bk_mode,
        rop2: dc.st.rop2,
    })
}

/// Runs `f` on the target surface and marks `bounds` (surface coordinates) ∩ clip dirty if it is the screen.
pub fn draw<R>(emu: &mut Emu, t: &Target, bounds: Rect, f: impl FnOnce(&mut Surf, &[Rect]) -> R) -> Option<R> {
    if t.clip.is_empty() {
        return None;
    }
    let clip = t.clip.clone();
    let r = with_bitmap(emu, t.hbmp, |s| f(s, &clip))?;
    if t.hbmp == emu.gdi.screen {
        let dirty = super::raster::clipped_bounds(&clip, &bounds);
        emu.gdi.dirty = emu.gdi.dirty.union(&dirty);
    }
    Some(r)
}

/// A brush as a native pattern for the target; `None` style brushes give Pat::None.
pub fn brush_pat(emu: &Emu, t: &Target, hbrush: u32) -> Pat {
    let g = &emu.gdi;
    let Some(b) = g.brush(hbrush) else { return Pat::None };
    let org = g.dc(t.hdc).map_or(Point::default(), |dc| {
        let o = dc.origin();
        Point { x: o.x + dc.st.brush_org.x, y: o.y + dc.st.brush_org.y }
    });
    match &b.kind {
        BrushKind::Null => Pat::None,
        BrushKind::Solid(c) => {
            let pal = g.dc(t.hdc).map_or(0, |d| d.st.palette);
            Pat::Solid(t.native(resolve_color(g, *c, pal)))
        }
        BrushKind::Pattern { w, h, px, mono } => {
            let (fg, bg) = (t.native(t.text_color), t.native(t.bk_color));
            let px = px.iter().map(|&p| if *mono { if p == 0 { fg } else { bg } } else { t.native(p) }).collect();
            Pat::Tiled { w: *w, h: *h, px, org_x: org.x, org_y: org.y }
        }
    }
}

/// The DC's selected brush.
pub fn dc_brush(emu: &Emu, t: &Target) -> Pat {
    let h = emu.gdi.dc(t.hdc).map_or(0, |d| d.st.brush);
    brush_pat(emu, t, h)
}

/// The DC's selected pen; None for PS_NULL.
pub fn dc_pen(emu: &Emu, t: &Target) -> Option<PenDraw> {
    let g = &emu.gdi;
    let dc = g.dc(t.hdc)?;
    let p = g.pen(dc.st.pen)?;
    let style = p.style & PS_STYLE_MASK;
    if style == PS_NULL {
        return None;
    }
    let color = t.native(resolve_color(g, p.color, dc.st.palette));
    let dash = style == PS_DASH;
    let gap = (dash && t.bk_mode == OPAQUE).then(|| t.native(t.bk_color));
    Some(PenDraw { color, width: p.width.max(1), dash, gap, rop2: t.rop2 })
}
