//! Dialog creation from DLGTEMPLATE(EX): CreateDialogIndirectParamW, DialogBoxIndirectParamW.
//!
//! Dialog base units come from the dialog font: the average width of "A..Za..z" measured with gdi::draw_text
//! (DT_CALCRECT) gives cx = (width / 26 + 1) / 2, and the text height gives cy (the Windows algorithm). Without
//! DS_SETFONT the system font's units (GetDialogBaseUnits) apply.

use super::super::class::ClassRef;
use super::super::constants::*;
use super::super::controls::ControlState;
use super::super::create::{create_window, CreateParams};
use super::super::types::*;
use super::super::wndproc::send;
use super::super::{gfx, modal, nonclient, paint, tree, winapi, winpos};
use super::template::{parse, DlgTemplate, SzOrOrd};
use super::{DialogState, InternalDlg};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::kernel::ThreadId;
use crate::mem;

const ALPHABET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
/// Logical pixels per inch used to turn the template point size into a font height.
const LOGPIXELSY_DPI: i32 = 96;
const MAX_TEMPLATE: usize = 0x10000;

pub fn font_base_units(emu: &mut Emu, font: u32) -> (i32, i32) {
    let (w, h) = gfx::measure(emu, font, ALPHABET, DT_SINGLELINE | DT_NOPREFIX, 0);
    (((w / 26) + 1) / 2, h.max(1))
}

/// GetDialogBaseUnits: units of the system font.
pub fn system_base_units(emu: &mut Emu) -> (i32, i32) {
    if let Some(b) = emu.user.base_units {
        return b;
    }
    let b = font_base_units(emu, 0);
    emu.user.base_units = Some(b);
    b
}

pub fn map_rect(base: (i32, i32), r: Rect) -> Rect {
    let mx = |v: i32| v * base.0 / 4;
    let my = |v: i32| v * base.1 / 8;
    Rect::new(mx(r.left), my(r.top), mx(r.right), my(r.bottom))
}

/// Copies a template out of guest memory (as much as is mapped, up to 64 KiB).
pub fn read_template(emu: &mut Emu, addr: u32) -> Vec<u8> {
    let mut len = MAX_TEMPLATE;
    while len > 0 && !mem::is_mapped(emu, addr, len, false) {
        let page_end = ((addr as usize + len - 1) & !0xFFF) - addr as usize;
        len = if page_end < len { page_end } else { len / 2 };
    }
    mem::read(emu, addr, len)
}

fn class_for(c: &SzOrOrd) -> ClassRef {
    match c {
        SzOrOrd::Ord(a) => ClassRef::Name(
            match *a {
                DLG_ATOM_BUTTON => "BUTTON",
                DLG_ATOM_EDIT => "EDIT",
                DLG_ATOM_STATIC => "STATIC",
                DLG_ATOM_LISTBOX => "LISTBOX",
                DLG_ATOM_SCROLLBAR => "SCROLLBAR",
                DLG_ATOM_COMBOBOX => "COMBOBOX",
                _ => return ClassRef::Atom(*a as u32),
            }
            .into(),
        ),
        SzOrOrd::Str(s) => ClassRef::Name(s.clone()),
        SzOrOrd::None => ClassRef::Name("#32770".into()),
    }
}

