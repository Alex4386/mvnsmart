//! BitBlt, StretchBlt, PatBlt, TransparentImage and DIB-to-device transfers at the DC level.

use super::constants::*;
use super::convert::{convert, DstFmt, SrcFmt};
use super::ctx::{dc_brush, draw, resolve_color, target, with_bitmap, Target};
use super::dib::DibInfo;
use super::raster::{blit, fill_rect, Img, Pat};
use super::surface::{rop_index, rop_uses_pat, rop_uses_src, Surf, SurfDesc};
use crate::emu::Emu;
use crate::platform::LogLevel;
use crate::gwes::Rect;

/// A rectangle given as origin + signed size; negative sizes mirror.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl SRect {
    /// (normalised rect, mirrored x, mirrored y)
    pub fn norm(&self) -> (Rect, bool, bool) {
        let (x, w, mx) = if self.w < 0 { (self.x.saturating_add(self.w), self.w.saturating_neg(), true) } else { (self.x, self.w, false) };
        let (y, h, my) = if self.h < 0 { (self.y.saturating_add(self.h), self.h.saturating_neg(), true) } else { (self.y, self.h, false) };
        (Rect::new(x, y, x.saturating_add(w), y.saturating_add(h)), mx, my)
    }
}

/// A blit source: native pixels of the source rectangle plus their format.
pub struct Source {
    pub img: Img,
    pub fmt: SrcFmt,
}

/// Reads `r` (surface coordinates) out of a bitmap; pixels outside the bitmap are marked invisible.
pub fn read_bitmap(emu: &mut Emu, hbmp: u32, r: &Rect, bk_color: u32) -> Option<Source> {
    let (fmt, mono_ddb) = {
        let b = emu.gdi.bitmap(hbmp)?;
        (b.desc.fmt.clone(), b.is_mono_ddb())
    };
    let (w, h) = (r.width(), r.height());
    if i64::from(w.max(0)) * i64::from(h.max(0)) > MAX_BLIT_SOURCE_PIXELS {
        emu.log(LogLevel::Debug, "gdi", &format!("blit source {w}x{h} is too large; the call fails"));
        return None;
    }
    let (px, inside) = with_bitmap(emu, hbmp, |s: &mut Surf| {
        let bounds = Rect::new(0, 0, s.w(), s.h());
        (s.extract(r.left, r.top, w, h), bounds.intersect(r) == *r)
    })?;
    let opaque = (!inside).then(|| {
        let bounds = emu.gdi.bitmap(hbmp).map_or(Rect::default(), |b| Rect::new(0, 0, b.desc.width, b.desc.height));
        (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| bounds.contains(r.left + x, r.top + y)).collect()
    });
    Some(Source { img: Img { w, h, px, opaque }, fmt: SrcFmt { fmt, mono_ddb, bk_color } })
}

/// Reads a rectangle of a source DC (logical coordinates), clipped to the source surface.
pub fn read_dc(emu: &mut Emu, hdc: u32, r: &Rect) -> Option<Source> {
    let t = target(emu, hdc)?;
    read_bitmap(emu, t.hbmp, &t.rect(r), t.bk_color)
}

/// Converts a source to the target's native format and draws it into `dst` (logical, normalised).
pub fn put(emu: &mut Emu, t: &Target, dst: &Rect, src: Source, mx: bool, my: bool, rop: u32) -> bool {
    let idx = rop_index(rop);
    let d = DstFmt { fmt: &t.fmt, mono_ddb: t.mono_ddb, text_color: t.text_color, bk_color: t.bk_color };
    let px = convert(&src.img.px, &src.fmt, &d);
    let img = Img { px, ..src.img };
    let pat = if rop_uses_pat(idx) { dc_brush(emu, t) } else { Pat::None };
    let dr = t.rect(dst);
    draw(emu, t, dr, |s, clip| blit(s, clip, &dr, &img, mx, my, &pat, idx));
    true
}

/// PatBlt and the source-less ROPs of BitBlt.
pub fn pat_blt(emu: &mut Emu, hdc: u32, r: SRect, rop: u32) -> bool {
    let Some(t) = target(emu, hdc) else { return false };
    let (n, _, _) = r.norm();
    let idx = rop_index(rop);
    let pat = if rop_uses_pat(idx) { dc_brush(emu, &t) } else { Pat::None };
    // A NULL brush with a pattern ROP draws nothing.
    if rop_uses_pat(idx) && pat.is_none() {
        return true;
    }
    let dr = t.rect(&n);
    draw(emu, &t, dr, |s, clip| fill_rect(s, clip, &dr, &pat, idx));
    true
}

