//! coredll exports: shapes, lines, fills, edges, pixels, gradients.

use super::constants::*;
use super::ctx::{dc_brush, dc_pen, draw, target, with_bitmap};
use super::raster::{fill_rect_rop2, gradient_rect, in_clip, Color16};
use super::shapes::{fill_polygon, line, polygon_outline};
use super::surface::Surf;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::gwes::{Point, Rect};
use crate::mem;

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "FillRect", fill_rect);
    t.def(DLL, "Rectangle", rectangle);
    t.def(DLL, "Polygon", polygon);
    t.def(DLL, "Polyline", polyline);
    t.def(DLL, "MoveToEx", move_to_ex);
    t.def(DLL, "LineTo", line_to);
    t.def(DLL, "DrawEdge", draw_edge);
    t.def(DLL, "DrawFocusRect", draw_focus_rect);
    t.def(DLL, "GetPixel", get_pixel);
    t.def(DLL, "GradientFill", gradient_fill);
}

/// Points' bounding box in surface coordinates, grown by the pen width.
fn bounds(pts: &[(i32, i32)], grow: i32) -> Rect {
    let mut r = Rect::default();
    for &(x, y) in pts {
        r = r.union(&Rect::new(x - grow, y - grow, x + grow + 1, y + grow + 1));
    }
    r
}

fn read_points(emu: &mut Emu, p: u32, n: u32) -> Vec<(i32, i32)> {
    let n = n.min(1 << 16) as usize;
    let d = mem::read(emu, p, n * 8);
    d.as_chunks::<8>()
        .0
        .iter()
        .map(|c| (i32::from_le_bytes([c[0], c[1], c[2], c[3]]), i32::from_le_bytes([c[4], c[5], c[6], c[7]])))
        .collect()
}

/// Fills a polygon with the DC brush (ROP2) and outlines it with the DC pen. Points are logical.
pub fn draw_polygon(emu: &mut Emu, hdc: u32, pts: &[(i32, i32)]) -> bool {
    let Some(t) = target(emu, hdc) else { return false };
    let sp: Vec<(i32, i32)> = pts.iter().map(|&(x, y)| (x + t.off.x, y + t.off.y)).collect();
    let pat = dc_brush(emu, &t);
    let pen = dc_pen(emu, &t);
    let grow = pen.as_ref().map_or(0, |p| p.width);
    let op = t.rop2;
    draw(emu, &t, bounds(&sp, grow), |s, clip| {
        fill_polygon(s, clip, &sp, &pat, op);
        if let Some(p) = &pen {
            polygon_outline(s, clip, &sp, p);
        }
    });
    true
}

fn fill_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, p, hbr) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if p == 0 {
        return ApiResult::bool(false);
    }
    let r = Rect::read(emu, p);
    ApiResult::bool(super::fill_rect_brush(emu, hdc, r, hbr))
}

/// BOOL Rectangle(HDC, int l, int t, int r, int b)
fn rectangle(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let (mut l, mut tp, mut r, mut b) = (c.arg_i(emu, 1), c.arg_i(emu, 2), c.arg_i(emu, 3), c.arg_i(emu, 4));
    if l > r {
        std::mem::swap(&mut l, &mut r);
    }
    if tp > b {
        std::mem::swap(&mut tp, &mut b);
    }
    let Some(t) = target(emu, hdc) else { return ApiResult::bool(false) };
    let pat = dc_brush(emu, &t);
    let pen = dc_pen(emu, &t);
    let sr = t.rect(&Rect::new(l, tp, r, b));
    let op = t.rop2;
    draw(emu, &t, sr, |s, clip| match &pen {
        None => fill_rect_rop2(s, clip, &Rect::new(sr.left, sr.top, sr.right - 1, sr.bottom - 1), &pat, op),
        Some(p) => {
            let inner = Rect::new(sr.left + 1, sr.top + 1, sr.right - 1, sr.bottom - 1);
            fill_rect_rop2(s, clip, &inner, &pat, op);
            if sr.width() > 0 && sr.height() > 0 {
                let pts = [(sr.left, sr.top), (sr.right - 1, sr.top), (sr.right - 1, sr.bottom - 1), (sr.left, sr.bottom - 1)];
                polygon_outline(s, clip, &pts, p);
            }
        }
    });
    ApiResult::bool(true)
}

fn polygon(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, p, n) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if p == 0 || n < 2 {
        return ApiResult::bool(false);
    }
    let pts = read_points(emu, p, n);
    ApiResult::bool(draw_polygon(emu, hdc, &pts))
}

/// Draws connected segments with the DC pen; the final point is not drawn.
pub fn draw_polyline(emu: &mut Emu, hdc: u32, pts: &[(i32, i32)]) -> bool {
    let Some(t) = target(emu, hdc) else { return false };
    let Some(pen) = dc_pen(emu, &t) else { return true };
    let sp: Vec<(i32, i32)> = pts.iter().map(|&(x, y)| (x + t.off.x, y + t.off.y)).collect();
    draw(emu, &t, bounds(&sp, pen.width), |s, clip| {
        let mut phase = 0;
        for w in sp.windows(2) {
            line(s, clip, w[0].0, w[0].1, w[1].0, w[1].1, &pen, false, &mut phase);
        }
    });
    true
}

