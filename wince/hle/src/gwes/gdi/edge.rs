//! DrawEdge and DrawFocusRect.

use super::constants::*;
use super::ctx::{draw, target};
use super::raster::{fill_rect, xor_dotted_frame, Pat};
use super::shapes::{line, PenDraw};
use super::stock::sys_color;
use crate::emu::Emu;
use crate::gwes::Rect;

/// (top-left colour, bottom-right colour) of one border ring, as COLOR_xxx indices.
fn ring_colors(edge: u32, outer: bool, flags: u32) -> Option<(u32, u32)> {
    let soft = flags & BF_SOFT != 0;
    if outer {
        if flags & BF_MONO != 0 {
            return (edge & (BDR_RAISEDOUTER | BDR_SUNKENOUTER) != 0).then_some((COLOR_WINDOWFRAME, COLOR_WINDOWFRAME));
        }
        if flags & BF_FLAT != 0 {
            return (edge & (BDR_RAISEDOUTER | BDR_SUNKENOUTER) != 0).then_some((COLOR_BTNSHADOW, COLOR_BTNSHADOW));
        }
        if edge & BDR_RAISEDOUTER != 0 {
            Some((if soft { COLOR_BTNHIGHLIGHT } else { COLOR_3DLIGHT }, COLOR_3DDKSHADOW))
        } else if edge & BDR_SUNKENOUTER != 0 {
            Some((if soft { COLOR_3DDKSHADOW } else { COLOR_BTNSHADOW }, COLOR_BTNHIGHLIGHT))
        } else {
            None
        }
    } else {
        if flags & BF_MONO != 0 {
            return (edge & (BDR_RAISEDINNER | BDR_SUNKENINNER) != 0).then_some((COLOR_WINDOW, COLOR_WINDOW));
        }
        if flags & BF_FLAT != 0 {
            return (edge & (BDR_RAISEDINNER | BDR_SUNKENINNER) != 0).then_some((COLOR_BTNFACE, COLOR_BTNFACE));
        }
        if edge & BDR_RAISEDINNER != 0 {
            Some((if soft { COLOR_3DLIGHT } else { COLOR_BTNHIGHLIGHT }, COLOR_BTNSHADOW))
        } else if edge & BDR_SUNKENINNER != 0 {
            Some((if soft { COLOR_BTNSHADOW } else { COLOR_3DDKSHADOW }, COLOR_3DLIGHT))
        } else {
            None
        }
    }
}

/// DrawEdge. Returns the rectangle reduced by the drawn borders (for BF_ADJUST).
pub fn draw_edge(emu: &mut Emu, hdc: u32, r: Rect, edge: u32, flags: u32) -> Rect {
    let Some(t) = target(emu, hdc) else { return r };
    let mut inner = r;
    let sr = t.rect(&r);
    if flags & BF_DIAGONAL != 0 {
        if let Some((_, rb)) = ring_colors(edge, true, flags) {
            let pen = PenDraw { color: t.native(sys_color(rb)), width: 1, dash: false, gap: None, rop2: R2_COPYPEN };
            draw(emu, &t, sr, |s, clip| {
                let mut ph = 0;
                line(s, clip, sr.left, sr.bottom - 1, sr.right - 1, sr.top, &pen, false, &mut ph);
            });
        }
        return r;
    }
    let mut rings = Vec::new();
    for outer in [true, false] {
        if let Some((lt, rb)) = ring_colors(edge, outer, flags) {
            rings.push((t.native(sys_color(lt)), t.native(sys_color(rb))));
        }
    }
    let middle = (flags & BF_MIDDLE != 0).then(|| t.native(sys_color(if flags & BF_MONO != 0 { COLOR_WINDOW } else { COLOR_BTNFACE })));
    let mut cur = sr;
    let mut steps = Vec::new();
    for (lt, rb) in rings {
        steps.push((cur, lt, rb));
        if flags & BF_LEFT != 0 {
            cur.left += 1;
        }
        if flags & BF_TOP != 0 {
            cur.top += 1;
        }
        if flags & BF_RIGHT != 0 {
            cur.right -= 1;
        }
        if flags & BF_BOTTOM != 0 {
            cur.bottom -= 1;
        }
    }
    let fin = cur;
    draw(emu, &t, sr, |s, clip| {
        for (q, lt, rb) in &steps {
            let (lt, rb) = (Pat::Solid(*lt), Pat::Solid(*rb));
            if flags & BF_TOP != 0 {
                fill_rect(s, clip, &Rect::new(q.left, q.top, q.right, q.top + 1), &lt, 0xF0);
            }
            if flags & BF_LEFT != 0 {
                fill_rect(s, clip, &Rect::new(q.left, q.top, q.left + 1, q.bottom), &lt, 0xF0);
            }
            if flags & BF_BOTTOM != 0 {
                fill_rect(s, clip, &Rect::new(q.left, q.bottom - 1, q.right, q.bottom), &rb, 0xF0);
            }
            if flags & BF_RIGHT != 0 {
                fill_rect(s, clip, &Rect::new(q.right - 1, q.top, q.right, q.bottom), &rb, 0xF0);
            }
        }
        if let Some(m) = middle {
            fill_rect(s, clip, &fin, &Pat::Solid(m), 0xF0);
        }
    });
    if flags & BF_ADJUST != 0 {
        inner = fin.offset(-t.off.x, -t.off.y);
    }
    inner
}

/// DrawFocusRect: XOR dotted frame.
pub fn draw_focus_rect(emu: &mut Emu, hdc: u32, r: Rect) -> bool {
    let Some(t) = target(emu, hdc) else { return false };
    let sr = t.rect(&r);
    draw(emu, &t, sr, |s, clip| xor_dotted_frame(s, clip, &sr));
    true
}