/// Creates a dialog (not shown unless the template has WS_VISIBLE). `base_addr` is the template's guest address
/// (0 for templates built in Rust) so CREATESTRUCT strings can point into it.
#[allow(clippy::too_many_arguments)]
pub fn create_dialog(emu: &mut Emu, tid: ThreadId, hinst: u32, t: &DlgTemplate, base_addr: u32, owner: u32, dlgproc: u32, init: u32, internal: Option<InternalDlg>) -> Result<u32, u32> {
    let mut font = 0;
    let mut own_font = 0;
    if let Some(f) = &t.font {
        let height = -(f.point as i32 * LOGPIXELSY_DPI + 36) / 72;
        let weight = if f.weight == 0 { FW_NORMAL } else { f.weight as i32 };
        font = gfx::create_font(emu, &f.face, height, weight, f.italic, f.charset);
        own_font = font;
    }
    let base = if t.font.is_some() { font_base_units(emu, font) } else { system_base_units(emu) };
    let client = map_rect(base, Rect::new(t.x as i32, t.y as i32, t.x as i32 + t.cx as i32, t.y as i32 + t.cy as i32));
    let mut ex = t.ex_style;
    if t.style & DS_MODALFRAME != 0 {
        ex |= WS_EX_DLGMODALFRAME;
    }
    let style = t.style;
    let (l, tp, r, b) = nonclient::frame_insets(style, ex);
    let mut wr = Rect::new(client.left - l, client.top - tp, client.right + r, client.bottom + b);
    let child = style & WS_CHILD != 0;
    if !child {
        let screen = paint::screen_rect(emu);
        if style & DS_CENTER != 0 {
            let (w, h) = (wr.width(), wr.height());
            wr = Rect::new(0, 0, w, h).offset(screen.left + (screen.width() - w) / 2, screen.top + (screen.height() - h) / 2);
        } else if style & DS_ABSALIGN == 0 && owner != 0 {
            let o = winapi::origin_of(&emu.user, owner);
            wr = wr.offset(o.x, o.y);
        }
        // Keep the dialog on the screen.
        let dx = if wr.right > screen.right { screen.right - wr.right } else { 0 };
        let dy = if wr.bottom > screen.bottom { screen.bottom - wr.bottom } else { 0 };
        wr = wr.offset(dx, dy);
        wr = wr.offset((screen.left - wr.left).max(0), (screen.top - wr.top).max(0));
    }
    let p = CreateParams {
        ex_style: ex,
        class: match &t.class {
            SzOrOrd::None => ClassRef::Name("#32770".into()),
            c => class_for(c),
        },
        name: t.title.clone(),
        style: style & !WS_VISIBLE,
        x: wr.left,
        y: wr.top,
        w: wr.width(),
        h: wr.height(),
        parent: owner,
        menu: 0,
        hinstance: hinst,
        param: init,
        name_ptr: if base_addr != 0 { base_addr + t.title_off as u32 } else { 0 },
        class_ptr: t.class_off.map_or(0, |o| base_addr + o as u32),
    };
    let dlg = create_window(emu, tid, &p)?;
    if let Some(w) = tree::win_mut(&mut emu.user, dlg) {
        if w.extra.len() >= 8 {
            w.extra[DWL_DLGPROC as usize..DWL_DLGPROC as usize + 4].copy_from_slice(&dlgproc.to_le_bytes());
        }
        w.ctl = ControlState::Dialog(DialogState { base, saved_focus: 0, def_id: 0, own_font, internal, ended: None });
        w.font = font;
    }
    if font != 0 {
        send(emu, dlg, WM_SETFONT, font, 0);
    }
    for it in &t.items {
        let r = map_rect(base, Rect::new(it.x as i32, it.y as i32, it.x as i32 + it.cx as i32, it.y as i32 + it.cy as i32));
        let text = match &it.title {
            SzOrOrd::Str(s) => s.clone(),
            _ => String::new(),
        };
        let cp = CreateParams {
            ex_style: it.ex_style,
            class: class_for(&it.class),
            name: text,
            style: it.style | WS_CHILD,
            x: r.left,
            y: r.top,
            w: r.width(),
            h: r.height(),
            parent: dlg,
            menu: it.id,
            hinstance: hinst,
            param: it.data_off.map_or(0, |o| if base_addr != 0 { base_addr + o as u32 } else { 0 }),
            name_ptr: it.title_off.map_or(0, |o| if base_addr != 0 { base_addr + o as u32 } else { 0 }),
            class_ptr: it.class_off.map_or(0, |o| if base_addr != 0 { base_addr + o as u32 } else { 0 }),
        };
        match create_window(emu, tid, &cp) {
            Ok(h) => {
                if let SzOrOrd::Ord(res) = it.title {
                    load_item_image(emu, h, hinst, res as u32, it.style);
                }
                if font != 0 {
                    send(emu, h, WM_SETFONT, font, 0);
                }
                if it.style & BS_TYPEMASK == BS_DEFPUSHBUTTON && super::super::class::builtin_kind(&emu.user, h) == Some(InternalProc::Button) {
                    if let Some(ControlState::Dialog(ds)) = tree::win_mut(&mut emu.user, dlg).map(|w| &mut w.ctl) {
                        if ds.def_id == 0 {
                            ds.def_id = it.id;
                        }
                    }
                }
            }
            Err(e) => emu.log(crate::platform::LogLevel::Warn, "user", &format!("dialog control {:?} not created (error {e})", cp.class)),
        }
        if !tree::exists(&emu.user, dlg) {
            return Err(ERROR_INVALID_WINDOW_HANDLE);
        }
    }
    let first = super::items::next_tab_item(&emu.user, dlg, 0, false);
    let r = send(emu, dlg, WM_INITDIALOG, first, init);
    if !tree::exists(&emu.user, dlg) {
        return Err(ERROR_INVALID_WINDOW_HANDLE);
    }
    if r != 0 && first != 0 {
        super::items::focus_control(emu, first);
    }
    if style & WS_VISIBLE != 0 {
        winpos::show(emu, dlg, true, !child);
    }
    Ok(dlg)
}

