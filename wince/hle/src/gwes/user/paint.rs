//! Painting coordination: update regions, WM_PAINT/WM_ERASEBKGND, BeginPaint/EndPaint, GetDC/GetWindowDC/ReleaseDC,
//! InvalidateRect/ValidateRect, GetUpdateRgn/GetUpdateRect, UpdateWindow, RedrawWindow, ScrollWindowEx.

use super::constants::*;
use super::region::RectList;
use super::wndproc::send;
use super::{gfx, nonclient, tree, UserState};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::{gdi, Point, Rect};
use crate::kernel::ThreadId;
use crate::mem;

pub fn screen_rect(emu: &Emu) -> Rect {
    let (w, h) = gdi::screen_size(emu);
    Rect::new(0, 0, w as i32, h as i32)
}

/// Adds a screen area to every visible window it touches, from `from` (an index into the stacking order) upwards.
fn spread(u: &mut UserState, stack: &[u32], from: usize, area: Rect, erase: bool) {
    for &h in &stack[from..] {
        if tree::window_rect(u, h).intersect(&area).is_empty() {
            continue;
        }
        let c = tree::client_rect_screen(u, h);
        let part = c.intersect(&area);
        let frame_hit = tree::window_rect(u, h) != c;
        let w = tree::win_mut(u, h).unwrap();
        if frame_hit {
            w.nc_dirty = true;
        }
        if !part.is_empty() {
            w.update.add(part.offset(-c.left, -c.top));
            w.erase |= erase;
        }
    }
}

/// InvalidateRect semantics: `r` in client coordinates (None = whole client area). Windows drawn above the area
/// (children and overlapping windows) are invalidated too, since a DC's clip cannot exclude them.
pub fn invalidate(emu: &mut Emu, hwnd: u32, r: Option<Rect>, erase: bool) {
    let u = &mut emu.user;
    let Some(w) = tree::win(u, hwnd) else { return };
    if w.no_redraw {
        return;
    }
    let (cw, ch) = tree::client_size(u, hwnd);
    let full = Rect::new(0, 0, cw, ch);
    let area = r.map_or(full, |r| r.intersect(&full));
    if area.is_empty() {
        return;
    }
    let w = tree::win_mut(u, hwnd).unwrap();
    w.update.add(area);
    w.erase |= erase;
    if !tree::is_visible(u, hwnd) {
        return;
    }
    let o = tree::client_origin(u, hwnd);
    let screen_area = tree::clip_to_ancestors(u, hwnd, area.offset(o.x, o.y), Rect::new(i32::MIN / 2, i32::MIN / 2, i32::MAX / 2, i32::MAX / 2));
    let stack = tree::stacking(u);
    if let Some(i) = stack.iter().position(|&h| h == hwnd) {
        spread(u, &stack, i + 1, screen_area, erase);
    }
}

/// Invalidates the frame of a window (caption text, scroll bars, style changes).
pub fn invalidate_frame(emu: &mut Emu, hwnd: u32) {
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        w.nc_dirty = true;
    }
}

/// A screen area was uncovered (a window moved, shrank, hid or was destroyed): every window under it repaints, and
/// parts no top-level window covers get the desktop background.
pub fn expose(emu: &mut Emu, area: Rect) {
    let area = area.intersect(&screen_rect(emu));
    if area.is_empty() {
        return;
    }
    let stack = tree::stacking(&emu.user);
    spread(&mut emu.user, &stack, 0, area, true);
    let mut bare = RectList::default();
    bare.add(area);
    for &h in &emu.user.top_level {
        if tree::is_visible(&emu.user, h) {
            bare.subtract(&tree::window_rect(&emu.user, h));
        }
    }
    if !bare.is_empty() {
        let hdc = gfx::screen_dc(emu, 0, Point::default(), area);
        for r in bare.rects.clone() {
            gfx::fill_sys(emu, hdc, r, COLOR_BACKGROUND);
        }
        gfx::release_dc(emu, hdc);
    }
    gfx::invalidate_screen(emu, area);
}

pub fn validate(emu: &mut Emu, hwnd: u32, r: Option<Rect>) {
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        match r {
            Some(r) => w.update.subtract(&r),
            None => w.update.clear(),
        }
        if w.update.is_empty() {
            w.erase = false;
        }
    }
}

/// The first window of `tid` (painter's order) needing WM_PAINT or frame drawing.
pub fn pending(u: &UserState, tid: ThreadId) -> Option<u32> {
    tree::stacking(u).into_iter().find(|&h| {
        let w = tree::win(u, h).unwrap();
        w.tid == tid && !w.destroying && (!w.update.is_empty() || w.nc_dirty)
    })
}

/// Visible client area of `hwnd` on the screen.
pub fn visible_client(emu: &Emu, hwnd: u32) -> Rect {
    if !tree::is_visible(&emu.user, hwnd) {
        return Rect::default();
    }
    let c = tree::client_rect_screen(&emu.user, hwnd);
    tree::clip_to_ancestors(&emu.user, hwnd, c, screen_rect(emu))
}

