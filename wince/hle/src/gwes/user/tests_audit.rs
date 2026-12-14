//! Adversarial headless tests (auditor): semantics where a plausible implementation is subtly wrong.

use super::class::{builtin_kind, register_class, ClassRef};
use super::constants::*;
use super::create::{create_window, destroy_window, CreateParams};
use super::dialog::create::start_modal;
use super::dialog::template::{build, parse};
use super::queue::{next_message, Filter};
use super::types::*;
use super::*;
use crate::api::{ApiCall, ApiResult};
use crate::emu::{Config, Emu, InputEvent, PointerAction};
use crate::testing::fake_emu;

const T1: ThreadId = 1;
const T2: ThreadId = 2;
const GUEST_PROC: u32 = 0x0001_2340;
const GUEST_DLGPROC: u32 = 0x0001_5670;
const TEST_CLASS: &str = "AuditWnd";
const WM_APP_X: u32 = WM_USER + 10;

fn emu_with(proc_: fn(&mut Emu, u32, u32, u32, u32) -> u32) -> Emu {
    let (mut e, _) = fake_emu(Config { screen_width: 480, screen_height: 272, ..Default::default() });
    e.user.headless = true;
    e.user.cur_tid = T1;
    let class = Class {
        name: TEST_CLASS.into(),
        atom: 0,
        style: 0,
        proc_: Proc::Guest(GUEST_PROC),
        cls_extra: Vec::new(),
        wnd_extra: 0,
        hinstance: 0,
        icon: 0,
        cursor: 0,
        brush: 0,
        menu_name: 0,
        builtin: false,
    };
    register_class(&mut e.user, class).unwrap();
    e.user.test_proc = Some(proc_);
    e
}

fn def_proc(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    defproc::def_window_proc(emu, hwnd, msg, wp, lp)
}

/// Guest procedure for dialog tests: the DLGPROC of #32770 windows ends the dialog on any WM_COMMAND; every other
/// (application) window uses DefWindowProc.
fn dlg_test_proc(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if builtin_kind(&emu.user, hwnd) != Some(InternalProc::Dialog) {
        return defproc::def_window_proc(emu, hwnd, msg, wp, lp);
    }
    match msg {
        WM_INITDIALOG => 1,
        WM_COMMAND => {
            dialog::defdlg::end_dialog(emu, hwnd, wp & 0xFFFF);
            1
        }
        _ => 0,
    }
}

/// A DLGPROC that ends the dialog from WM_INITDIALOG.
fn end_in_init_proc(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if builtin_kind(&emu.user, hwnd) != Some(InternalProc::Dialog) {
        return defproc::def_window_proc(emu, hwnd, msg, wp, lp);
    }
    if msg == WM_INITDIALOG {
        dialog::defdlg::end_dialog(emu, hwnd, 42);
        return 1;
    }
    0
}

fn params(class: &str, style: u32, ex: u32, parent: u32, id: u32, r: (i32, i32, i32, i32)) -> CreateParams {
    CreateParams {
        ex_style: ex,
        class: ClassRef::Name(class.into()),
        name: String::new(),
        style,
        x: r.0,
        y: r.1,
        w: r.2,
        h: r.3,
        parent,
        menu: id,
        hinstance: 0,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    }
}

fn make(e: &mut Emu, tid: ThreadId, parent: u32, style: u32, ex: u32, r: (i32, i32, i32, i32)) -> u32 {
    e.user.cur_tid = tid;
    create_window(e, tid, &params(TEST_CLASS, style, ex, parent, 0, r)).unwrap()
}

/// Pumps a thread's queue like a message loop (DispatchMessage of everything). Returns the messages seen.
fn pump(e: &mut Emu, tid: ThreadId) -> Vec<Msg> {
    let mut out = Vec::new();
    while let Some(m) = next_message(e, tid, Filter::any(), true) {
        out.push(m);
        message::dispatch(e, &m);
        assert!(out.len() < 200, "message loop does not settle");
    }
    out
}

