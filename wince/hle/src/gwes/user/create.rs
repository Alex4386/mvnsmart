//! CreateWindowExW and DestroyWindow.

use super::class::{find_class, read_class_ref, ClassRef};
use super::constants::*;
use super::controls::ControlState;
use super::region::RectList;
use super::types::*;
use super::wndproc::{is_internal, send, send_with_struct, words};
use super::{focus, paint, queue, timer, tree, winpos};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::kernel::ThreadId;
use crate::mem;

#[derive(Clone, Debug)]
pub struct CreateParams {
    pub ex_style: u32,
    pub class: ClassRef,
    pub name: String,
    pub style: u32,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub parent: u32,
    pub menu: u32,
    pub hinstance: u32,
    pub param: u32,
    /// Guest pointers for CREATESTRUCTW (0 if the strings only exist on the Rust side).
    pub name_ptr: u32,
    pub class_ptr: u32,
}

const CW_DEFAULT: i32 = CW_USEDEFAULT as i32;

/// Creates a window on thread `tid`. Returns the HWND or 0 (with the error code).
pub fn create_window(emu: &mut Emu, tid: ThreadId, p: &CreateParams) -> Result<u32, u32> {
    let Some(class) = find_class(&emu.user, &p.class) else { return Err(ERROR_CANNOT_FIND_WND_CLASS) };
    let (parent, owner) = if p.style & WS_CHILD != 0 {
        if !tree::exists(&emu.user, p.parent) {
            return Err(ERROR_INVALID_WINDOW_HANDLE);
        }
        (p.parent, 0)
    } else {
        let owner = if p.parent != 0 { tree::top_level_of(&emu.user, p.parent) } else { 0 };
        (0, owner)
    };
    let work = paint::screen_rect(emu);
    let top = parent == 0;
    let (mut x, mut y) = (p.x, p.y);
    if x == CW_DEFAULT {
        (x, y) = if top { (work.left, work.top) } else { (0, 0) };
    }
    let (mut w, mut h) = (p.w, p.h);
    if w == CW_DEFAULT {
        (w, h) = if top { (work.width(), work.height()) } else { (0, 0) };
    }
    let cls = super::class::class_of(&emu.user, class).unwrap().clone();
    let hwnd = emu.user.next_hwnd;
    emu.user.next_hwnd += 4;
    let win = Window {
        hwnd,
        class,
        style: p.style & !WS_VISIBLE,
        ex_style: p.ex_style,
        id: p.menu,
        parent,
        owner,
        children: Vec::new(),
        rect: Rect::new(x, y, x + w.max(0), y + h.max(0)),
        text: p.name.clone(),
        proc_: cls.proc_,
        extra: vec![0; cls.wnd_extra as usize],
        userdata: 0,
        tid,
        hinstance: p.hinstance,
        update: RectList::default(),
        erase: false,
        nc_dirty: true,
        no_redraw: false,
        destroying: false,
        font: 0,
        vscroll: ScrollInfo { max: 100, ..Default::default() },
        hscroll: ScrollInfo { max: 100, ..Default::default() },
        paint_dc: 0,
        ctl: ControlState::None,
    };
    emu.user.windows.insert(hwnd, win);
    // Children go below their siblings (creation order = GW_CHILD/GW_HWNDNEXT order, as on Windows).
    let after = if p.style & WS_CHILD != 0 { HWND_BOTTOM } else { HWND_TOP };
    tree::link(&mut emu.user, hwnd, after);
    queue::queue(&mut emu.user, tid);

    let r = if is_internal(emu, hwnd) {
        send(emu, hwnd, WM_CREATE, 0, 0)
    } else {
        let cs = [p.param, p.hinstance, p.menu, p.parent, h as u32, w as u32, y as u32, x as u32, p.style, p.name_ptr, p.class_ptr, p.ex_style];
        let mut data = words(&cs);
        send_with_struct(emu, hwnd, WM_CREATE, 0, &mut data)
    };
    if !tree::exists(&emu.user, hwnd) {
        return Err(ERROR_INVALID_WINDOW_HANDLE);
    }
    if r == 0xFFFF_FFFF {
        destroy_window(emu, hwnd);
        return Err(ERROR_INVALID_PARAMETER);
    }
    winpos::notify_size_move(emu, hwnd);
    if p.style & WS_VISIBLE != 0 && tree::exists(&emu.user, hwnd) {
        let activate = top && p.ex_style & WS_EX_NOACTIVATE == 0;
        winpos::show(emu, hwnd, true, activate);
    }
    if tree::exists(&emu.user, hwnd) { Ok(hwnd) } else { Err(ERROR_INVALID_WINDOW_HANDLE) }
}