/// Internal BeginPaint: draws the frame if needed, takes the update region, erases. Returns (hdc, paint rect in
/// client coordinates, fErase for PAINTSTRUCT).
pub fn begin(emu: &mut Emu, hwnd: u32) -> (u32, Rect, bool) {
    if tree::win(&emu.user, hwnd).is_some_and(|w| w.nc_dirty) {
        nonclient::draw(emu, hwnd);
    }
    let Some(w) = tree::win_mut(&mut emu.user, hwnd) else { return (0, Rect::default(), false) };
    let bounds = w.update.bounds();
    let erase = w.erase;
    w.update.clear();
    w.erase = false;
    let o = tree::client_origin(&emu.user, hwnd);
    let (cw, ch) = tree::client_size(&emu.user, hwnd);
    let paint = bounds.intersect(&Rect::new(0, 0, cw, ch));
    let clip = visible_client(emu, hwnd).intersect(&paint.offset(o.x, o.y));
    let hdc = gfx::screen_dc(emu, hwnd, o, clip);
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        w.paint_dc = hdc;
    }
    let mut f_erase = erase;
    if erase {
        f_erase = send(emu, hwnd, WM_ERASEBKGND, hdc, 0) == 0;
    }
    (hdc, paint, f_erase)
}

pub fn end(emu: &mut Emu, hwnd: u32, hdc: u32) {
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        if w.paint_dc == hdc {
            w.paint_dc = 0;
        }
    }
    gfx::release_dc(emu, hdc);
    if !emu.user.headless && hdc != 0 {
        let r = visible_client(emu, hwnd);
        gfx::invalidate_screen(emu, r);
    }
}

/// Sends WM_PAINT now if the window has an update region (and draws its frame).
pub fn update_now(emu: &mut Emu, hwnd: u32) {
    let Some(w) = tree::win(&emu.user, hwnd) else { return };
    if !tree::is_visible(&emu.user, hwnd) {
        return;
    }
    if w.nc_dirty {
        nonclient::draw(emu, hwnd);
    }
    if tree::win(&emu.user, hwnd).is_some_and(|w| !w.update.is_empty()) {
        send(emu, hwnd, WM_PAINT, 0, 0);
    }
}

/// DC on a window's client area (GetDC). hwnd 0 = the whole screen.
pub fn get_dc(emu: &mut Emu, hwnd: u32) -> u32 {
    if hwnd == 0 || hwnd == super::winapi::DESKTOP_HWND {
        let s = screen_rect(emu);
        return gfx::screen_dc(emu, 0, Point::default(), s);
    }
    if !tree::exists(&emu.user, hwnd) {
        return 0;
    }
    let o = tree::client_origin(&emu.user, hwnd);
    let clip = visible_client(emu, hwnd);
    gfx::screen_dc(emu, hwnd, o, clip)
}

pub fn api_begin_paint(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hwnd, ps) = (c.arg(emu, 0), c.arg(emu, 1));
    if !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    let (hdc, r, erase) = begin(emu, hwnd);
    mem::fill(emu, ps, PAINTSTRUCT_SIZE as usize, 0);
    mem::w32(emu, ps, hdc);
    mem::w32(emu, ps + 4, erase as u32);
    r.write(emu, ps + 8);
    ApiResult::Ret(hdc)
}

pub fn api_end_paint(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, ps) = (c.arg(emu, 0), c.arg(emu, 1));
    let hdc = mem::r32(emu, ps);
    end(emu, hwnd, hdc);
    ApiResult::Ret(1)
}

pub fn api_get_dc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hwnd = c.arg(emu, 0);
    ApiResult::Ret(get_dc(emu, hwnd))
}

pub fn api_get_window_dc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hwnd = c.arg(emu, 0);
    if hwnd == 0 || hwnd == super::winapi::DESKTOP_HWND {
        return ApiResult::Ret(get_dc(emu, 0));
    }
    if !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    let wr = tree::window_rect(&emu.user, hwnd);
    let clip = if tree::is_visible(&emu.user, hwnd) { tree::clip_to_ancestors(&emu.user, hwnd, wr, screen_rect(emu)) } else { Rect::default() };
    ApiResult::Ret(gfx::screen_dc(emu, hwnd, Point { x: wr.left, y: wr.top }, clip))
}

pub fn api_release_dc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 1);
    if hdc == 0 {
        return ApiResult::Ret(0);
    }
    gfx::release_dc(emu, hdc);
    ApiResult::Ret(1)
}

fn opt_rect(emu: &mut Emu, p: u32) -> Option<Rect> {
    if p == 0 { None } else { Some(Rect::read(emu, p)) }
}

pub fn api_invalidate_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, pr, erase) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) != 0);
    let r = opt_rect(emu, pr);
    if hwnd == 0 || hwnd == super::winapi::DESKTOP_HWND {
        // Invalidate every top-level window (and therefore everything).
        for h in emu.user.top_level.clone() {
            for d in tree::subtree(&emu.user, h) {
                invalidate(emu, d, None, erase);
                invalidate_frame(emu, d);
            }
        }
        return ApiResult::Ret(1);
    }
    if !tree::exists(&emu.user, hwnd) {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    }
    invalidate(emu, hwnd, r, erase);
    ApiResult::Ret(1)
}

