//! GDI: device contexts, GDI objects, rasterisation, text, images, the 16bpp screen and presenting it.
//! Owner: gdi agent. The pub signatures in this file are the contract: keep them. Add submodules freely.
//!
//! Layout: the rasteriser (`surface`, `pixfmt`, `raster`, `shapes`, `region`, `dib`, `convert`) works on plain
//! structs and is independent of Emu. `objects`, `dc`, `ctx`, `blit`, `text`, `drawtext`, `edge`, `imagelist`,
//! `images` connect it to GDI handles; `api_*` are the coredll exports.

mod api_blit;
mod api_dc;
mod api_draw;
mod api_image;
mod api_obj;
mod api_region;
mod api_text;
mod blit;
pub mod constants;
mod convert;
mod ctx;
mod dc;
mod dib;
mod drawtext;
mod edge;
mod imagelist;
mod images;
mod lifecycle;
mod objects;
mod pixfmt;
mod raster;
mod region;
mod shapes;
mod stock;
mod surface;
mod text;

#[cfg(test)]
mod tests;

use super::{Point, Rect};
use crate::api::ApiTable;
use crate::emu::Emu;
use crate::platform::{FontMetrics, FontSpec, Glyph};
use constants::*;
use dc::{Dc, DcKind};
use objects::GdiObj;
use raster::Pat;
use std::collections::HashMap;
use std::rc::Rc;

pub use region::Region;

#[derive(Default)]
pub struct GdiState {
    objs: HashMap<u32, objects::Entry>,
    next_handle: u32,
    /// Stock object handles by GetStockObject index (0 = not a stock index).
    stock: [u32; STOCK_LAST as usize + 1],
    /// GetSysColorBrush handles by COLOR_xxx index.
    sys_brushes: Vec<u32>,
    /// The 1x1 monochrome bitmap selected into new memory DCs.
    default_bitmap: u32,
    /// The screen bitmap (RGB565).
    screen: u32,
    /// Changed screen area since the last present.
    dirty: Rect,
    /// RGBA copy of the whole screen handed to Platform::present.
    rgba: Vec<u8>,
    glyphs: HashMap<(FontSpec, char), Option<Rc<Glyph>>>,
    metrics: HashMap<FontSpec, FontMetrics>,
    /// LoadIconW(NULL, IDI_xxx) icons.
    sys_icons: HashMap<u32, u32>,
}

/// Creates the RGB565 screen (cfg.screen_width x cfg.screen_height) and stock objects.
pub fn init(emu: &mut Emu) {
    stock::create(emu);
}

pub fn register(t: &mut ApiTable) {
    api_dc::register(t);
    api_obj::register(t);
    api_draw::register(t);
    api_blit::register(t);
    api_text::register(t);
    api_image::register(t);
    api_region::register(t);
}

/// A DC drawing on the screen. `origin` = client (or window) origin in screen coordinates; `clip` = the visible
/// area in screen coordinates. Returns an HDC.
pub fn create_screen_dc(emu: &mut Emu, hwnd: u32, origin: Point, clip: Rect) -> u32 {
    let st = emu.gdi.default_dc_state(emu.gdi.screen);
    let dc = Dc { kind: DcKind::Screen { hwnd, origin, vis: clip }, st, saved: Vec::new() };
    emu.gdi.alloc(GdiObj::Dc(Box::new(dc)))
}

pub fn update_screen_dc(emu: &mut Emu, hdc: u32, origin: Point, clip: Rect) {
    if let Some(dc) = emu.gdi.dc_mut(hdc)
        && let DcKind::Screen { origin: o, vis, .. } = &mut dc.kind
    {
        *o = origin;
        *vis = clip;
    }
}

pub fn delete_dc(emu: &mut Emu, hdc: u32) {
    lifecycle::delete_dc(emu, hdc);
}

/// Fills with a COLORREF (logical coordinates).
pub fn fill_rect(emu: &mut Emu, hdc: u32, r: Rect, colorref: u32) {
    let Some(t) = ctx::target(emu, hdc) else { return };
    let c = ctx::resolve_color(&emu.gdi, colorref, 0);
    let pat = Pat::Solid(t.native(c));
    let dr = t.rect(&r);
    ctx::draw(emu, &t, dr, |s, clip| raster::fill_rect(s, clip, &dr, &pat, 0xF0));
}

