//! The window tree: z-order lists, ancestry, coordinates, visibility, stacking and hit testing. Pure functions over
//! UserState (no guest calls).

use super::constants::*;
use super::nonclient;
use super::types::*;
use super::UserState;
use crate::gwes::{Point, Rect};

pub fn win(u: &UserState, hwnd: u32) -> Option<&Window> {
    u.windows.get(&hwnd)
}

pub fn win_mut(u: &mut UserState, hwnd: u32) -> Option<&mut Window> {
    u.windows.get_mut(&hwnd)
}

pub fn exists(u: &UserState, hwnd: u32) -> bool {
    hwnd != 0 && u.windows.contains_key(&hwnd)
}

pub fn parent(u: &UserState, hwnd: u32) -> u32 {
    win(u, hwnd).map_or(0, |w| w.parent)
}

/// The z-ordered list `hwnd` lives in (topmost first).
pub fn siblings(u: &UserState, hwnd: u32) -> Vec<u32> {
    match win(u, hwnd) {
        Some(w) if w.parent != 0 => win(u, w.parent).map_or_else(Vec::new, |p| p.children.clone()),
        _ => u.top_level.clone(),
    }
}

fn list_mut(u: &mut UserState, parent: u32) -> &mut Vec<u32> {
    if parent != 0 {
        if let Some(p) = u.windows.get_mut(&parent) {
            return &mut p.children;
        }
    }
    &mut u.top_level
}

pub fn unlink(u: &mut UserState, hwnd: u32) {
    let p = parent(u, hwnd);
    list_mut(u, p).retain(|&h| h != hwnd);
}

fn is_topmost(u: &UserState, hwnd: u32) -> bool {
    win(u, hwnd).is_some_and(|w| w.parent == 0 && w.ex_style & WS_EX_TOPMOST != 0)
}

/// Inserts `hwnd` (already unlinked) into its parent's list. `after`: HWND_TOP, HWND_BOTTOM, HWND_TOPMOST,
/// HWND_NOTOPMOST or a sibling to insert below. Top-level topmost windows stay above the others.
pub fn link(u: &mut UserState, hwnd: u32, after: u32) {
    let p = parent(u, hwnd);
    let topmost = is_topmost(u, hwnd);
    let list: Vec<u32> = if p != 0 { win(u, p).map_or_else(Vec::new, |w| w.children.clone()) } else { u.top_level.clone() };
    // First index a non-topmost window may occupy (only top-level lists have a topmost band).
    let band = if p == 0 { list.iter().take_while(|&&h| is_topmost(u, h)).count() } else { 0 };
    let idx = match after {
        HWND_TOP | HWND_TOPMOST | HWND_NOTOPMOST => {
            if topmost { 0 } else { band }
        }
        HWND_BOTTOM => {
            if topmost { band } else { list.len() }
        }
        sib => match list.iter().position(|&h| h == sib) {
            Some(i) => {
                let i = i + 1;
                if topmost { i.min(band) } else { i.max(band) }
            }
            None => {
                if topmost { 0 } else { band }
            }
        },
    };
    let l = list_mut(u, p);
    let idx = idx.min(l.len());
    l.insert(idx, hwnd);
}

pub fn is_child(u: &UserState, parent_hwnd: u32, hwnd: u32) -> bool {
    let mut h = parent(u, hwnd);
    while h != 0 {
        if h == parent_hwnd {
            return true;
        }
        h = parent(u, h);
    }
    false
}

pub fn top_level_of(u: &UserState, hwnd: u32) -> u32 {
    let mut h = hwnd;
    while let Some(w) = win(u, h) {
        if w.parent == 0 {
            return h;
        }
        h = w.parent;
    }
    0
}

pub fn is_visible(u: &UserState, hwnd: u32) -> bool {
    let mut h = hwnd;
    loop {
        match win(u, h) {
            Some(w) if w.style & WS_VISIBLE != 0 => {
                if w.parent == 0 {
                    return true;
                }
                h = w.parent;
            }
            _ => return false,
        }
    }
}

pub fn is_enabled(u: &UserState, hwnd: u32) -> bool {
    win(u, hwnd).is_some_and(|w| w.style & WS_DISABLED == 0)
}

/// Client rectangle in window coordinates.
pub fn client_in_window(w: &Window) -> Rect {
    let (l, t, r, b) = nonclient::insets(w.style, w.ex_style);
    let wr = Rect::new(0, 0, w.rect.width(), w.rect.height());
    let c = Rect::new(l, t, wr.right - r, wr.bottom - b);
    Rect::new(c.left, c.top, c.right.max(c.left), c.bottom.max(c.top))
}

