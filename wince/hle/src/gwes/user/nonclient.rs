//! Non-client area: frame metrics, caption (with the CE close and OK buttons), window scroll bars, hit testing and
//! drawing.

use super::constants::*;
use super::types::*;
use super::{gfx, tree};
use crate::emu::Emu;
use crate::gwes::{Point, Rect};

/// Hit code of the CE caption OK button (WS_EX_CAPTIONOKBTN); not a Windows HT value, internal only.
pub const HT_OKBUTTON: i32 = 0x1000;

fn has_caption(style: u32) -> bool {
    style & WS_CAPTION == WS_CAPTION
}

fn border_width(style: u32, ex: u32) -> i32 {
    if ex & WS_EX_DLGMODALFRAME != 0 || (style & WS_DLGFRAME != 0 && style & WS_BORDER == 0) {
        METRIC_DLGFRAME
    } else if style & WS_BORDER != 0 {
        METRIC_BORDER
    } else {
        0
    }
}

/// Frame insets (left, top, right, bottom) without scroll bars (AdjustWindowRectEx).
pub fn frame_insets(style: u32, ex: u32) -> (i32, i32, i32, i32) {
    let mut b = border_width(style, ex);
    if ex & WS_EX_CLIENTEDGE != 0 {
        b += METRIC_EDGE;
    }
    if ex & WS_EX_STATICEDGE != 0 {
        b += METRIC_BORDER;
    }
    let cap = if has_caption(style) { METRIC_CAPTION } else { 0 };
    (b, b + cap, b, b)
}

/// Insets of the client area inside the window rectangle, scroll bars included.
pub fn insets(style: u32, ex: u32) -> (i32, i32, i32, i32) {
    let (l, t, mut r, mut b) = frame_insets(style, ex);
    if style & WS_VSCROLL != 0 {
        r += METRIC_SCROLL;
    }
    if style & WS_HSCROLL != 0 {
        b += METRIC_SCROLL;
    }
    (l, t, r, b)
}

/// Caption bar in window coordinates.
fn caption_rect(w: &Window) -> Option<Rect> {
    if !has_caption(w.style) {
        return None;
    }
    let b = border_width(w.style, w.ex_style);
    Some(Rect::new(b, b, w.rect.width() - b, b + METRIC_CAPTION))
}

fn close_button(w: &Window) -> Option<Rect> {
    let c = caption_rect(w)?;
    if w.style & WS_SYSMENU == 0 {
        return None;
    }
    let s = METRIC_CAPTION - 4;
    Some(Rect::new(c.right - 2 - s, c.top + 2, c.right - 2, c.top + 2 + s))
}

fn ok_button(w: &Window) -> Option<Rect> {
    let c = caption_rect(w)?;
    if w.ex_style & WS_EX_CAPTIONOKBTN == 0 {
        return None;
    }
    let s = METRIC_CAPTION - 4;
    let right = close_button(w).map_or(c.right - 2, |x| x.left - 2);
    Some(Rect::new(right - s - 8, c.top + 2, right, c.top + 2 + s))
}

/// Window scroll bar rectangles (vertical, horizontal) in window coordinates.
pub fn scrollbar_rects(w: &Window) -> (Option<Rect>, Option<Rect>) {
    let c = tree::client_in_window(w);
    let v = (w.style & WS_VSCROLL != 0).then(|| Rect::new(c.right, c.top, c.right + METRIC_SCROLL, c.bottom));
    let h = (w.style & WS_HSCROLL != 0).then(|| Rect::new(c.left, c.bottom, c.right, c.bottom + METRIC_SCROLL));
    (v, h)
}

/// WM_NCHITTEST for a screen point.
pub fn hit_test(u: &super::UserState, hwnd: u32, pt: Point) -> i32 {
    let Some(w) = tree::win(u, hwnd) else { return HTNOWHERE };
    let wr = tree::window_rect(u, hwnd);
    if !wr.contains(pt.x, pt.y) {
        return HTNOWHERE;
    }
    let p = Point { x: pt.x - wr.left, y: pt.y - wr.top };
    if tree::client_in_window(w).contains(p.x, p.y) {
        return HTCLIENT;
    }
    if close_button(w).is_some_and(|r| r.contains(p.x, p.y)) {
        return HTCLOSE;
    }
    if ok_button(w).is_some_and(|r| r.contains(p.x, p.y)) {
        return HT_OKBUTTON;
    }
    if caption_rect(w).is_some_and(|r| r.contains(p.x, p.y)) {
        return HTCAPTION;
    }
    let (v, h) = scrollbar_rects(w);
    if v.is_some_and(|r| r.contains(p.x, p.y)) {
        return HTVSCROLL;
    }
    if h.is_some_and(|r| r.contains(p.x, p.y)) {
        return HTHSCROLL;
    }
    HTBORDER
}

