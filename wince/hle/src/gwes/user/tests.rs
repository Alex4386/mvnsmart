//! Headless integration tests (see `UserState::headless`): guest window procedures are replaced by
//! `UserState::test_proc` and recorded in `UserState::test_log`.

use super::class::{register_class, ClassRef};
use super::constants::*;
use super::create::{create_window, destroy_window, CreateParams};
use super::queue::{next_message, Filter};
use super::types::*;
use super::*;
use crate::api::{ApiCall, ApiResult};
use crate::emu::{Config, Emu, InputEvent, PointerAction};
use crate::gwes::Point;
use crate::testing::fake_emu;

const T1: ThreadId = 1;
const T2: ThreadId = 2;
const GUEST_PROC: u32 = 0x0001_2340;
const TEST_CLASS: &str = "TestWnd";
const WM_APP_PING: u32 = WM_USER + 1;
const WM_APP_INNER: u32 = WM_USER + 2;

fn emu() -> Emu {
    let (mut e, _) = fake_emu(Config { screen_width: 480, screen_height: 272, ..Default::default() });
    e.user.headless = true;
    e.user.cur_tid = T1;
    register_class(
        &mut e.user,
        Class {
            name: TEST_CLASS.into(),
            atom: 0,
            style: CS_DBLCLKS,
            proc_: Proc::Guest(GUEST_PROC),
            cls_extra: Vec::new(),
            wnd_extra: 0,
            hinstance: 0,
            icon: 0,
            cursor: 0,
            brush: 0,
            menu_name: 0,
            builtin: false,
        },
    )
    .unwrap();
    e.user.test_proc = Some(test_proc);
    e
}

/// The stand-in guest procedure: DefWindowProc, plus a nested send for WM_APP_PING.
fn test_proc(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    match msg {
        WM_APP_PING => 2 * wndproc::send(emu, wp, WM_APP_INNER, 0, lp),
        WM_APP_INNER => lp + 1,
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn make(e: &mut Emu, tid: ThreadId, parent: u32, style: u32, x: i32, y: i32, w: i32, h: i32) -> u32 {
    let p = CreateParams {
        ex_style: 0,
        class: ClassRef::Name(TEST_CLASS.into()),
        name: String::new(),
        style,
        x,
        y,
        w,
        h,
        parent,
        menu: 0,
        hinstance: 0,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    e.user.cur_tid = tid;
    create_window(e, tid, &p).expect("create_window")
}

fn top(e: &mut Emu, x: i32, y: i32, w: i32, h: i32) -> u32 {
    make(e, T1, 0, WS_POPUP | WS_VISIBLE, x, y, w, h)
}

fn call(tid: ThreadId, retry: u32, args: [u32; 4]) -> ApiCall {
    ApiCall { dll: "coredll.dll", name: "test", tid, retry, timed_out: false, sp: 0, regs: args }
}

fn drain(e: &mut Emu, tid: ThreadId) -> Vec<u32> {
    let mut out = Vec::new();
    while let Some(m) = next_message(e, tid, Filter::any(), true) {
        out.push(m.msg);
        if m.msg == WM_PAINT {
            paint::validate(e, m.hwnd, None);
        }
        if out.len() > 64 {
            break;
        }
    }
    out
}

#[test]
fn window_tree_and_z_order() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 100, 100);
    let b = top(&mut e, 50, 50, 100, 100);
    assert!(a >= 0x0003_0004 && b != a);
    // The newest top-level window is on top.
    assert_eq!(e.user.top_level[..2], [b, a]);
    assert_eq!(tree::window_from_point(&e.user, Point { x: 60, y: 60 }), Some(b));

    // Children are kept in creation order (GW_CHILD = first created).
    let c1 = make(&mut e, T1, a, WS_CHILD | WS_VISIBLE, 0, 0, 10, 10);
    let c2 = make(&mut e, T1, a, WS_CHILD | WS_VISIBLE, 0, 0, 10, 10);
    assert_eq!(winapi::get_window(&e.user, a, GW_CHILD), c1);
    assert_eq!(winapi::get_window(&e.user, c1, GW_HWNDNEXT), c2);
    assert_eq!(winapi::get_window(&e.user, c2, GW_HWNDPREV), c1);
    assert!(tree::is_child(&e.user, a, c2));
    assert!(!tree::is_child(&e.user, b, c2));

    // Raising A puts it above B.
    assert!(winpos::set_window_pos(&mut e, a, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE));
    assert_eq!(e.user.top_level[..2], [a, b]);
    assert_eq!(tree::window_from_point(&e.user, Point { x: 60, y: 60 }), Some(a));

    // Destruction: WM_DESTROY parent first, WM_NCDESTROY children first.
    e.user.test_log.clear();
    assert!(destroy_window(&mut e, a));
    let order: Vec<(u32, u32)> =
        e.user.test_log.iter().filter(|m| m.1 == WM_DESTROY || m.1 == WM_NCDESTROY).map(|m| (m.0, m.1)).collect();
    assert_eq!(
        order,
        [(a, WM_DESTROY), (c1, WM_DESTROY), (c2, WM_DESTROY), (c2, WM_NCDESTROY), (c1, WM_NCDESTROY), (a, WM_NCDESTROY)]
    );
    assert!(!tree::exists(&e.user, a) && !tree::exists(&e.user, c1) && !tree::exists(&e.user, c2));
    assert_eq!(e.user.top_level, [b]);
}

#[test]
fn create_sends_create_then_size() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 100, 80);
    let msgs: Vec<u32> = e.user.test_log.iter().filter(|m| m.0 == a).map(|m| m.1).collect();
    let pos = |m: u32| msgs.iter().position(|&x| x == m).unwrap_or_else(|| panic!("missing {m:#x}"));
    assert!(pos(WM_CREATE) < pos(WM_SIZE));
    assert!(pos(WM_SIZE) < pos(WM_SHOWWINDOW) || !msgs.contains(&WM_SHOWWINDOW));
}