/// Screen position of the top-left of `hwnd`'s client area.
pub fn client_origin(u: &UserState, hwnd: u32) -> Point {
    let Some(w) = win(u, hwnd) else { return Point::default() };
    let c = client_in_window(w);
    let wr = window_rect(u, hwnd);
    Point { x: wr.left + c.left, y: wr.top + c.top }
}

/// Window rectangle in screen coordinates.
pub fn window_rect(u: &UserState, hwnd: u32) -> Rect {
    let Some(w) = win(u, hwnd) else { return Rect::default() };
    if w.parent == 0 {
        return w.rect;
    }
    let o = client_origin(u, w.parent);
    w.rect.offset(o.x, o.y)
}

/// Client rectangle in screen coordinates.
pub fn client_rect_screen(u: &UserState, hwnd: u32) -> Rect {
    let Some(w) = win(u, hwnd) else { return Rect::default() };
    let c = client_in_window(w);
    let o = client_origin(u, hwnd);
    Rect::new(o.x, o.y, o.x + c.width(), o.y + c.height())
}

/// Client size (GetClientRect).
pub fn client_size(u: &UserState, hwnd: u32) -> (i32, i32) {
    win(u, hwnd).map_or((0, 0), |w| {
        let c = client_in_window(w);
        (c.width(), c.height())
    })
}

/// Area of the screen `hwnd` may draw on: `r` (screen) intersected with every ancestor's client area and the screen.
pub fn clip_to_ancestors(u: &UserState, hwnd: u32, r: Rect, screen: Rect) -> Rect {
    let mut c = r.intersect(&screen);
    let mut h = parent(u, hwnd);
    while h != 0 {
        c = c.intersect(&client_rect_screen(u, h));
        h = parent(u, h);
    }
    c
}

/// `hwnd` and all its descendants, parents first.
pub fn subtree(u: &UserState, hwnd: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut stack = vec![hwnd];
    while let Some(h) = stack.pop() {
        if let Some(w) = win(u, h) {
            out.push(h);
            for &c in w.children.iter().rev() {
                stack.push(c);
            }
        }
    }
    out
}

fn stack_into(u: &UserState, list: &[u32], out: &mut Vec<u32>) {
    for &h in list.iter().rev() {
        if let Some(w) = win(u, h) {
            if w.style & WS_VISIBLE != 0 {
                out.push(h);
                stack_into(u, &w.children, out);
            }
        }
    }
}

/// Every visible window, bottom-most first (painter's order: parents before children, lower siblings first).
pub fn stacking(u: &UserState) -> Vec<u32> {
    let mut out = Vec::new();
    stack_into(u, &u.top_level, &mut out);
    out
}

/// True for windows that let pointer input fall through (HTTRANSPARENT): statics without SS_NOTIFY and group boxes.
pub fn is_transparent(u: &UserState, w: &Window) -> bool {
    let builtin = u.classes.get(w.class).and_then(|c| c.as_ref()).map(|c| c.proc_);
    match builtin {
        Some(Proc::Internal(InternalProc::Static)) => w.style & SS_NOTIFY == 0,
        Some(Proc::Internal(InternalProc::Button)) => w.style & BS_TYPEMASK == BS_GROUPBOX,
        _ => false,
    }
}

fn hit_in(u: &UserState, list: &[u32], pt: Point) -> Option<u32> {
    for &h in list {
        let Some(w) = win(u, h) else { continue };
        if w.style & WS_VISIBLE == 0 || !window_rect(u, h).contains(pt.x, pt.y) || is_transparent(u, w) {
            continue;
        }
        if w.style & WS_DISABLED == 0 && client_rect_screen(u, h).contains(pt.x, pt.y) {
            if let Some(c) = hit_in(u, &w.children, pt) {
                return Some(c);
            }
        }
        return Some(h);
    }
    None
}

/// The deepest visible window under a screen point, not descending into disabled windows.
pub fn window_from_point(u: &UserState, pt: Point) -> Option<u32> {
    hit_in(u, &u.top_level, pt)
}

/// Direct child of `parent` under a point in `parent`'s client coordinates (ChildWindowFromPoint), or `parent`.
pub fn child_from_point(u: &UserState, parent_hwnd: u32, pt: Point) -> u32 {
    let o = client_origin(u, parent_hwnd);
    let sp = Point { x: pt.x + o.x, y: pt.y + o.y };
    let Some(w) = win(u, parent_hwnd) else { return 0 };
    for &c in &w.children {
        if window_rect(u, c).contains(sp.x, sp.y) {
            return c;
        }
    }
    if window_rect(u, parent_hwnd).contains(sp.x, sp.y) { parent_hwnd } else { 0 }
}
