//! Built-in controls (BUTTON, STATIC, EDIT, LISTBOX, COMBOBOX, SCROLLBAR) and helpers they share.

pub mod button;
pub mod combobox;
pub mod edit;
pub mod edit_model;
pub mod list_model;
pub mod listbox;
pub mod scrollbar;
pub mod static_ctl;

use super::constants::*;
use super::defproc;
use super::wndproc::send;
use super::{gfx, paint, tree};
use crate::emu::Emu;
use crate::gwes::Rect;

/// Per-window state of built-in controls, dialogs, menus and command bars.
#[derive(Debug, Default)]
pub enum ControlState {
    #[default]
    None,
    Button(button::ButtonState),
    Static(static_ctl::StaticState),
    Edit(edit::EditState),
    List(listbox::ListState),
    Combo(combobox::ComboState),
    ScrollBar(super::types::ScrollInfo, bool),
    Dialog(super::dialog::DialogState),
    Menu(super::menu::popup::PopupState),
    CommandBar(super::commctrl::CmdBarState),
}

pub fn ctl_id(emu: &Emu, hwnd: u32) -> u32 {
    tree::win(&emu.user, hwnd).map_or(0, |w| w.id)
}

fn parent_of(emu: &Emu, hwnd: u32) -> u32 {
    tree::win(&emu.user, hwnd).map_or(0, |w| if w.parent != 0 { w.parent } else { w.owner })
}

/// WM_COMMAND(MAKEWPARAM(id, code), hwnd) to the parent.
pub fn notify(emu: &mut Emu, hwnd: u32, code: u32) {
    let p = parent_of(emu, hwnd);
    if p != 0 {
        let id = ctl_id(emu, hwnd);
        send(emu, p, WM_COMMAND, (id & 0xFFFF) | (code << 16), hwnd);
    }
}

/// Asks the parent for the control's colours (WM_CTLCOLOR*). Returns the background brush.
pub fn ctl_brush(emu: &mut Emu, hwnd: u32, hdc: u32, msg: u32) -> u32 {
    let p = parent_of(emu, hwnd);
    let b = if p != 0 { send(emu, p, msg, hdc, hwnd) } else { 0 };
    if b != 0 { b } else { defproc::ctl_color(emu, msg, hdc) }
}

/// Paints a control: BeginPaint, select the control font, run `f(emu, hdc, client)`, EndPaint.
pub fn paint_with(emu: &mut Emu, hwnd: u32, f: impl FnOnce(&mut Emu, u32, Rect)) {
    let (hdc, _, _) = paint::begin(emu, hwnd);
    if hdc != 0 {
        let font = tree::win(&emu.user, hwnd).map_or(0, |w| w.font);
        let old = gfx::select_font(emu, hdc, font);
        let (cw, ch) = tree::client_size(&emu.user, hwnd);
        f(emu, hdc, Rect::new(0, 0, cw, ch));
        gfx::select_font(emu, hdc, old);
    }
    paint::end(emu, hwnd, hdc);
}

/// Draws text in a system colour (grey when disabled) with a transparent background.
pub fn label(emu: &mut Emu, hdc: u32, s: &str, r: Rect, fmt: u32, enabled: bool, color_index: u32) {
    let c = gfx::sys_color(emu, if enabled { color_index } else { COLOR_GRAYTEXT });
    gfx::set_text_color(emu, hdc, c);
    gfx::set_bk_mode(emu, hdc, TRANSPARENT);
    gfx::text(emu, hdc, s, r, fmt);
}

/// Handling shared by every control: fonts, enable state, text, focus repaint. None = not handled.
pub fn common(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> Option<u32> {
    match msg {
        WM_SETFONT => {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                w.font = wp;
            }
            if lp & 0xFFFF != 0 {
                paint::invalidate(emu, hwnd, None, true);
            }
            Some(0)
        }
        WM_GETFONT => Some(tree::win(&emu.user, hwnd).map_or(0, |w| w.font)),
        WM_ENABLE => {
            paint::invalidate(emu, hwnd, None, true);
            Some(0)
        }
        WM_SETTEXT => {
            let r = defproc::def_window_proc(emu, hwnd, msg, wp, lp);
            paint::invalidate(emu, hwnd, None, true);
            Some(r)
        }
        _ => None,
    }
}

pub fn enabled(emu: &Emu, hwnd: u32) -> bool {
    tree::is_enabled(&emu.user, hwnd)
}

pub fn style(emu: &Emu, hwnd: u32) -> u32 {
    tree::win(&emu.user, hwnd).map_or(0, |w| w.style)
}

pub fn text(emu: &Emu, hwnd: u32) -> String {
    tree::win(&emu.user, hwnd).map_or_else(String::new, |w| w.text.clone())
}

pub fn lp_point(lp: u32) -> (i32, i32) {
    ((lp & 0xFFFF) as i16 as i32, (lp >> 16) as i16 as i32)
}

/// Owner-draw: WM_DRAWITEM to the parent with a DRAWITEMSTRUCT.
#[allow(clippy::too_many_arguments)]
pub fn draw_item(emu: &mut Emu, hwnd: u32, ctl_type: u32, item: u32, action: u32, state: u32, hdc: u32, r: Rect, data: u32) {
    let p = parent_of(emu, hwnd);
    if p == 0 {
        return;
    }
    let id = ctl_id(emu, hwnd);
    let mut d = super::wndproc::words(&[ctl_type, id, item, action, state, hwnd, hdc, r.left as u32, r.top as u32, r.right as u32, r.bottom as u32, data]);
    super::wndproc::send_with_struct(emu, p, WM_DRAWITEM, id, &mut d);
}