/// Pieces of a scroll bar: the two arrow buttons, the track between them and the thumb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollParts {
    pub up: Rect,
    pub down: Rect,
    pub track: Rect,
    pub thumb: Rect,
}

/// Internal code for a press on the thumb (the SB_* codes cover the other parts).
pub const SB_HIT_THUMB: u32 = 0x100;

pub fn scroll_parts(r: Rect, vert: bool, si: &ScrollInfo) -> ScrollParts {
    let (len, thick) = if vert { (r.height(), r.width()) } else { (r.width(), r.height()) };
    let arrow = thick.min(len / 2).max(0);
    let track_len = (len - 2 * arrow).max(0);
    let range = (si.max - si.min + 1).max(1) as i64;
    let mut thumb = if si.page > 0 { (track_len as i64 * si.page as i64 / range) as i32 } else { thick };
    thumb = thumb.max(thick.min(8)).min(track_len);
    let span = (si.max_pos() - si.min).max(0) as i64;
    let off = if span > 0 { ((si.pos - si.min).max(0) as i64 * (track_len - thumb) as i64 / span) as i32 } else { 0 };
    let seg = |a: i32, b: i32| if vert { Rect::new(r.left, r.top + a, r.right, r.top + b) } else { Rect::new(r.left + a, r.top, r.left + b, r.bottom) };
    ScrollParts {
        up: seg(0, arrow),
        down: seg(len - arrow, len),
        track: seg(arrow, len - arrow),
        thumb: seg(arrow + off, arrow + off + thumb),
    }
}

/// SB_LINEUP / SB_LINEDOWN / SB_PAGEUP / SB_PAGEDOWN / SB_HIT_THUMB for a point.
pub fn scroll_hit(p: &ScrollParts, vert: bool, pt: Point) -> Option<u32> {
    if p.up.contains(pt.x, pt.y) {
        return Some(SB_LINEUP);
    }
    if p.down.contains(pt.x, pt.y) {
        return Some(SB_LINEDOWN);
    }
    if p.thumb.contains(pt.x, pt.y) {
        return Some(SB_HIT_THUMB);
    }
    if p.track.contains(pt.x, pt.y) {
        let before = if vert { pt.y < p.thumb.top } else { pt.x < p.thumb.left };
        return Some(if before { SB_PAGEUP } else { SB_PAGEDOWN });
    }
    None
}

/// Scroll position for a thumb whose leading edge is at `coord` (same axis as the bar, same coordinates as `p`).
pub fn pos_from_thumb(p: &ScrollParts, vert: bool, si: &ScrollInfo, coord: i32) -> i32 {
    let (t0, tlen, th) = if vert {
        (p.track.top, p.track.height(), p.thumb.height())
    } else {
        (p.track.left, p.track.width(), p.thumb.width())
    };
    let free = (tlen - th).max(1) as i64;
    let span = (si.max_pos() - si.min) as i64;
    si.clamp(si.min + (((coord - t0) as i64).clamp(0, free) * span / free) as i32)
}