/// BitBlt / StretchBlt between DCs.
pub fn stretch_blt(emu: &mut Emu, hdc: u32, dst: SRect, hsrc: u32, src: SRect, rop: u32) -> bool {
    let idx = rop_index(rop);
    if !rop_uses_src(idx) {
        return pat_blt(emu, hdc, dst, rop);
    }
    let Some(t) = target(emu, hdc) else { return false };
    let (dn, dmx, dmy) = dst.norm();
    let (sn, smx, smy) = src.norm();
    if dn.is_empty() || sn.is_empty() {
        return true;
    }
    let Some(s) = read_dc(emu, hsrc, &sn) else { return false };
    put(emu, &t, &dn, s, dmx != smx, dmy != smy, rop)
}

/// TransparentImage: `hsrc` is an HDC or an HBITMAP; pixels equal to `key` (COLORREF) are skipped.
pub fn transparent_image(emu: &mut Emu, hdc: u32, dst: SRect, hsrc: u32, src: SRect, key: u32) -> bool {
    let Some(t) = target(emu, hdc) else { return false };
    let (dn, dmx, dmy) = dst.norm();
    let (sn, smx, smy) = src.norm();
    if dn.is_empty() || sn.is_empty() {
        return true;
    }
    let source = if emu.gdi.dc(hsrc).is_some() {
        read_dc(emu, hsrc, &sn)
    } else if emu.gdi.bitmap(hsrc).is_some() {
        read_bitmap(emu, hsrc, &sn, 0xFFFFFF)
    } else {
        None
    };
    let Some(mut s) = source else { return false };
    let key = resolve_color(&emu.gdi, key, 0);
    let knative = s.fmt.fmt.from_rgb(key);
    let mut opaque = s.img.opaque.take().unwrap_or_else(|| vec![true; s.img.px.len()]);
    for (o, &p) in opaque.iter_mut().zip(s.img.px.iter()) {
        if p == knative {
            *o = false;
        }
    }
    s.img.opaque = Some(opaque);
    put(emu, &t, &dn, s, dmx != smx, dmy != smy, SRCCOPY)
}

/// StretchDIBits / SetDIBitsToDevice core: `bits` holds rows `first_row..first_row + rows` of the DIB in storage
/// order. `src` is in DIB coordinates: for bottom-up DIBs y counts from the bottom row.
#[allow(clippy::too_many_arguments)]
pub fn dib_to_device(emu: &mut Emu, hdc: u32, dst: SRect, info: &DibInfo, bits: &[u8], first_row: i32, src: SRect, rop: u32) -> bool {
    let Some(t) = target(emu, hdc) else { return false };
    let (dn, dmx, dmy) = dst.norm();
    let (sn, smx, smy) = src.norm();
    if dn.is_empty() || sn.is_empty() {
        return true;
    }
    let stride = info.stride();
    let rows = (bits.len() / stride.max(1)) as i32;
    // Treat the supplied rows as a small top-down surface: storage row k = DIB row first_row + k.
    let desc = SurfDesc::new(info.width, rows, info.fmt.clone(), stride, false);
    let mut buf = bits[..rows as usize * stride].to_vec();
    let surf = Surf::new(&desc, &mut buf);
    let (w, h) = (sn.width(), sn.height());
    let mut px = vec![0u32; (w * h) as usize];
    let mut opaque = vec![false; (w * h) as usize];
    for y in 0..h {
        // Top-down image row y of the source rectangle -> storage row.
        let storage = if info.bottom_up { sn.bottom - 1 - y } else { sn.top + y };
        let k = storage - first_row;
        if k < 0 || k >= rows {
            continue;
        }
        for x in 0..w {
            let sx = sn.left + x;
            if sx < 0 || sx >= info.width {
                continue;
            }
            let i = (y * w + x) as usize;
            px[i] = surf.get(sx, k);
            opaque[i] = true;
        }
    }
    let all = opaque.iter().all(|&o| o);
    // There is no source DC: a monochrome destination maps the *destination* DC's background colour to 1.
    let s = Source {
        img: Img { w, h, px, opaque: (!all).then_some(opaque) },
        fmt: SrcFmt { fmt: info.fmt.clone(), mono_ddb: false, bk_color: t.bk_color },
    };
    // DIB rows are stored bottom-up; the mirror flags are relative to the top-down image built above.
    put(emu, &t, &dn, s, dmx != smx, dmy != smy, rop)
}