fn pointer(e: &mut Emu, action: PointerAction, x: i32, y: i32) {
    input::inject(e, InputEvent::Pointer { action, x, y });
}

fn click(e: &mut Emu, x: i32, y: i32) {
    pointer(e, PointerAction::Down, x, y);
    pointer(e, PointerAction::Up, x, y);
}

#[test]
fn disabled_button_gets_no_click() {
    let mut e = emu_with(def_proc);
    let top = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 200, 200));
    let p = params("BUTTON", WS_CHILD | WS_VISIBLE | WS_DISABLED | BS_PUSHBUTTON, 0, top, 77, (10, 10, 50, 20));
    let btn = create_window(&mut e, T1, &p).unwrap();
    pump(&mut e, T1);
    e.user.test_log.clear();
    click(&mut e, 20, 20);
    let seen = pump(&mut e, T1);
    assert!(!seen.iter().any(|m| m.msg == WM_LBUTTONDOWN), "pointer input reached a disabled window: {seen:?}");
    assert!(!e.user.test_log.iter().any(|m| m.0 == top && m.1 == WM_COMMAND), "BN_CLICKED from a disabled button");
    assert_eq!(e.user.capture, 0);
    // Enabled again, the same click is a BN_CLICKED.
    winapi::enable_window(&mut e, btn, true);
    pump(&mut e, T1);
    click(&mut e, 20, 20);
    pump(&mut e, T1);
    assert!(e.user.test_log.iter().any(|m| m.0 == top && m.1 == WM_COMMAND && m.2 == 77 && m.3 == btn));
}

#[test]
fn modal_dialog_runs_nested_loop_and_blocks_owner_input() {
    let mut e = emu_with(dlg_test_proc);
    let owner = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 480, 272));
    pump(&mut e, T1);
    let style = WS_POPUP | WS_CAPTION | DS_MODALFRAME | WS_VISIBLE;
    let items = [
        (WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON, (5, 30, 40, 14), IDOK as u16, 0x80, "OK"),
        (WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON, (50, 30, 40, 14), IDCANCEL as u16, 0x80, "Cancel"),
    ];
    let t = parse(&build(style, (10, 10, 100, 50), "Ask", None, &items)).unwrap();
    let start = |e: &mut Emu| start_modal(e, T1, 0, &t, 0, owner, GUEST_DLGPROC, 0, None, ModalKind::Dialog);
    let r = modal::run(&mut e, T1, 0, start);
    assert!(matches!(r, ApiResult::Block(_)), "the modal loop must wait for input");
    let dlg = e.user.modal[&T1].last().unwrap().hwnd;
    assert!(!tree::is_enabled(&e.user, owner), "owner disabled while modal");
    assert_eq!(e.user.active, dlg);

    // A tap on the disabled owner (outside the dialog) is eaten and does not activate it.
    e.user.test_log.clear();
    click(&mut e, 470, 265);
    let r = modal::run(&mut e, T1, 1, |_| unreachable!());
    assert!(matches!(r, ApiResult::Block(_)));
    assert!(!e.user.test_log.iter().any(|m| m.0 == owner && m.1 == WM_LBUTTONDOWN));
    assert_eq!(e.user.active, dlg);

    // Enter presses the default button: the DLGPROC gets WM_COMMAND(IDOK) and ends the dialog.
    input::inject(&mut e, InputEvent::Key { down: true, vk: VK_RETURN, ch: Some('\r') });
    let r = modal::run(&mut e, T1, 2, |_| unreachable!());
    assert!(matches!(r, ApiResult::Ret(1)), "DialogBox result");
    assert!(!tree::exists(&e.user, dlg), "dialog destroyed after the loop");
    assert!(tree::is_enabled(&e.user, owner), "owner re-enabled");
    assert_eq!(e.user.active, owner);
    assert!(e.user.modal.get(&T1).is_none_or(|s| s.is_empty()));
}

