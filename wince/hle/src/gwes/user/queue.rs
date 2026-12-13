//! Per-thread message queues and message retrieval in Windows order: sent messages, posted messages, WM_QUIT,
//! input, WM_PAINT, WM_TIMER.

use super::constants::*;
use super::types::*;
use super::{class, focus, input, nonclient, paint, timer, tree, wndproc, UserState};
use crate::emu::Emu;
use crate::kernel::ThreadId;

/// GetMessage/PeekMessage filter.
#[derive(Clone, Copy, Debug, Default)]
pub struct Filter {
    pub hwnd: u32,
    pub min: u32,
    pub max: u32,
}

impl Filter {
    pub fn any() -> Filter {
        Filter::default()
    }
    fn range(&self, msg: u32) -> bool {
        (self.min == 0 && self.max == 0) || (self.min <= msg && msg <= self.max)
    }
    /// True if `hwnd` passes the window filter: the window itself or one of its descendants (as on Windows).
    pub fn window_ok(&self, u: &UserState, hwnd: u32) -> bool {
        match self.hwnd {
            0 => true,
            // -1: only messages posted with a NULL hwnd (thread messages).
            0xFFFF_FFFF => hwnd == 0,
            h => hwnd == h || (hwnd != 0 && tree::is_child(u, h, hwnd)),
        }
    }
    pub fn accepts(&self, u: &UserState, m: &Msg) -> bool {
        self.window_ok(u, m.hwnd) && self.range(m.msg)
    }
}

pub fn queue(u: &mut UserState, tid: ThreadId) -> &mut Queue {
    u.queues.entry(tid).or_default()
}

fn is_nc(msg: u32) -> bool {
    (WM_NCMOUSEMOVE..=WM_NCLBUTTONUP).contains(&msg)
}

fn is_key(msg: u32) -> bool {
    (WM_KEYFIRST..=WM_KEYLAST).contains(&msg)
}

/// Posts to a thread's queue. hwnd 0 posts a thread message to `tid`.
pub fn post_to_thread(emu: &mut Emu, tid: ThreadId, hwnd: u32, msg: u32, wp: u32, lp: u32) {
    let m = Msg { hwnd, msg, wparam: wp, lparam: lp, time: timer::now_tick(emu), pt: emu.user.cursor_pos };
    queue(&mut emu.user, tid).posted.push_back(m);
}

/// PostMessageW: hwnd 0 = the calling thread; HWND_BROADCAST (0xFFFF) = every top-level window.
pub fn post(emu: &mut Emu, caller: ThreadId, hwnd: u32, msg: u32, wp: u32, lp: u32) -> bool {
    if hwnd == 0 {
        post_to_thread(emu, caller, 0, msg, wp, lp);
        return true;
    }
    if hwnd == HWND_BROADCAST {
        for h in emu.user.top_level.clone() {
            let tid = tree::win(&emu.user, h).unwrap().tid;
            post_to_thread(emu, tid, h, msg, wp, lp);
        }
        return true;
    }
    let Some(tid) = tree::win(&emu.user, hwnd).map(|w| w.tid) else { return false };
    post_to_thread(emu, tid, hwnd, msg, wp, lp);
    true
}

/// Processes every message other threads sent to `tid`, storing the replies.
pub fn deliver_sent(emu: &mut Emu, tid: ThreadId) {
    loop {
        let Some(s) = emu.user.queues.get_mut(&tid).and_then(|q| q.sent.pop_front()) else { return };
        let r = wndproc::send(emu, s.msg.hwnd, s.msg.msg, s.msg.wparam, s.msg.lparam);
        if s.id != 0 {
            emu.user.replies.insert(s.id, Some(r));
        }
    }
}

/// Cooks a removed pointer message: double clicks, activation of the clicked top-level window, focus.
fn cook_input(emu: &mut Emu, mut m: Msg) -> Msg {
    if m.msg == WM_LBUTTONDOWN && tree::exists(&emu.user, m.hwnd) {
        let dbl = tree::win(&emu.user, m.hwnd)
            .and_then(|w| class::class_of(&emu.user, w.class))
            .is_some_and(|c| c.style & CS_DBLCLKS != 0);
        let lc = emu.user.last_click;
        let now = m.time as f64;
        let close = (m.pt.x - lc.pt.x).abs() <= METRIC_DOUBLECLK && (m.pt.y - lc.pt.y).abs() <= METRIC_DOUBLECLK;
        if dbl && lc.hwnd == m.hwnd && now - lc.time <= DOUBLE_CLICK_MS && close {
            m.msg = WM_LBUTTONDBLCLK;
            emu.user.last_click = ClickInfo::default();
        } else {
            emu.user.last_click = ClickInfo { hwnd: m.hwnd, time: now, pt: m.pt };
        }
        let top = tree::top_level_of(&emu.user, m.hwnd);
        if top != 0 && top != emu.user.active && emu.user.capture == 0 {
            let ma = wndproc::send(emu, m.hwnd, WM_MOUSEACTIVATE, top, (m.msg << 16) | HTCLIENT as u32);
            const MA_NOACTIVATE: u32 = 3;
            const MA_NOACTIVATEANDEAT: u32 = 4;
            if ma != MA_NOACTIVATE && ma != MA_NOACTIVATEANDEAT {
                focus::activate(emu, top, WA_CLICKACTIVE);
            }
        }
    }
    m
}

