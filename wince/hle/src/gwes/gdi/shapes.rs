//! Lines (Bresenham, dashed, wide) and polygons (scanline, ALTERNATE). Independent of Emu.

use super::constants::{DASH_OFF, DASH_ON};
use super::raster::{fill_rect_rop2, plot, Pat};
use super::surface::Surf;
use crate::gwes::Rect;

/// A pen resolved to the destination's native format.
#[derive(Clone, Debug, PartialEq)]
pub struct PenDraw {
    pub color: u32,
    pub width: i32,
    pub dash: bool,
    /// Native background colour drawn in dash gaps (OPAQUE background mode), else None.
    pub gap: Option<u32>,
    pub rop2: u32,
}

/// Draws a line from (x0, y0) to (x1, y1). The end point is drawn only with `include_last`.
/// `dash_phase` carries the dash position across connected segments.
#[allow(clippy::too_many_arguments)]
pub fn line(s: &mut Surf, clip: &[Rect], x0: i32, y0: i32, x1: i32, y1: i32, pen: &PenDraw, include_last: bool, dash_phase: &mut i32) {
    let dx = (x1 - x0).abs();
    let dy = -(y1 - y0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    let (mut x, mut y) = (x0, y0);
    let dashed = pen.dash && pen.width <= 1;
    loop {
        let last = x == x1 && y == y1;
        if last && !include_last {
            break;
        }
        let on = !dashed || (*dash_phase % (DASH_ON + DASH_OFF)) < DASH_ON;
        if on {
            stamp(s, clip, x, y, pen.color, pen.width, pen.rop2);
        } else if let Some(g) = pen.gap {
            stamp(s, clip, x, y, g, 1, pen.rop2);
        }
        *dash_phase += 1;
        if last {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

fn stamp(s: &mut Surf, clip: &[Rect], x: i32, y: i32, v: u32, width: i32, op: u32) {
    if width <= 1 {
        plot(s, clip, x, y, v, op);
        return;
    }
    // Wide pens: a round nib of diameter `width` centred on the point.
    let r0 = width / 2;
    let rr = (width * width) as i64;
    for oy in 0..width {
        for ox in 0..width {
            let cx = (2 * ox - width + 1) as i64;
            let cy = (2 * oy - width + 1) as i64;
            if cx * cx + cy * cy <= rr {
                plot(s, clip, x - r0 + ox, y - r0 + oy, v, op);
            }
        }
    }
}

/// Fills a polygon with the ALTERNATE (even-odd) rule, sampling pixel centres: a pixel is inside when its centre is.
pub fn fill_polygon(s: &mut Surf, clip: &[Rect], pts: &[(i32, i32)], pat: &Pat, op: u32) {
    if pts.len() < 3 || pat.is_none() {
        return;
    }
    let ymin = pts.iter().map(|p| p.1).min().unwrap();
    let ymax = pts.iter().map(|p| p.1).max().unwrap();
    let mut xs: Vec<i32> = Vec::new();
    for y in ymin..ymax {
        let cy = y as f64 + 0.5;
        xs.clear();
        for i in 0..pts.len() {
            let (ax, ay) = pts[i];
            let (bx, by) = pts[(i + 1) % pts.len()];
            if ay == by {
                continue;
            }
            let (lo, hi) = if ay < by { ((ax, ay), (bx, by)) } else { ((bx, by), (ax, ay)) };
            if cy < lo.1 as f64 || cy >= hi.1 as f64 {
                continue;
            }
            let t = (cy - lo.1 as f64) / (hi.1 - lo.1) as f64;
            let x = lo.0 as f64 + t * (hi.0 - lo.0) as f64;
            // Pixel x is inside the span [xa, xb) when its centre x + 0.5 is.
            xs.push((x - 0.5).ceil() as i32);
        }
        xs.sort_unstable();
        for pair in xs.as_chunks::<2>().0 {
            if pair[1] > pair[0] {
                fill_rect_rop2(s, clip, &Rect::new(pair[0], y, pair[1], y + 1), pat, op);
            }
        }
    }
}

/// Outline of a closed polygon (every vertex drawn once).
pub fn polygon_outline(s: &mut Surf, clip: &[Rect], pts: &[(i32, i32)], pen: &PenDraw) {
    let mut phase = 0;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        line(s, clip, a.0, a.1, b.0, b.1, pen, false, &mut phase);
    }
}