#[test]
fn end_dialog_in_initdialog_returns_without_showing() {
    let mut e = emu_with(end_in_init_proc);
    let owner = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 480, 272));
    let t = parse(&build(WS_POPUP | WS_VISIBLE, (0, 0, 50, 20), "", None, &[])).unwrap();
    e.user.test_log.clear();
    let r = modal::run(&mut e, T1, 0, |e: &mut Emu| start_modal(e, T1, 0, &t, 0, owner, GUEST_DLGPROC, 0, None, ModalKind::Dialog));
    assert!(matches!(r, ApiResult::Ret(42)));
    assert!(tree::is_enabled(&e.user, owner));
    assert!(!e.user.test_log.iter().any(|m| m.1 == WM_SHOWWINDOW && m.2 != 0 && m.0 != owner));
}

#[test]
fn destroying_focused_child_moves_focus_with_messages() {
    let mut e = emu_with(def_proc);
    let top = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 200, 200));
    let child = make(&mut e, T1, top, WS_CHILD | WS_VISIBLE, 0, (0, 0, 50, 50));
    let grandchild = make(&mut e, T1, child, WS_CHILD | WS_VISIBLE, 0, (0, 0, 10, 10));
    focus::set_focus(&mut e, grandchild);
    assert_eq!(e.user.focus, grandchild);
    e.user.test_log.clear();
    assert!(destroy_window(&mut e, child));
    assert_eq!(e.user.focus, top);
    let log = &e.user.test_log;
    let kill = log.iter().position(|m| m.0 == grandchild && m.1 == WM_KILLFOCUS).expect("WM_KILLFOCUS to the focused window");
    let set = log.iter().position(|m| m.0 == top && m.1 == WM_SETFOCUS).expect("WM_SETFOCUS to the parent");
    let destroy = log.iter().position(|m| m.0 == child && m.1 == WM_DESTROY).unwrap();
    assert!(kill < destroy && set < destroy, "focus moves before WM_DESTROY: {log:?}");

    // Hiding a child with the focus also hands the focus to its parent.
    let c2 = make(&mut e, T1, top, WS_CHILD | WS_VISIBLE, 0, (0, 0, 50, 50));
    focus::set_focus(&mut e, c2);
    winpos::show(&mut e, c2, false, false);
    assert_eq!(e.user.focus, top);
}

#[test]
fn get_message_window_filter_includes_children() {
    let mut e = emu_with(def_proc);
    let top = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 200, 200));
    let other = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (300, 0, 50, 50));
    let child = make(&mut e, T1, top, WS_CHILD | WS_VISIBLE, 0, (0, 0, 50, 50));
    pump(&mut e, T1);
    queue::post(&mut e, T1, other, WM_APP_X, 1, 0);
    queue::post(&mut e, T1, child, WM_APP_X, 2, 0);
    let f = Filter { hwnd: top, min: 0, max: 0 };
    assert_eq!(next_message(&mut e, T1, f, true).map(|m| (m.hwnd, m.wparam)), Some((child, 2)));
    assert!(next_message(&mut e, T1, f, true).is_none());
    // Window timers of children pass the filter too.
    timer::set_timer(&mut e, T1, child, 5, 10, 0);
    timer::tick(&mut e, 100.0);
    assert_eq!(next_message(&mut e, T1, f, true).map(|m| (m.hwnd, m.msg)), Some((child, WM_TIMER)));
    assert_eq!(next_message(&mut e, T1, Filter::any(), true).map(|m| m.wparam), Some(1));
}

#[test]
fn thread_timer_with_existing_id_is_replaced() {
    let mut e = emu_with(def_proc);
    let id = timer::set_timer(&mut e, T1, 0, 0, 100, 0);
    assert_ne!(id, 0);
    // Same id again: the timer is reset, not duplicated.
    assert_eq!(timer::set_timer(&mut e, T1, 0, id, 500, 0x1234), id);
    assert_eq!(e.user.timers.iter().filter(|t| t.hwnd == 0).count(), 1);
    assert_eq!(e.user.timers[0].elapse, 500);
    // An unknown id is ignored: a fresh id is returned.
    let other = timer::set_timer(&mut e, T1, 0, 0x7777, 100, 0);
    assert!(other != 0 && other != id);
    // Another thread cannot kill T1's thread timer.
    assert!(!timer::kill_timer(&mut e, T2, 0, id));
    assert!(timer::kill_timer(&mut e, T1, 0, id));
}

