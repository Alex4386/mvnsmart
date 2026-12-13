//! Image lists (coredll ImageList_*): images kept as COLORREF pixels plus an opacity mask.

use super::constants::*;
use super::convert::to_colorrefs;
use super::ctx::{draw, target, with_bitmap};
use super::objects::GdiObj;
use super::raster::{blit, Img, Pat};
use super::surface::Surf;
use crate::emu::Emu;
use crate::gwes::Rect;

#[derive(Clone, Debug, PartialEq)]
pub struct IlImage {
    pub px: Vec<u32>,
    pub opaque: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageList {
    pub cx: i32,
    pub cy: i32,
    pub flags: u32,
    pub grow: i32,
    pub bk: u32,
    pub images: Vec<IlImage>,
}

impl ImageList {
    pub fn new(cx: i32, cy: i32, flags: u32, initial: i32, grow: i32) -> ImageList {
        ImageList { cx, cy, flags, grow, bk: CLR_NONE, images: Vec::with_capacity(initial.clamp(0, 256) as usize) }
    }
    pub fn masked(&self) -> bool {
        self.flags & ILC_MASK != 0
    }
    /// Splits a `w x h` COLORREF strip into images of cx x cy. `transparent(i)` marks masked-out pixels.
    pub fn add_strip(&mut self, w: i32, h: i32, px: &[u32], transparent: &dyn Fn(usize) -> bool) -> i32 {
        if self.cx <= 0 || self.cy <= 0 || w < self.cx {
            return -1;
        }
        let first = self.images.len() as i32;
        let n = w / self.cx;
        let masked = self.masked();
        for k in 0..n {
            let mut img = IlImage { px: vec![0; (self.cx * self.cy) as usize], opaque: vec![true; (self.cx * self.cy) as usize] };
            for y in 0..self.cy.min(h) {
                for x in 0..self.cx {
                    let si = (y * w + k * self.cx + x) as usize;
                    let di = (y * self.cx + x) as usize;
                    img.px[di] = px[si];
                    if masked && transparent(si) {
                        img.opaque[di] = false;
                    }
                }
            }
            self.images.push(img);
        }
        first
    }
}

/// A bitmap's pixels as COLORREFs: (w, h, pixels).
pub fn bitmap_colorrefs(emu: &mut Emu, hbmp: u32) -> Option<(i32, i32, Vec<u32>)> {
    let fmt = emu.gdi.bitmap(hbmp)?.desc.fmt.clone();
    let (w, h, px) = with_bitmap(emu, hbmp, |s: &mut Surf| (s.w(), s.h(), s.extract(0, 0, s.w(), s.h())))?;
    Some((w, h, to_colorrefs(&px, &fmt)))
}

pub fn imagelist_mut(emu: &mut Emu, h: u32) -> Option<&mut ImageList> {
    match emu.gdi.obj_mut(h) {
        Some(GdiObj::ImageList(l)) => Some(l),
        _ => None,
    }
}

/// ImageList_Add: `hmask` white pixels (1 bits) are transparent.
pub fn add(emu: &mut Emu, himl: u32, hbm: u32, hmask: u32) -> i32 {
    let Some((w, h, px)) = bitmap_colorrefs(emu, hbm) else { return -1 };
    let mask = if hmask != 0 { bitmap_colorrefs(emu, hmask) } else { None };
    let Some(l) = imagelist_mut(emu, himl) else { return -1 };
    let tr = |i: usize| match &mask {
        Some((mw, _, m)) => {
            let (x, y) = (i as i32 % w, i as i32 / w);
            m.get((y * mw + x) as usize).is_some_and(|&c| c & 0xFFFFFF == 0xFFFFFF)
        }
        None => false,
    };
    l.add_strip(w, h, &px, &tr)
}

/// Adds images with a colour key (ImageList_LoadImage / AddMasked semantics). CLR_DEFAULT = the top-left pixel.
pub fn add_keyed(emu: &mut Emu, himl: u32, hbm: u32, key: u32) -> i32 {
    let Some((w, h, px)) = bitmap_colorrefs(emu, hbm) else { return -1 };
    let keyed = key != CLR_NONE;
    let key = if key == CLR_DEFAULT { px.first().copied().unwrap_or(0) } else { key & 0xFFFFFF };
    let Some(l) = imagelist_mut(emu, himl) else { return -1 };
    l.add_strip(w, h, &px, &|i| keyed && px[i] == key)
}

/// ImageList_Draw.
pub fn draw_image(emu: &mut Emu, himl: u32, i: i32, hdc: u32, x: i32, y: i32, style: u32) -> bool {
    let Some(GdiObj::ImageList(l)) = emu.gdi.obj(himl) else { return false };
    let Some(img) = l.images.get(i.max(0) as usize).filter(|_| i >= 0).cloned() else { return false };
    let (cx, cy, masked, bk) = (l.cx, l.cy, l.masked(), l.bk);
    let Some(t) = target(emu, hdc) else { return false };
    let px: Vec<u32>;
    let mut opaque = None;
    if style & ILD_MASK != 0 {
        px = img.opaque.iter().map(|&o| t.native(if o { 0x000000 } else { 0xFFFFFF })).collect();
    } else {
        px = img.px.iter().map(|&c| t.native(c)).collect();
        let transparent = masked && (style & ILD_TRANSPARENT != 0 || bk == CLR_NONE);
        if transparent {
            opaque = Some(img.opaque.clone());
        } else if masked {
            // Opaque drawing over the list's background colour.
            let b = t.native(bk);
            let px2: Vec<u32> = px.iter().zip(img.opaque.iter()).map(|(&p, &o)| if o { p } else { b }).collect();
            return blit_img(emu, &t, x, y, Img { w: cx, h: cy, px: px2, opaque: None });
        }
    }
    blit_img(emu, &t, x, y, Img { w: cx, h: cy, px, opaque })
}

fn blit_img(emu: &mut Emu, t: &super::ctx::Target, x: i32, y: i32, img: Img) -> bool {
    let dr = t.rect(&Rect::new(x, y, x + img.w, y + img.h));
    draw(emu, t, dr, |s, clip| blit(s, clip, &dr, &img, false, false, &Pat::None, 0xCC));
    true
}

/// ImageList_Merge: a new one-image list with image i2 of l2 drawn over image i1 of l1 at (dx, dy).
pub fn merge(emu: &mut Emu, h1: u32, i1: i32, h2: u32, i2: i32, dx: i32, dy: i32) -> u32 {
    let get = |emu: &Emu, h: u32, i: i32| match emu.gdi.obj(h) {
        Some(GdiObj::ImageList(l)) if i >= 0 => l.images.get(i as usize).cloned().map(|im| (l.cx, l.cy, l.flags, im)),
        _ => None,
    };
    let (Some(a), Some(b)) = (get(emu, h1, i1), get(emu, h2, i2)) else { return 0 };
    let r = Rect::new(0, 0, a.0, a.1).union(&Rect::new(dx, dy, dx + b.0, dy + b.1));
    let (w, h) = (r.width(), r.height());
    let mut out = IlImage { px: vec![0; (w * h) as usize], opaque: vec![false; (w * h) as usize] };
    let mut paint = |cx: i32, cy: i32, ox: i32, oy: i32, im: &IlImage| {
        for y in 0..cy {
            for x in 0..cx {
                let si = (y * cx + x) as usize;
                if im.opaque[si] {
                    let di = ((y + oy - r.top) * w + (x + ox - r.left)) as usize;
                    out.px[di] = im.px[si];
                    out.opaque[di] = true;
                }
            }
        }
    };
    paint(a.0, a.1, 0, 0, &a.3);
    paint(b.0, b.1, dx, dy, &b.3);
    let mut l = ImageList::new(w, h, a.2 | ILC_MASK, 1, 1);
    l.images.push(out);
    emu.gdi.alloc(GdiObj::ImageList(l))
}