fn polyline(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, p, n) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    if p == 0 || n < 2 {
        return ApiResult::bool(false);
    }
    let pts = read_points(emu, p, n);
    ApiResult::bool(draw_polyline(emu, hdc, &pts))
}

fn move_to_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, x, y, out) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2), c.arg(emu, 3));
    let Some(dc) = emu.gdi.dc_mut(hdc) else { return ApiResult::bool(false) };
    let old = std::mem::replace(&mut dc.st.cur_pos, Point { x, y });
    if out != 0 {
        mem::w32(emu, out, old.x as u32);
        mem::w32(emu, out + 4, old.y as u32);
    }
    ApiResult::bool(true)
}

fn line_to(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, x, y) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    let Some(dc) = emu.gdi.dc_mut(hdc) else { return ApiResult::bool(false) };
    let from = std::mem::replace(&mut dc.st.cur_pos, Point { x, y });
    ApiResult::bool(draw_polyline(emu, hdc, &[(from.x, from.y), (x, y)]))
}

/// BOOL DrawEdge(HDC, LPRECT, UINT edge, UINT flags)
fn draw_edge(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, p, edge, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if p == 0 || emu.gdi.dc(hdc).is_none() {
        return ApiResult::bool(false);
    }
    let r = Rect::read(emu, p);
    let inner = super::edge::draw_edge(emu, hdc, r, edge, flags);
    if flags & BF_ADJUST != 0 {
        inner.write(emu, p);
    }
    ApiResult::bool(true)
}

fn draw_focus_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, p) = (c.arg(emu, 0), c.arg(emu, 1));
    if p == 0 {
        return ApiResult::bool(false);
    }
    let r = Rect::read(emu, p);
    ApiResult::bool(super::edge::draw_focus_rect(emu, hdc, r))
}

fn get_pixel(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, x, y) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    ApiResult::Ret(pixel(emu, hdc, x, y))
}

/// GetPixel: the COLORREF at a logical point, CLR_INVALID outside the clip.
pub fn pixel(emu: &mut Emu, hdc: u32, x: i32, y: i32) -> u32 {
    let Some(t) = target(emu, hdc) else { return CLR_INVALID };
    let (sx, sy) = (x + t.off.x, y + t.off.y);
    if !in_clip(&t.clip, sx, sy) {
        return CLR_INVALID;
    }
    let fmt = t.fmt.clone();
    with_bitmap(emu, t.hbmp, |s: &mut Surf| fmt.to_rgb(s.get(sx, sy))).unwrap_or(CLR_INVALID)
}

/// One TRIVERTEX: (x, y, colour).
pub type Vertex = (i32, i32, Color16);

/// GradientFill for rectangle meshes. Returns false for unsupported modes (triangles: not in CE).
pub fn gradient(emu: &mut Emu, hdc: u32, verts: &[Vertex], rects: &[(u32, u32)], mode: u32) -> bool {
    if mode != GRADIENT_FILL_RECT_H && mode != GRADIENT_FILL_RECT_V {
        return false;
    }
    let Some(t) = target(emu, hdc) else { return false };
    let vertical = mode == GRADIENT_FILL_RECT_V;
    for &(a, b) in rects {
        let (Some(&va), Some(&vb)) = (verts.get(a as usize), verts.get(b as usize)) else { return false };
        // Order the corners; the colours follow their vertices.
        let (c0, c1) = if (vertical && va.1 <= vb.1) || (!vertical && va.0 <= vb.0) { (va.2, vb.2) } else { (vb.2, va.2) };
        let r = Rect::new(va.0.min(vb.0), va.1.min(vb.1), va.0.max(vb.0), va.1.max(vb.1));
        let sr = t.rect(&r);
        draw(emu, &t, sr, |s, clip| gradient_rect(s, clip, &sr, c0, c1, vertical));
    }
    true
}

/// BOOL GradientFill(HDC, PTRIVERTEX, ULONG nVertex, PVOID pMesh, ULONG nMesh, ULONG mode)
fn gradient_fill(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, pv, nv, pm, nm, mode) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4), c.arg(emu, 5));
    if pv == 0 || pm == 0 {
        return ApiResult::bool(false);
    }
    let vd = mem::read(emu, pv, nv.min(4096) as usize * SIZEOF_TRIVERTEX as usize);
    let verts: Vec<Vertex> = vd
        .as_chunks::<{ SIZEOF_TRIVERTEX as usize }>()
        .0
        .iter()
        .map(|v| {
            let i = |o: usize| i32::from_le_bytes([v[o], v[o + 1], v[o + 2], v[o + 3]]);
            let h = |o: usize| u16::from_le_bytes([v[o], v[o + 1]]);
            (i(0), i(4), Color16 { r: h(8), g: h(10), b: h(12) })
        })
        .collect();
    if mode == GRADIENT_FILL_TRIANGLE {
        return ApiResult::bool(false);
    }
    let md = mem::read(emu, pm, nm.min(4096) as usize * SIZEOF_GRADIENT_RECT as usize);
    let rects: Vec<(u32, u32)> = md
        .as_chunks::<{ SIZEOF_GRADIENT_RECT as usize }>()
        .0
        .iter()
        .map(|m| (u32::from_le_bytes([m[0], m[1], m[2], m[3]]), u32::from_le_bytes([m[4], m[5], m[6], m[7]])))
        .collect();
    ApiResult::bool(gradient(emu, hdc, &verts, &rects, mode))
}