#[test]
fn message_retrieval_order() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 100, 100);
    drain(&mut e, T1);
    e.user.focus = a;

    // Timer, paint, input, quit and posted messages, queued in the "wrong" order.
    timer::set_timer(&mut e, T1, a, 7, 10, 0);
    timer::tick(&mut e, 1000.0);
    paint::invalidate(&mut e, a, None, true);
    input::inject(&mut e, InputEvent::Key { down: true, vk: VK_RETURN, ch: Some('\r') });
    let mut c = call(T1, 0, [5, 0, 0, 0]);
    assert!(matches!(message::api_post_quit_message(&mut e, &mut c), ApiResult::Void));
    assert!(queue::post(&mut e, T1, a, WM_APP_PING, 0, 0));
    assert!(queue::post(&mut e, T1, a, WM_APP_INNER, 0, 0));

    let got = drain(&mut e, T1);
    assert_eq!(got, [WM_APP_PING, WM_APP_INNER, WM_QUIT, WM_KEYDOWN, WM_PAINT, WM_TIMER]);
    assert!(next_message(&mut e, T1, Filter::any(), true).is_none());

    // The timer fires again after its period, not before.
    timer::tick(&mut e, 1005.0);
    assert!(next_message(&mut e, T1, Filter::any(), false).is_none());
    timer::tick(&mut e, 1010.0);
    assert_eq!(next_message(&mut e, T1, Filter::any(), true).map(|m| (m.msg, m.wparam)), Some((WM_TIMER, 7)));
    assert!(timer::kill_timer(&mut e, T1, a, 7));
    assert_eq!(timer::next_due(&mut e), f64::INFINITY);
}