pub fn destroy_window(emu: &mut Emu, hwnd: u32) -> bool {
    let Some(w) = tree::win(&emu.user, hwnd) else { return false };
    if w.destroying {
        return true;
    }
    let was_visible = tree::is_visible(&emu.user, hwnd);
    let old_rect = tree::window_rect(&emu.user, hwnd);
    let is_top = w.parent == 0;
    let parent = w.parent;

    // Owned top-level windows go first.
    let owned: Vec<u32> = emu.user.windows.values().filter(|o| o.owner == hwnd && o.parent == 0).map(|o| o.hwnd).collect();
    for o in owned {
        destroy_window(emu, o);
    }
    // The focus leaves the window being destroyed (WM_KILLFOCUS to it) and goes to its parent, as hiding a child
    // does on Windows; a destroyed top-level window leaves no focus (activation below picks the next one).
    let f = emu.user.focus;
    if f != 0 && (f == hwnd || tree::is_child(&emu.user, hwnd, f)) {
        let alive = |u: &super::UserState, h: u32| tree::win(u, h).is_some_and(|w| !w.destroying);
        let to = if !is_top && alive(&emu.user, parent) { parent } else { 0 };
        focus::set_focus(emu, to);
    }
    let Some(w) = tree::win_mut(&mut emu.user, hwnd) else { return true };
    if w.destroying {
        return true;
    }
    w.style &= !WS_VISIBLE;
    let all = tree::subtree(&emu.user, hwnd);
    for &h in &all {
        tree::win_mut(&mut emu.user, h).unwrap().destroying = true;
    }
    if all.contains(&emu.user.capture) {
        focus::release_capture(emu);
    }
    if all.contains(&emu.user.focus) {
        emu.user.focus = 0;
    }
    if is_top && emu.user.active == hwnd {
        focus::activate_next(emu, hwnd);
    }
    for &h in &all {
        if tree::exists(&emu.user, h) {
            send(emu, h, WM_DESTROY, 0, 0);
        }
    }
    for &h in all.iter().rev() {
        if tree::exists(&emu.user, h) {
            send(emu, h, WM_NCDESTROY, 0, 0);
        }
    }
    for &h in all.iter().rev() {
        if tree::exists(&emu.user, h) {
            tree::unlink(&mut emu.user, h);
            emu.user.windows.remove(&h);
        }
        timer::kill_window_timers(emu, h);
        queue::purge_window(&mut emu.user, h);
        if emu.user.capture == h {
            emu.user.capture = 0;
        }
        if emu.user.focus == h {
            emu.user.focus = 0;
        }
        if emu.user.active == h {
            emu.user.active = 0;
        }
    }
    if was_visible {
        paint::expose(emu, old_rect);
    }
    true
}

pub fn api_create_window_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let a: Vec<u32> = (0..12).map(|i| c.arg(emu, i)).collect();
    let class = read_class_ref(emu, a[1]);
    let name = if a[2] != 0 { mem::wstr(emu, a[2], None) } else { String::new() };
    let p = CreateParams {
        ex_style: a[0],
        class,
        name,
        style: a[3],
        x: a[4] as i32,
        y: a[5] as i32,
        w: a[6] as i32,
        h: a[7] as i32,
        parent: a[8],
        menu: a[9],
        hinstance: a[10],
        param: a[11],
        name_ptr: a[2],
        class_ptr: a[1],
    };
    match create_window(emu, c.tid, &p) {
        Ok(h) => ApiResult::Ret(h),
        Err(e) => {
            c.set_last_error(emu, e);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_destroy_window(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let hwnd = c.arg(emu, 0);
    if !destroy_window(emu, hwnd) {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(1)
}