#[test]
fn topmost_band_survives_new_windows_and_raising() {
    let mut e = emu_with(def_proc);
    let tm = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, WS_EX_TOPMOST, (0, 0, 100, 100));
    let a = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 100, 100));
    let b = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 100, 100));
    assert_eq!(e.user.top_level, [tm, b, a]);
    winpos::set_window_pos(&mut e, a, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
    assert_eq!(e.user.top_level, [tm, a, b]);
    winpos::set_window_pos(&mut e, tm, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    assert_eq!(e.user.top_level[0], tm, "a topmost window stays above non-topmost ones");
    winpos::set_window_pos(&mut e, tm, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    winpos::set_window_pos(&mut e, tm, HWND_BOTTOM, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    assert_eq!(*e.user.top_level.last().unwrap(), tm);
    assert_eq!(tree::window_from_point(&e.user, Point { x: 5, y: 5 }), Some(a));
}

#[test]
fn quit_waits_for_posted_and_peek_noremove_keeps_messages() {
    let mut e = emu_with(def_proc);
    let a = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 100, 100));
    pump(&mut e, T1);
    let mut c = ApiCall { dll: "coredll.dll", name: "PostQuitMessage", tid: T1, retry: 0, timed_out: false, sp: 0, regs: [3, 0, 0, 0] };
    message::api_post_quit_message(&mut e, &mut c);
    queue::post(&mut e, T1, a, WM_APP_X, 0, 0);
    assert_eq!(next_message(&mut e, T1, Filter::any(), false).map(|m| m.msg), Some(WM_APP_X));
    assert_eq!(next_message(&mut e, T1, Filter::any(), false).map(|m| m.msg), Some(WM_APP_X), "PM_NOREMOVE keeps it");
    assert_eq!(next_message(&mut e, T1, Filter::any(), true).map(|m| m.msg), Some(WM_APP_X));
    let q = next_message(&mut e, T1, Filter::any(), true).unwrap();
    assert_eq!((q.msg, q.wparam), (WM_QUIT, 3));
    assert!(next_message(&mut e, T1, Filter::any(), true).is_none(), "WM_QUIT is retrieved once");
}

#[test]
fn invalidating_a_parent_repaints_children_after_it() {
    let mut e = emu_with(def_proc);
    let top = make(&mut e, T1, 0, WS_POPUP | WS_VISIBLE, 0, (0, 0, 200, 200));
    let child = make(&mut e, T1, top, WS_CHILD | WS_VISIBLE, 0, (10, 10, 50, 50));
    let hidden = make(&mut e, T1, top, WS_CHILD, 0, (10, 10, 50, 50));
    pump(&mut e, T1);
    paint::invalidate(&mut e, top, Some(Rect::new(0, 0, 30, 30)), true);
    let paints: Vec<u32> = pump(&mut e, T1).iter().filter(|m| m.msg == WM_PAINT).map(|m| m.hwnd).collect();
    assert_eq!(paints, [top, child], "parent first, then the child it overlaps; hidden windows never");
    assert!(!paints.contains(&hidden));
    // An area the child does not cover leaves it alone.
    paint::invalidate(&mut e, top, Some(Rect::new(100, 100, 120, 120)), true);
    let paints: Vec<u32> = pump(&mut e, T1).iter().filter(|m| m.msg == WM_PAINT).map(|m| m.hwnd).collect();
    assert_eq!(paints, [top]);
}

#[test]
fn std_menu_end_flag_is_not_hilite() {
    let mut v: Vec<u8> = vec![0, 0, 0, 0];
    let w16 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&(x as u16).to_le_bytes());
    let sz = |v: &mut Vec<u8>, s: &str| {
        for u in s.encode_utf16() {
            v.extend_from_slice(&u.to_le_bytes());
        }
        v.extend_from_slice(&[0, 0]);
    };
    w16(&mut v, MF_END | MF_CHECKED);
    w16(&mut v, 300);
    sz(&mut v, "Only");
    let mut t = menu::model::MenuTable::default();
    let h = t.load(&v).unwrap();
    let it = &t.get(h).unwrap().items[0];
    assert_eq!(it.state, MF_CHECKED, "MF_END must not leak into the item state as MF_HILITE");
    assert_eq!(it.id, 300);
}