/// Draws a scroll bar into `hdc` (logical coordinates).
pub fn draw_scrollbar(emu: &mut Emu, hdc: u32, r: Rect, vert: bool, si: &ScrollInfo, enabled: bool) {
    let p = scroll_parts(r, vert, si);
    gfx::fill_sys(emu, hdc, p.track, COLOR_SCROLLBAR);
    for (b, glyph) in [(p.up, if vert { "^" } else { "<" }), (p.down, if vert { "v" } else { ">" })] {
        gfx::fill_sys(emu, hdc, b, COLOR_BTNFACE);
        gfx::edge(emu, hdc, b, EDGE_RAISED, BF_RECT);
        let c = gfx::sys_color(emu, if enabled { COLOR_BTNTEXT } else { COLOR_GRAYTEXT });
        gfx::set_text_color(emu, hdc, c);
        gfx::set_bk_mode(emu, hdc, TRANSPARENT);
        gfx::text(emu, hdc, glyph, b, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    }
    if enabled && si.max > si.min && !p.thumb.is_empty() {
        gfx::fill_sys(emu, hdc, p.thumb, COLOR_BTNFACE);
        gfx::edge(emu, hdc, p.thumb, EDGE_RAISED, BF_RECT);
    }
}

/// Draws the frame, caption and window scroll bars of `hwnd` if they need it.
pub fn draw(emu: &mut Emu, hwnd: u32) {
    let Some(w) = tree::win_mut(&mut emu.user, hwnd) else { return };
    w.nc_dirty = false;
    let (style, ex) = (w.style, w.ex_style);
    let (l, t, r, b) = insets(style, ex);
    if l == 0 && t == 0 && r == 0 && b == 0 {
        return;
    }
    let wr = tree::window_rect(&emu.user, hwnd);
    let (sw, sh) = crate::gwes::gdi::screen_size(emu);
    let clip = tree::clip_to_ancestors(&emu.user, hwnd, wr, Rect::new(0, 0, sw as i32, sh as i32));
    if clip.is_empty() || !tree::is_visible(&emu.user, hwnd) {
        return;
    }
    let hdc = gfx::screen_dc(emu, hwnd, Point { x: wr.left, y: wr.top }, clip);
    if hdc == 0 {
        return;
    }
    let w = tree::win(&emu.user, hwnd).unwrap();
    let full = Rect::new(0, 0, wr.width(), wr.height());
    let bw = border_width(style, ex);
    let caption = caption_rect(w);
    let (close, ok) = (close_button(w), ok_button(w));
    let (vs, hs) = scrollbar_rects(w);
    let (vsi, hsi) = (w.vscroll, w.hscroll);
    let text = w.text.clone();
    let font = w.font;
    let enabled = w.style & WS_DISABLED == 0;
    let active = tree::top_level_of(&emu.user, hwnd) == emu.user.active;
    if bw > 0 {
        let c = gfx::sys_color(emu, COLOR_WINDOWFRAME);
        for i in 0..bw {
            gfx::frame(emu, hdc, Rect::new(i, i, full.right - i, full.bottom - i), c);
        }
    }
    let mut inner = Rect::new(bw, bw + caption.map_or(0, |c| c.height()), full.right - bw, full.bottom - bw);
    if ex & WS_EX_STATICEDGE != 0 {
        gfx::frame(emu, hdc, inner, gfx::sys_color(emu, COLOR_BTNSHADOW));
        inner = Rect::new(inner.left + 1, inner.top + 1, inner.right - 1, inner.bottom - 1);
    }
    if ex & WS_EX_CLIENTEDGE != 0 {
        gfx::edge(emu, hdc, inner, EDGE_SUNKEN, BF_RECT);
    }
    if let Some(cap) = caption {
        gfx::fill_sys(emu, hdc, cap, if active { COLOR_ACTIVECAPTION } else { COLOR_INACTIVECAPTION });
        let tc = gfx::sys_color(emu, if active { COLOR_CAPTIONTEXT } else { COLOR_INACTIVECAPTIONTEXT });
        gfx::set_text_color(emu, hdc, tc);
        gfx::set_bk_mode(emu, hdc, TRANSPARENT);
        let old = gfx::select_font(emu, hdc, font);
        let mut tr = Rect::new(cap.left + 4, cap.top, cap.right - 4, cap.bottom);
        if let Some(o) = ok.or(close) {
            tr.right = o.left - 2;
        }
        gfx::text(emu, hdc, &text, tr, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        for (btn, label) in [(close, "X"), (ok, "OK")] {
            if let Some(b) = btn {
                gfx::fill_sys(emu, hdc, b, COLOR_BTNFACE);
                gfx::edge(emu, hdc, b, EDGE_RAISED, BF_RECT);
                let c = gfx::sys_color(emu, COLOR_BTNTEXT);
                gfx::set_text_color(emu, hdc, c);
                gfx::text(emu, hdc, label, b, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
        }
        gfx::select_font(emu, hdc, old);
    }
    if let Some(v) = vs {
        draw_scrollbar(emu, hdc, v, true, &vsi, enabled);
    }
    if let Some(h) = hs {
        draw_scrollbar(emu, hdc, h, false, &hsi, enabled);
    }
    if let (Some(v), Some(h)) = (vs, hs) {
        gfx::fill_sys(emu, hdc, Rect::new(v.left, h.top, v.right, h.bottom), COLOR_BTNFACE);
    }
    gfx::release_dc(emu, hdc);
}
