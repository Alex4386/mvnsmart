//! MessageBoxW: a real modal dialog (caption, word-wrapped text, buttons) run by a nested modal loop. The text is
//! also logged at warn level.

use super::class::ClassRef;
use super::constants::*;
use super::controls::ControlState;
use super::create::{create_window, CreateParams};
use super::dialog::{DialogState, InternalDlg};
use super::types::*;
use super::{gfx, modal, nonclient, paint, tree, winapi, winpos};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::kernel::ThreadId;
use crate::mem;
use crate::platform::LogLevel;

const MARGIN: i32 = 10;
const GAP: i32 = 8;
const MIN_BUTTON_W: i32 = 60;

/// Buttons for an MB_* type: (id, label).
pub fn buttons(kind: u32) -> &'static [(u32, &'static str)] {
    match kind & MB_TYPEMASK {
        MB_OKCANCEL => &[(IDOK, "OK"), (IDCANCEL, "Cancel")],
        MB_ABORTRETRYIGNORE => &[(IDABORT, "Abort"), (IDRETRY, "Retry"), (IDIGNORE, "Ignore")],
        MB_YESNOCANCEL => &[(IDYES, "Yes"), (IDNO, "No"), (IDCANCEL, "Cancel")],
        MB_YESNO => &[(IDYES, "Yes"), (IDNO, "No")],
        MB_RETRYCANCEL => &[(IDRETRY, "Retry"), (IDCANCEL, "Cancel")],
        _ => &[(IDOK, "OK")],
    }
}

fn child(emu: &mut Emu, tid: ThreadId, parent: u32, class: &str, text: &str, style: u32, id: u32, r: crate::gwes::Rect) -> u32 {
    let p = CreateParams {
        ex_style: 0,
        class: ClassRef::Name(class.into()),
        name: text.into(),
        style: style | WS_CHILD | WS_VISIBLE,
        x: r.left,
        y: r.top,
        w: r.width(),
        h: r.height(),
        parent,
        menu: id,
        hinstance: 0,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    create_window(emu, tid, &p).unwrap_or(0)
}

/// Creates the message box window (hidden). Returns its HWND.
pub fn create(emu: &mut Emu, tid: ThreadId, owner: u32, text: &str, caption: &str, kind: u32) -> Result<u32, u32> {
    use crate::gwes::Rect;
    let screen = paint::screen_rect(emu);
    let maxw = (screen.width() * 3 / 4 - 2 * MARGIN).max(80);
    let (tw, th) = gfx::measure(emu, 0, text, DT_WORDBREAK | DT_NOPREFIX, maxw);
    let (_, lh) = gfx::measure(emu, 0, "X", DT_SINGLELINE, 0);
    let btns = buttons(kind);
    let mut bw = MIN_BUTTON_W;
    for (_, l) in btns {
        bw = bw.max(gfx::measure(emu, 0, l, DT_SINGLELINE, 0).0 + 16);
    }
    let bh = lh + 10;
    let row = btns.len() as i32 * bw + (btns.len() as i32 - 1) * GAP;
    let cw = tw.min(maxw).max(row) + 2 * MARGIN;
    let ch = MARGIN + th + MARGIN + bh + MARGIN;
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex = WS_EX_DLGMODALFRAME | WS_EX_TOPMOST;
    let (l, t, r, b) = nonclient::frame_insets(style, ex);
    let (w, h) = (cw + l + r, ch + t + b);
    let p = CreateParams {
        ex_style: ex,
        class: ClassRef::Name("#32770".into()),
        name: caption.into(),
        style,
        x: screen.left + (screen.width() - w) / 2,
        y: screen.top + (screen.height() - h).max(0) / 2,
        w,
        h,
        parent: owner,
        menu: 0,
        hinstance: 0,
        param: 0,
        name_ptr: 0,
        class_ptr: 0,
    };
    let dlg = create_window(emu, tid, &p)?;
    let def_idx = match kind & MB_DEFMASK {
        MB_DEFBUTTON2 => 1,
        MB_DEFBUTTON3 => 2,
        _ => 0,
    }
    .min(btns.len() - 1);
    let base = emu.user.base_units.unwrap_or((4, 8));
    if let Some(wn) = tree::win_mut(&mut emu.user, dlg) {
        wn.ctl = ControlState::Dialog(DialogState { base, def_id: btns[def_idx].0, internal: Some(InternalDlg::MessageBox), ..Default::default() });
    }
    child(emu, tid, dlg, "STATIC", text, SS_LEFT | SS_NOPREFIX, 0xFFFF, Rect::new(MARGIN, MARGIN, cw - MARGIN, MARGIN + th));
    let mut x = (cw - row) / 2;
    let y = MARGIN + th + MARGIN;
    let mut def_hwnd = 0;
    for (i, (id, label)) in btns.iter().enumerate() {
        let st = if i == def_idx { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON } | WS_TABSTOP | if i == 0 { WS_GROUP } else { 0 };
        let hb = child(emu, tid, dlg, "BUTTON", label, st, *id, Rect::new(x, y, x + bw, y + bh));
        if i == def_idx {
            def_hwnd = hb;
        }
        x += bw + GAP;
    }
    if let Some(ControlState::Dialog(ds)) = tree::win_mut(&mut emu.user, dlg).map(|w| &mut w.ctl) {
        ds.saved_focus = def_hwnd;
    }
    Ok(dlg)
}

pub fn api_message_box(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (owner, ptext, pcap, kind) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let tid = c.tid;
    modal::run(emu, tid, c.retry, |emu| {
        let text = if ptext != 0 { mem::wstr(emu, ptext, None) } else { String::new() };
        let caption = if pcap != 0 { mem::wstr(emu, pcap, None) } else { "Error".to_string() };
        emu.log(LogLevel::Warn, "user", &format!("MessageBox [{caption}] {text}"));
        let top = if owner != 0 { tree::top_level_of(&emu.user, owner) } else { 0 };
        let disabled_owner = if top != 0 && tree::is_enabled(&emu.user, top) {
            winapi::enable_window(emu, top, false);
            top
        } else {
            0
        };
        let dlg = create(emu, tid, top, &text, &caption, kind).map_err(|_| 0u32)?;
        winpos::show(emu, dlg, true, true);
        let f = match tree::win(&emu.user, dlg).map(|w| &w.ctl) {
            Some(ControlState::Dialog(ds)) => ds.saved_focus,
            _ => 0,
        };
        if f != 0 {
            super::focus::set_focus(emu, f);
        }
        Ok(ModalFrame { hwnd: dlg, kind: ModalKind::MessageBox, result: None, disabled_owner })
    })
}