#[test]
fn find_window_is_case_insensitive_and_top_level_only() {
    let mut e = emu_with(def_proc);
    let a = make(&mut e, T1, 0, WS_POPUP, 0, (0, 0, 10, 10));
    let c = make(&mut e, T1, a, WS_CHILD, 0, (0, 0, 10, 10));
    defproc::set_text(&mut e, a, "Navi Main".into());
    defproc::set_text(&mut e, c, "Child".into());
    let cls = ClassRef::Name("auditwnd".into());
    assert_eq!(winapi::find_window(&e.user, Some(&cls), None), a);
    assert_eq!(winapi::find_window(&e.user, None, Some("NAVI MAIN")), a);
    assert_eq!(winapi::find_window(&e.user, None, Some("Child")), 0);
}

#[test]
fn send_message_broadcast_reaches_every_top_level_window() {
    let mut e = emu_with(def_proc);
    let a = make(&mut e, T1, 0, WS_POPUP, 0, (0, 0, 10, 10));
    let b = make(&mut e, T2, 0, WS_POPUP, 0, (0, 0, 10, 10));
    let _child = make(&mut e, T1, a, WS_CHILD, 0, (0, 0, 10, 10));
    e.user.test_log.clear();
    e.user.cur_tid = T1;
    let mut c = ApiCall { dll: "coredll.dll", name: "SendMessageW", tid: T1, retry: 0, timed_out: false, sp: 0, regs: [HWND_BROADCAST, WM_APP_X, 1, 2] };
    assert!(matches!(message::api_send_message(&mut e, &mut c), ApiResult::Ret(_)), "broadcast must not block");
    assert_eq!(e.user.test_log, [(a, WM_APP_X, 1, 2)]);
    e.user.cur_tid = T2;
    next_message(&mut e, T2, Filter::any(), false);
    assert_eq!(e.user.test_log, [(a, WM_APP_X, 1, 2), (b, WM_APP_X, 1, 2)]);
}

use crate::gwes::{Point, Rect};

#[test]
fn system_parameters_info_work_area_platform_and_oem_info() {
    use crate::kernel::tests::util::{api, host_thread, map, ret, setup};
    let mut t = setup(0.0);
    host_thread(&mut t.emu);
    let e = &mut t.emu;
    e.cfg.oem_info = "Model X".into();
    map(e, 0xA000, 0x1000);
    assert_eq!(ret(api(e, "SystemParametersInfoW", &[SPI_GETWORKAREA, 0, 0xA000, 0])), 1);
    let (w, h) = crate::gwes::gdi::screen_size(e);
    assert_eq!(Rect::read(e, 0xA000), Rect { left: 0, top: 0, right: w as i32, bottom: h as i32 });
    assert_eq!(ret(api(e, "SystemParametersInfoW", &[SPI_GETOEMINFO, 64, 0xA100, 0])), 1);
    assert_eq!(crate::mem::wstr(e, 0xA100, None), "Model X");
    assert_eq!(ret(api(e, "SystemParametersInfoW", &[SPI_GETOEMINFO, 8, 0xA100, 0])), 0, "buffer too small");
    assert_eq!(ret(api(e, "SystemParametersInfoW", &[SPI_GETPLATFORMTYPE, 64, 0xA200, 0])), 1);
    assert_eq!(crate::mem::wstr(e, 0xA200, None), PLATFORM_TYPE_GENERIC);
    assert_eq!(ret(api(e, "SystemParametersInfoW", &[0xFFFF, 0, 0, 0])), 0);
}