pub fn api_validate_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, pr) = (c.arg(emu, 0), c.arg(emu, 1));
    let r = opt_rect(emu, pr);
    validate(emu, hwnd, r);
    ApiResult::Ret(tree::exists(&emu.user, hwnd) as u32)
}

pub fn api_update_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let hwnd = c.arg(emu, 0);
    if !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    for h in tree::subtree(&emu.user, hwnd) {
        update_now(emu, h);
    }
    ApiResult::Ret(1)
}

pub fn api_get_update_rgn(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, hrgn, erase) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) != 0);
    let Some(w) = tree::win(&emu.user, hwnd) else { return ApiResult::Ret(0) };
    let rects = w.update.rects.clone();
    let kind = w.update.complexity();
    if !gdi::set_region_rects(emu, hrgn, &rects) {
        return ApiResult::Ret(0);
    }
    if erase {
        erase_now(emu, hwnd);
    }
    ApiResult::Ret(kind)
}

/// Sends WM_ERASEBKGND for a pending erase (GetUpdateRgn/GetUpdateRect with bErase).
fn erase_now(emu: &mut Emu, hwnd: u32) {
    let Some(w) = tree::win_mut(&mut emu.user, hwnd) else { return };
    if !w.erase {
        return;
    }
    w.erase = false;
    let b = w.update.bounds();
    let o = tree::client_origin(&emu.user, hwnd);
    let clip = visible_client(emu, hwnd).intersect(&b.offset(o.x, o.y));
    let hdc = gfx::screen_dc(emu, hwnd, o, clip);
    send(emu, hwnd, WM_ERASEBKGND, hdc, 0);
    gfx::release_dc(emu, hdc);
}

pub fn api_get_update_rect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hwnd, pr, erase) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) != 0);
    let Some(w) = tree::win(&emu.user, hwnd) else { return ApiResult::Ret(0) };
    let b = w.update.bounds();
    if pr != 0 {
        b.write(emu, pr);
    }
    if erase {
        erase_now(emu, hwnd);
    }
    ApiResult::Ret(!b.is_empty() as u32)
}

/// RedrawWindow(hWnd, lprcUpdate, hrgnUpdate, flags). Regions are treated as the whole client area.
pub fn api_redraw_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hwnd, pr, hrgn, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let r = if hrgn != 0 { None } else { opt_rect(emu, pr) };
    if !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    let targets = if flags & RDW_ALLCHILDREN != 0 { tree::subtree(&emu.user, hwnd) } else { vec![hwnd] };
    for h in &targets {
        let rr = if *h == hwnd { r } else { None };
        if flags & RDW_INVALIDATE != 0 {
            invalidate(emu, *h, rr, flags & RDW_ERASE != 0);
        }
        if flags & RDW_FRAME != 0 {
            invalidate_frame(emu, *h);
        }
        if flags & RDW_VALIDATE != 0 {
            validate(emu, *h, rr);
        }
    }
    if flags & (RDW_UPDATENOW | RDW_ERASENOW) != 0 {
        for h in targets {
            update_now(emu, h);
        }
    }
    ApiResult::Ret(1)
}

/// ScrollWindowEx(hWnd, dx, dy, prcScroll, prcClip, hrgnUpdate, prcUpdate, flags). The screen bits are not moved;
/// the scrolled area is invalidated instead (and children move with SW_SCROLLCHILDREN).
pub fn api_scroll_window_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hwnd = c.arg(emu, 0);
    let (dx, dy) = (c.arg_i(emu, 1), c.arg_i(emu, 2));
    let (pscroll, pclip, hrgn, pupd, flags) = (c.arg(emu, 3), c.arg(emu, 4), c.arg(emu, 5), c.arg(emu, 6), c.arg(emu, 7));
    if !tree::exists(&emu.user, hwnd) {
        return ApiResult::Ret(0);
    }
    let (cw, ch) = tree::client_size(&emu.user, hwnd);
    let mut area = opt_rect(emu, pscroll).unwrap_or(Rect::new(0, 0, cw, ch)).intersect(&Rect::new(0, 0, cw, ch));
    if let Some(clip) = opt_rect(emu, pclip) {
        area = area.intersect(&clip);
    }
    if flags & SW_SCROLLCHILDREN != 0 {
        let kids = tree::win(&emu.user, hwnd).map(|w| w.children.clone()).unwrap_or_default();
        for k in kids {
            if let Some(w) = tree::win_mut(&mut emu.user, k) {
                w.rect = w.rect.offset(dx, dy);
            }
        }
    }
    if hrgn != 0 {
        gdi::set_region_rects(emu, hrgn, &[area]);
    }
    if pupd != 0 {
        area.write(emu, pupd);
    }
    // Without moving bits the whole area is stale, so it is always invalidated (SW_INVALIDATE or not).
    invalidate(emu, hwnd, Some(area), flags & SW_ERASE != 0);
    ApiResult::Ret(if area.is_empty() { NULLREGION } else { SIMPLEREGION })
}