/// FillRect with an HBRUSH or a COLOR_xxx + 1 value. False if neither.
pub fn fill_rect_brush(emu: &mut Emu, hdc: u32, r: Rect, hbrush: u32) -> bool {
    let Some(t) = ctx::target(emu, hdc) else { return false };
    let pat = if emu.gdi.brush(hbrush).is_some() {
        ctx::brush_pat(emu, &t, hbrush)
    } else {
        let idx = (hbrush & !SYS_COLOR_INDEX_FLAG).wrapping_sub(1);
        if hbrush == 0 || idx >= NUM_SYS_COLORS {
            return false;
        }
        Pat::Solid(t.native(sys_color(idx)))
    };
    let dr = t.rect(&r);
    if !pat.is_none() {
        ctx::draw(emu, &t, dr, |s, clip| raster::fill_rect(s, clip, &dr, &pat, 0xF0));
    }
    true
}

/// DrawTextW with the DC's font and colours. `r` is updated for DT_CALCRECT. Returns the text height.
pub fn draw_text(emu: &mut Emu, hdc: u32, text: &str, r: &mut Rect, format: u32) -> i32 {
    drawtext::draw_text(emu, hdc, text, r, format)
}

pub fn draw_edge(emu: &mut Emu, hdc: u32, r: Rect, edge: u32, flags: u32) {
    edge::draw_edge(emu, hdc, r, edge, flags);
}

/// GetSysColor.
pub fn sys_color(index: u32) -> u32 {
    stock::sys_color(index)
}

/// Replaces a region handle's contents (GetUpdateRgn). False if hrgn is not a region.
pub fn set_region_rects(emu: &mut Emu, hrgn: u32, rects: &[Rect]) -> bool {
    match emu.gdi.region_mut(hrgn) {
        Some(r) => {
            *r = Region::from_rects(rects);
            true
        }
        None => false,
    }
}

/// Marks a screen area changed.
pub fn invalidate_screen(emu: &mut Emu, r: Rect) {
    let (w, h) = screen_size(emu);
    let r = r.intersect(&Rect::new(0, 0, w as i32, h as i32));
    emu.gdi.dirty = emu.gdi.dirty.union(&r);
}

/// Sends dirty screen areas to Platform::present (RGBA). Cheap when nothing changed.
pub fn present(emu: &mut Emu) {
    let dirty = emu.gdi.dirty;
    if dirty.is_empty() {
        return;
    }
    emu.gdi.dirty = Rect::default();
    let g = &mut emu.gdi;
    let Some(b) = g.objs.get(&g.screen).and_then(|e| match &e.obj {
        GdiObj::Bitmap(b) => Some(b),
        _ => None,
    }) else {
        return;
    };
    let (w, h) = (b.desc.width, b.desc.height);
    let objects::Bits::Owned(bits) = &b.bits else { return };
    let need = (w * h * 4) as usize;
    if g.rgba.len() != need {
        g.rgba = vec![0; need];
        for px in g.rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }
    let r = dirty.intersect(&Rect::new(0, 0, w, h));
    for y in r.top..r.bottom {
        let so = y as usize * b.desc.stride;
        let doff = (y * w) as usize * 4;
        for x in r.left..r.right {
            let i = so + x as usize * 2;
            let v = u16::from_le_bytes([bits[i], bits[i + 1]]) as u32;
            let (r5, g6, b5) = ((v >> 11) & 31, (v >> 5) & 63, v & 31);
            let o = doff + x as usize * 4;
            g.rgba[o] = ((r5 << 3) | (r5 >> 2)) as u8;
            g.rgba[o + 1] = ((g6 << 2) | (g6 >> 4)) as u8;
            g.rgba[o + 2] = ((b5 << 3) | (b5 >> 2)) as u8;
            g.rgba[o + 3] = 255;
        }
    }
    emu.plat.present(w as u32, h as u32, &emu.gdi.rgba, (r.left, r.top, r.right, r.bottom));
}

/// Draws an HICON (LoadIconW/LoadImageW) at (x, y) in logical coordinates, scaled to cx x cy (0 = natural size).
/// For USER (DrawIconEx-style painting, dialog icons). False if `hicon` is not an icon.
pub fn draw_icon(emu: &mut Emu, hdc: u32, x: i32, y: i32, hicon: u32, cx: i32, cy: i32) -> bool {
    images::draw_icon(emu, hdc, x, y, hicon, cx, cy)
}

/// (width, height, hotspot) of an HICON/HCURSOR created by GDI.
pub fn icon_info(emu: &Emu, hicon: u32) -> Option<(i32, i32, (i32, i32))> {
    images::icon_info(emu, hicon)
}

/// (width, height) of the screen.
pub fn screen_size(emu: &Emu) -> (u32, u32) {
    (emu.cfg.screen_width, emu.cfg.screen_height)
}