#[test]
fn message_filters() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 100, 100);
    let b = top(&mut e, 100, 0, 100, 100);
    drain(&mut e, T1);
    queue::post(&mut e, T1, a, WM_APP_PING, 1, 0);
    queue::post(&mut e, T1, b, WM_APP_PING, 2, 0);
    queue::post(&mut e, T1, a, WM_APP_INNER, 3, 0);
    let f = Filter { hwnd: b, min: 0, max: 0 };
    assert_eq!(next_message(&mut e, T1, f, true).map(|m| m.wparam), Some(2));
    let f = Filter { hwnd: 0, min: WM_APP_INNER, max: WM_APP_INNER };
    assert_eq!(next_message(&mut e, T1, f, false).map(|m| m.wparam), Some(3));
    assert_eq!(next_message(&mut e, T1, f, true).map(|m| m.wparam), Some(3));
    assert_eq!(next_message(&mut e, T1, Filter::any(), true).map(|m| m.wparam), Some(1));
    assert!(!has_messages(&e, T1, QS_POSTMESSAGE));
}

#[test]
fn send_message_nesting_same_thread() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 10, 10);
    let b = top(&mut e, 0, 0, 10, 10);
    e.user.test_log.clear();
    let mut c = call(T1, 0, [a, WM_APP_PING, b, 20]);
    let r = message::api_send_message(&mut e, &mut c);
    assert!(matches!(r, ApiResult::Ret(42)));
    // The inner send runs while the outer one is still in progress.
    assert_eq!(e.user.test_log, [(a, WM_APP_PING, b, 20), (b, WM_APP_INNER, 0, 20)]);
}

#[test]
fn send_message_across_threads_blocks_until_replied() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 10, 10);
    let b = make(&mut e, T2, 0, WS_POPUP, 0, 0, 10, 10);
    drain(&mut e, T1);
    drain(&mut e, T2);
    e.user.test_log.clear();

    // T2 sends to T1's window: queued, T2 blocks.
    let mut c = call(T2, 0, [a, WM_APP_PING, b, 1]);
    let ApiResult::Block(w) = message::api_send_message(&mut e, &mut c) else { panic!("expected Block") };
    let until = w.until.expect("wait condition");
    assert!(!until(&e));
    assert!(has_messages(&e, T1, QS_SENDMESSAGE));
    assert!(e.user.test_log.is_empty());

    // T1 pumps: the sent message is processed (its nested send to T2's window runs directly) and replied.
    e.user.cur_tid = T1;
    assert!(next_message(&mut e, T1, Filter::any(), true).is_none());
    assert_eq!(e.user.test_log, [(a, WM_APP_PING, b, 1), (b, WM_APP_INNER, 0, 1)]);
    assert!(until(&e));

    let mut c = call(T2, 1, [a, WM_APP_PING, b, 1]);
    assert!(matches!(message::api_send_message(&mut e, &mut c), ApiResult::Ret(4)));
    assert!(e.user.pending_sends.get(&T2).is_none_or(|v| v.is_empty()));
    assert!(e.user.replies.is_empty());
}

#[test]
fn posted_messages_go_to_the_window_thread() {
    let mut e = emu();
    let b = make(&mut e, T2, 0, WS_POPUP, 0, 0, 10, 10);
    drain(&mut e, T2);
    assert!(queue::post(&mut e, T1, b, WM_APP_PING, 9, 0));
    assert!(next_message(&mut e, T1, Filter::any(), true).is_none());
    assert_eq!(next_message(&mut e, T2, Filter::any(), true).map(|m| (m.hwnd, m.wparam)), Some((b, 9)));
}

fn pointer(e: &mut Emu, action: PointerAction, x: i32, y: i32) {
    input::inject(e, InputEvent::Pointer { action, x, y });
}

