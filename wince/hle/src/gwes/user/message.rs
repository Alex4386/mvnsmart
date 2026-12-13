//! Message APIs: GetMessageW, PeekMessageW, PostMessageW, PostThreadMessageW, PostQuitMessage, SendMessageW,
//! SendNotifyMessageW, DispatchMessageW, TranslateMessage, GetMessagePos.

use super::constants::*;
use super::queue::{self, Filter};
use super::types::*;
use super::{input, timer, tree, wndproc};
use crate::api::{ApiCall, ApiResult, WaitSpec};
use crate::emu::Emu;
use crate::kernel::ThreadId;
use crate::mem;

pub fn read_msg(emu: &mut Emu, p: u32) -> Msg {
    let d = mem::read(emu, p, MSG_SIZE as usize);
    let w = |i: usize| wndproc::word_at(&d, i);
    Msg { hwnd: w(0), msg: w(1), wparam: w(2), lparam: w(3), time: w(4), pt: crate::gwes::Point { x: w(5) as i32, y: w(6) as i32 } }
}

pub fn write_msg(emu: &mut Emu, p: u32, m: &Msg) {
    let d = wndproc::words(&[m.hwnd, m.msg, m.wparam, m.lparam, m.time, m.pt.x as u32, m.pt.y as u32]);
    mem::write(emu, p, &d);
}

/// Blocks the calling thread until its queue has something (or a cross-thread send it waits for completes).
pub fn wait_for_messages(tid: ThreadId) -> ApiResult {
    ApiResult::Block(WaitSpec {
        until: Some(Box::new(move |e: &Emu| queue::has_messages(e, tid, QS_ALLINPUT))),
        timeout_ms: None,
    })
}

fn remember(emu: &mut Emu, tid: ThreadId, m: &Msg) {
    queue::queue(&mut emu.user, tid).last = *m;
}

pub fn api_get_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (pmsg, hwnd, min, max) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let f = Filter { hwnd, min, max };
    match queue::next_message(emu, c.tid, f, true) {
        Some(m) => {
            remember(emu, c.tid, &m);
            write_msg(emu, pmsg, &m);
            ApiResult::bool(m.msg != WM_QUIT)
        }
        None => wait_for_messages(c.tid),
    }
}

pub fn api_peek_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (pmsg, hwnd, min, max, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    let f = Filter { hwnd, min, max };
    match queue::next_message(emu, c.tid, f, flags & PM_REMOVE != 0) {
        Some(m) => {
            remember(emu, c.tid, &m);
            write_msg(emu, pmsg, &m);
            ApiResult::Ret(1)
        }
        None => ApiResult::Ret(0),
    }
}

pub fn api_post_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, m, w, l) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if queue::post(emu, c.tid, h, m, w, l) {
        ApiResult::Ret(1)
    } else {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        ApiResult::Ret(0)
    }
}

pub fn api_post_thread_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (tid, m, w, l) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    queue::post_to_thread(emu, tid, 0, m, w, l);
    ApiResult::Ret(1)
}

pub fn api_post_quit_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let code = c.arg(emu, 0);
    queue::queue(&mut emu.user, c.tid).quit = Some(code);
    ApiResult::Void
}

/// SendMessageW. Same thread: direct call. Another thread: queued to the receiver; the sender blocks until the
/// receiver processes it (and meanwhile processes messages sent to itself).
pub fn api_send_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let tid = c.tid;
    if c.retry > 0 {
        if let Some(&id) = emu.user.pending_sends.get(&tid).and_then(|v| v.last()) {
            if let Some(Some(r)) = emu.user.replies.get(&id).copied() {
                emu.user.replies.remove(&id);
                emu.user.pending_sends.get_mut(&tid).unwrap().pop();
                return ApiResult::Ret(r);
            }
            queue::deliver_sent(emu, tid);
            return block_on_reply(id, tid);
        }
    }
    let (h, m, w, l) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if h == HWND_BROADCAST {
        broadcast(emu, tid, m, w, l);
        return ApiResult::Ret(1);
    }
    let Some(target) = tree::win(&emu.user, h).map(|w| w.tid) else {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    };
    if target == tid {
        let Some(p) = tree::win(&emu.user, h).map(|w| w.proc_) else { return ApiResult::Ret(0) };
        return wndproc::call_proc_for(emu, c, p, h, m, w, l);
    }
    let id = emu.user.next_send_id;
    emu.user.next_send_id = id.wrapping_add(1).max(1);
    let msg = Msg { hwnd: h, msg: m, wparam: w, lparam: l, time: timer::now_tick(emu), pt: emu.user.cursor_pos };
    queue::queue(&mut emu.user, target).sent.push_back(SentMsg { id, msg });
    emu.user.replies.insert(id, None);
    emu.user.pending_sends.entry(tid).or_default().push(id);
    block_on_reply(id, tid)
}