/// Retrieves the next message for `tid` matching `f`. With `remove`, posted/input messages are taken out of the
/// queue and timers are reset. Frame drawing and non-client input are handled here and never returned.
pub fn next_message(emu: &mut Emu, tid: ThreadId, f: Filter, remove: bool) -> Option<Msg> {
    loop {
        deliver_sent(emu, tid);
        queue(&mut emu.user, tid);
        let u = &emu.user;
        let posted_at = u.queues[&tid].posted.iter().position(|m| f.accepts(u, m));
        let input_at = u.queues[&tid].input.iter().position(|m| !is_nc(m.msg) && f.accepts(u, m));
        let q = queue(&mut emu.user, tid);
        if let Some(i) = posted_at {
            let m = if remove { q.posted.remove(i).unwrap() } else { q.posted[i] };
            return Some(m);
        }
        if let Some(code) = q.quit {
            if f.range(WM_QUIT) {
                if remove {
                    q.quit = None;
                }
                return Some(Msg { hwnd: 0, msg: WM_QUIT, wparam: code, ..Default::default() });
            }
        }
        let nc_first = q.input.front().is_some_and(|m| is_nc(m.msg));
        if nc_first && remove {
            let m = q.input.pop_front().unwrap();
            input::handle_nc(emu, m);
            continue;
        }
        if let Some(i) = input_at {
            if !remove {
                return Some(q.input[i]);
            }
            let m = q.input.remove(i).unwrap();
            if !tree::exists(&emu.user, m.hwnd) && !is_key(m.msg) {
                continue;
            }
            return Some(cook_input(emu, m));
        }
        if f.range(WM_PAINT) {
            let pend = paint::pending(&emu.user, tid).filter(|&h| f.hwnd == 0 || f.hwnd == h || tree::is_child(&emu.user, f.hwnd, h));
            if let Some(h) = pend {
                let w = tree::win(&emu.user, h).unwrap();
                if w.update.is_empty() {
                    nonclient::draw(emu, h);
                    continue;
                }
                let m = Msg { hwnd: h, msg: WM_PAINT, time: timer::now_tick(emu), pt: emu.user.cursor_pos, ..Default::default() };
                return Some(m);
            }
        }
        if f.range(WM_TIMER) {
            let u = &emu.user;
            let pos = u.timers.iter().position(|t| t.tid == tid && t.ready && f.window_ok(u, t.hwnd));
            if let Some(i) = pos {
                let t = emu.user.timers[i];
                if remove {
                    emu.user.timers[i].ready = false;
                }
                let m = Msg { hwnd: t.hwnd, msg: WM_TIMER, wparam: t.id, lparam: t.proc_, time: timer::now_tick(emu), pt: emu.user.cursor_pos };
                return Some(m);
            }
        }
        return None;
    }
}

/// QS_* status of a thread's queue.
pub fn has_messages(emu: &Emu, tid: ThreadId, mask: u32) -> bool {
    let u = &emu.user;
    if let Some(q) = u.queues.get(&tid) {
        if mask & QS_SENDMESSAGE != 0 && !q.sent.is_empty() {
            return true;
        }
        if mask & QS_POSTMESSAGE != 0 && (!q.posted.is_empty() || q.quit.is_some()) {
            return true;
        }
        if mask & QS_KEY != 0 && q.input.iter().any(|m| is_key(m.msg)) {
            return true;
        }
        if mask & QS_MOUSE != 0 && q.input.iter().any(|m| !is_key(m.msg)) {
            return true;
        }
    }
    if mask & QS_TIMER != 0 && u.timers.iter().any(|t| t.tid == tid && t.ready) {
        return true;
    }
    mask & QS_PAINT != 0 && paint::pending(u, tid).is_some()
}

/// Removes posted and input messages of destroyed windows.
pub fn purge_window(u: &mut UserState, hwnd: u32) {
    let mut dead = Vec::new();
    for q in u.queues.values_mut() {
        q.posted.retain(|m| m.hwnd != hwnd);
        q.input.retain(|m| m.hwnd != hwnd);
        dead.extend(q.sent.iter().filter(|s| s.msg.hwnd == hwnd && s.id != 0).map(|s| s.id));
        q.sent.retain(|s| s.msg.hwnd != hwnd);
    }
    for id in dead {
        u.replies.insert(id, Some(0));
    }
}