#[test]
fn input_routing_and_capture() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 100, 100);
    let b = top(&mut e, 200, 0, 100, 100);
    drain(&mut e, T1);

    // Without capture, a click goes to the window under the pointer, in client coordinates.
    pointer(&mut e, PointerAction::Down, 210, 20);
    pointer(&mut e, PointerAction::Up, 210, 20);
    let mut seen = Vec::new();
    while let Some(m) = next_message(&mut e, T1, Filter::any(), true) {
        if m.msg == WM_LBUTTONDOWN || m.msg == WM_LBUTTONUP {
            seen.push((m.hwnd, m.msg, m.lparam));
        }
    }
    assert_eq!(seen, [(b, WM_LBUTTONDOWN, winpos::makelong(10, 20)), (b, WM_LBUTTONUP, winpos::makelong(10, 20))]);

    // With capture on A, input over B (and outside every window) goes to A, relative to A's client area.
    focus::set_capture(&mut e, a);
    assert_eq!(e.user.capture, a);
    pointer(&mut e, PointerAction::Down, 210, 20);
    pointer(&mut e, PointerAction::Move, 400, 250);
    pointer(&mut e, PointerAction::Up, 400, 250);
    let mut seen = Vec::new();
    while let Some(m) = next_message(&mut e, T1, Filter::any(), true) {
        if matches!(m.msg, WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP) {
            seen.push((m.hwnd, m.msg, m.lparam));
        }
    }
    assert_eq!(
        seen,
        [
            (a, WM_LBUTTONDOWN, winpos::makelong(210, 20)),
            (a, WM_MOUSEMOVE, winpos::makelong(400, 250)),
            (a, WM_LBUTTONUP, winpos::makelong(400, 250)),
        ]
    );

    // Releasing capture notifies the old capture window.
    e.user.test_log.clear();
    focus::release_capture(&mut e);
    assert_eq!(e.user.capture, 0);
    assert!(e.user.test_log.iter().any(|m| m.0 == a && m.1 == WM_CAPTURECHANGED));
}

#[test]
fn keyboard_goes_to_focus_and_translates() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 100, 100);
    let c = make(&mut e, T1, a, WS_CHILD | WS_VISIBLE, 0, 0, 10, 10);
    drain(&mut e, T1);
    focus::set_focus(&mut e, c);
    assert_eq!(e.user.focus, c);
    input::inject(&mut e, InputEvent::Key { down: true, vk: 0x41, ch: Some('a') });
    let m = next_message(&mut e, T1, Filter::any(), true).unwrap();
    assert_eq!((m.hwnd, m.msg, m.wparam), (c, WM_KEYDOWN, 0x41));
    message::translate(&mut e, T1, &m);
    let m = next_message(&mut e, T1, Filter::any(), true).unwrap();
    assert_eq!((m.hwnd, m.msg, m.wparam), (c, WM_CHAR, 'a' as u32));
}

#[test]
fn builtin_controls_work_headless() {
    let mut e = emu();
    let a = top(&mut e, 0, 0, 200, 200);
    let p = CreateParams {
        ex_style: 0,
        class: ClassRef::Name("button".into()),
        name: "Check".into(),
        style: WS_CHILD | WS_VISIBLE | BS_AUTOCHECKBOX,
        x: 0,
        y: 0,
        w: 80,
        h: 20,
        parent: a,
        menu: 101,
        hinstance: 0,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    let btn = create_window(&mut e, T1, &p).unwrap();
    e.user.test_log.clear();
    assert_eq!(wndproc::send(&mut e, btn, BM_GETCHECK, 0, 0), BST_UNCHECKED);
    wndproc::send(&mut e, btn, BM_CLICK, 0, 0);
    assert_eq!(wndproc::send(&mut e, btn, BM_GETCHECK, 0, 0), BST_CHECKED);
    // The parent got BN_CLICKED through a nested WM_COMMAND.
    assert!(e.user.test_log.iter().any(|m| m.0 == a && m.1 == WM_COMMAND && m.2 == 101 && m.3 == btn));
    assert_eq!(tree::win(&e.user, btn).unwrap().text, "Check");
}