/// SendMessageW(HWND_BROADCAST): every top-level window. The caller's own windows are called directly; windows of
/// other threads get the message queued without waiting for them (SendNotifyMessage semantics).
fn broadcast(emu: &mut Emu, tid: ThreadId, m: u32, w: u32, l: u32) {
    for h in emu.user.top_level.clone() {
        let Some(target) = tree::win(&emu.user, h).filter(|x| !x.destroying).map(|x| x.tid) else { continue };
        if target == tid {
            wndproc::send(emu, h, m, w, l);
        } else {
            let msg = Msg { hwnd: h, msg: m, wparam: w, lparam: l, time: timer::now_tick(emu), pt: emu.user.cursor_pos };
            queue::queue(&mut emu.user, target).sent.push_back(SentMsg { id: 0, msg });
        }
    }
}

fn block_on_reply(id: u32, tid: ThreadId) -> ApiResult {
    ApiResult::Block(WaitSpec {
        until: Some(Box::new(move |e: &Emu| {
            matches!(e.user.replies.get(&id), Some(Some(_)) | None) || queue::has_messages(e, tid, QS_SENDMESSAGE)
        })),
        timeout_ms: None,
    })
}

pub fn api_send_notify_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (h, m, w, l) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let Some(target) = tree::win(&emu.user, h).map(|w| w.tid) else { return ApiResult::Ret(0) };
    if target == c.tid {
        wndproc::send(emu, h, m, w, l);
    } else {
        let msg = Msg { hwnd: h, msg: m, wparam: w, lparam: l, time: timer::now_tick(emu), pt: emu.user.cursor_pos };
        queue::queue(&mut emu.user, target).sent.push_back(SentMsg { id: 0, msg });
    }
    ApiResult::Ret(1)
}

/// DispatchMessageW for a message already read from guest memory.
pub fn dispatch(emu: &mut Emu, m: &Msg) -> u32 {
    if m.msg == WM_TIMER && m.lparam != 0 {
        timer::call_timer_proc(emu, m.lparam, m.hwnd, m.wparam);
        return 0;
    }
    if m.hwnd == 0 || !tree::exists(&emu.user, m.hwnd) {
        return 0;
    }
    wndproc::send(emu, m.hwnd, m.msg, m.wparam, m.lparam)
}

pub fn api_dispatch_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let p = c.arg(emu, 0);
    let m = read_msg(emu, p);
    if m.msg == WM_TIMER && m.lparam != 0 {
        let t = timer::now_tick(emu);
        return wndproc::call_proc_for(emu, c, Proc::Guest(m.lparam), m.hwnd, WM_TIMER, m.wparam, t);
    }
    match tree::win(&emu.user, m.hwnd).map(|w| w.proc_) {
        Some(p) if m.hwnd != 0 => wndproc::call_proc_for(emu, c, p, m.hwnd, m.msg, m.wparam, m.lparam),
        _ => ApiResult::Ret(0),
    }
}

/// TranslateMessage: WM_KEYDOWN with a character becomes a WM_CHAR, retrieved next.
pub fn translate(emu: &mut Emu, tid: ThreadId, m: &Msg) -> bool {
    if m.msg != WM_KEYDOWN && m.msg != WM_SYSKEYDOWN {
        return matches!(m.msg, WM_KEYUP | WM_SYSKEYUP);
    }
    if let Some(ch) = input::char_for_key(&emu.user, m.wparam) {
        let msg = if m.msg == WM_KEYDOWN { WM_CHAR } else { WM_SYSCHAR };
        let cm = Msg { msg, wparam: ch, ..*m };
        queue::queue(&mut emu.user, tid).posted.push_front(cm);
    }
    true
}

pub fn api_translate_message(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let m = read_msg(emu, p);
    ApiResult::bool(translate(emu, c.tid, &m))
}

pub fn api_get_message_pos(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let pt = queue::queue(&mut emu.user, c.tid).last.pt;
    ApiResult::Ret((pt.x as u32 & 0xFFFF) | ((pt.y as u32 & 0xFFFF) << 16))
}

pub fn api_get_message_queue_ready_time_stamp(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let t = queue::queue(&mut emu.user, c.tid).last.time;
    ApiResult::Ret(t)
}