/// SS_BITMAP / SS_ICON statics and BS_BITMAP buttons whose title is a resource ordinal.
fn load_item_image(emu: &mut Emu, hwnd: u32, hinst: u32, res: u32, style: u32) {
    if super::super::class::builtin_kind(&emu.user, hwnd) != Some(InternalProc::Static) {
        return;
    }
    let img = match style & SS_TYPEMASK {
        SS_BITMAP => gfx::hle_call(emu, "coredll.dll", "LoadBitmapW", &[hinst, res]),
        SS_ICON => gfx::hle_call(emu, "coredll.dll", "LoadIconW", &[hinst, res]),
        _ => None,
    };
    if let Some(h) = img.filter(|&h| h != 0) {
        send(emu, hwnd, STM_SETIMAGE, IMAGE_BITMAP, h);
    }
}

pub fn api_create_dialog_indirect_param(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hinst, tmpl, parent, proc_, init) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    let data = read_template(emu, tmpl);
    let Some(t) = parse(&data) else {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    };
    match create_dialog(emu, c.tid, hinst, &t, tmpl, parent, proc_, init, None) {
        Ok(h) => ApiResult::Ret(h),
        Err(e) => {
            c.set_last_error(emu, e);
            ApiResult::Ret(0)
        }
    }
}

/// Starts a modal dialog: disables the owner, creates and shows the dialog.
pub fn start_modal(emu: &mut Emu, tid: ThreadId, hinst: u32, t: &DlgTemplate, base_addr: u32, parent: u32, dlgproc: u32, init: u32, internal: Option<InternalDlg>, kind: ModalKind) -> Result<ModalFrame, u32> {
    let owner = if parent != 0 { tree::top_level_of(&emu.user, parent) } else { 0 };
    let disabled_owner = if owner != 0 && tree::is_enabled(&emu.user, owner) {
        winapi::enable_window(emu, owner, false);
        owner
    } else {
        0
    };
    let mut t2 = t.clone();
    t2.style &= !WS_VISIBLE;
    match create_dialog(emu, tid, hinst, &t2, base_addr, owner, dlgproc, init, internal) {
        Ok(h) => {
            // EndDialog may already have been called from WM_INITDIALOG.
            let ended = match tree::win(&emu.user, h).map(|w| &w.ctl) {
                Some(ControlState::Dialog(ds)) => ds.ended,
                _ => None,
            };
            if ended.is_none() {
                winpos::show(emu, h, true, true);
            }
            Ok(ModalFrame { hwnd: h, kind, result: ended, disabled_owner })
        }
        Err(e) => {
            if disabled_owner != 0 {
                winapi::enable_window(emu, disabled_owner, true);
            }
            Err(e)
        }
    }
}

pub fn api_dialog_box_indirect_param(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hinst, tmpl, parent, proc_, init) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    let tid = c.tid;
    let retry = c.retry;
    modal::run(emu, tid, retry, |emu| {
        let data = read_template(emu, tmpl);
        let t = parse(&data).ok_or(0xFFFF_FFFFu32)?;
        start_modal(emu, tid, hinst, &t, tmpl, parent, proc_, init, None, ModalKind::Dialog).map_err(|_| 0xFFFF_FFFF)
    })
}
