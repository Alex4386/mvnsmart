//! coredll exports: regions and clipping.

use super::constants::*;
use super::lifecycle::select_clip;
use super::objects::GdiObj;
use super::region::Region;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::gwes::Rect;

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "CombineRgn", combine_rgn);
    t.def(DLL, "CreateRectRgnIndirect", create_rect_rgn_indirect);
    t.def(DLL, "OffsetRgn", offset_rgn);
    t.def(DLL, "GetClipRgn", get_clip_rgn);
    t.def(DLL, "SelectClipRgn", select_clip_rgn);
    t.def(DLL, "ExcludeClipRect", exclude_clip_rect);
    t.def(DLL, "IntersectClipRect", intersect_clip_rect);
    t.def(DLL, "GetClipBox", get_clip_box);
    t.def(DLL, "RectVisible", rect_visible);
}

/// A region from a rectangle; inverted coordinates are swapped as Windows does.
pub fn rect_region(r: Rect) -> Region {
    let n = Rect::new(r.left.min(r.right), r.top.min(r.bottom), r.left.max(r.right), r.top.max(r.bottom));
    Region::from_rect(n)
}

/// int CombineRgn(HRGN dst, HRGN src1, HRGN src2, int mode)
fn combine_rgn(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s1, s2, mode) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let g = &mut emu.gdi;
    let (Some(a), true) = (g.region(s1).cloned(), g.region(d).is_some()) else { return ApiResult::Ret(ERROR) };
    let b = if mode == RGN_COPY { Region::empty() } else {
        match g.region(s2) {
            Some(b) => b.clone(),
            None => return ApiResult::Ret(ERROR),
        }
    };
    let Some(res) = Region::combine(&a, &b, mode) else { return ApiResult::Ret(ERROR) };
    let cx = res.complexity();
    *g.region_mut(d).unwrap() = res;
    ApiResult::Ret(cx)
}

fn create_rect_rgn_indirect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return ApiResult::Ret(0);
    }
    let r = Rect::read(emu, p);
    ApiResult::Ret(emu.gdi.alloc(GdiObj::Region(rect_region(r))))
}

fn offset_rgn(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, dx, dy) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    match emu.gdi.region_mut(h) {
        Some(r) => {
            r.offset(dx, dy);
            ApiResult::Ret(r.complexity())
        }
        None => ApiResult::Ret(ERROR),
    }
}

/// int GetClipRgn(HDC, HRGN): 1 and a copy of the clip region (device coordinates), 0 if none, -1 on error.
fn get_clip_rgn(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, h) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(clip) = emu.gdi.dc(hdc).map(|d| d.st.clip.clone()) else { return ApiResult::Ret(u32::MAX) };
    let Some(r) = emu.gdi.region_mut(h) else { return ApiResult::Ret(u32::MAX) };
    match clip {
        Some(cl) => {
            *r = cl;
            ApiResult::Ret(1)
        }
        None => ApiResult::Ret(0),
    }
}

fn select_clip_rgn(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, h) = (c.arg(emu, 0), c.arg(emu, 1));
    if h == 0 {
        return ApiResult::Ret(select_clip(emu, hdc, None));
    }
    let Some(r) = emu.gdi.region(h).cloned() else { return ApiResult::Ret(ERROR) };
    ApiResult::Ret(select_clip(emu, hdc, Some(&r)))
}

/// Exclude/IntersectClipRect: (hdc, l, t, r, b) in logical coordinates.
fn modify_clip(emu: &mut Emu, c: &ApiCall, mode: u32) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let r = Rect::new(c.arg_i(emu, 1), c.arg_i(emu, 2), c.arg_i(emu, 3), c.arg_i(emu, 4));
    let g = &emu.gdi;
    let Some(dc) = g.dc(hdc) else { return ApiResult::Ret(ERROR) };
    let vp = dc.st.vp_org;
    let dev = rect_region(r.offset(vp.x, vp.y));
    let base = dc.st.clip.clone().unwrap_or_else(|| Region::from_rect(g.dc_device_rect(dc)));
    let res = Region::combine(&base, &dev, mode).unwrap_or_default();
    ApiResult::Ret(select_clip(emu, hdc, Some(&res)))
}

fn exclude_clip_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    modify_clip(emu, c, RGN_DIFF)
}

fn intersect_clip_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    modify_clip(emu, c, RGN_AND)
}

/// The DC's effective clip in logical coordinates.
pub fn logical_clip(emu: &Emu, hdc: u32) -> Option<Region> {
    let g = &emu.gdi;
    let dc = g.dc(hdc)?;
    let o = dc.log_to_surf();
    let mut r = Region { rects: g.dc_clip(dc) };
    r.offset(-o.x, -o.y);
    Some(r)
}

/// int GetClipBox(HDC, LPRECT)
fn get_clip_box(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, out) = (c.arg(emu, 0), c.arg(emu, 1));
    let Some(r) = logical_clip(emu, hdc) else { return ApiResult::Ret(ERROR) };
    if out != 0 {
        r.bbox().write(emu, out);
    }
    ApiResult::Ret(r.complexity())
}

fn rect_visible(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, p) = (c.arg(emu, 0), c.arg(emu, 1));
    if p == 0 {
        return ApiResult::bool(false);
    }
    let q = Rect::read(emu, p);
    let q = rect_region(q).bbox();
    let Some(r) = logical_clip(emu, hdc) else { return ApiResult::bool(false) };
    ApiResult::bool(r.intersects(&q))
}
