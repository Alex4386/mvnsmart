//! STATIC: text (SS_LEFT/CENTER/RIGHT/LEFTNOWORDWRAP), rectangles and frames, SS_BITMAP (STM_SETIMAGE), SS_ICON,
//! SS_NOTIFY (STN_CLICKED).

use super::super::constants::*;
use super::super::{defproc, gfx, paint, tree};
use super::{common, ctl_brush, enabled, label, notify, paint_with, style, text, ControlState};
use crate::emu::Emu;

#[derive(Debug, Default, Clone, Copy)]
pub struct StaticState {
    pub image: u32,
}

fn image(emu: &Emu, hwnd: u32) -> u32 {
    match tree::win(&emu.user, hwnd).map(|w| &w.ctl) {
        Some(ControlState::Static(s)) => s.image,
        _ => 0,
    }
}

fn set_image(emu: &mut Emu, hwnd: u32, img: u32) -> u32 {
    let old = image(emu, hwnd);
    if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
        w.ctl = ControlState::Static(StaticState { image: img });
    }
    // SS_BITMAP statics size themselves to the bitmap unless SS_CENTERIMAGE.
    let s = style(emu, hwnd);
    if img != 0 && s & SS_TYPEMASK == SS_BITMAP && s & SS_CENTERIMAGE == 0 {
        if let Some((bw, bh)) = gfx::bitmap_size(emu, img) {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                w.rect.right = w.rect.left + bw;
                w.rect.bottom = w.rect.top + bh;
            }
        }
    }
    paint::invalidate(emu, hwnd, None, true);
    old
}

pub fn proc_(emu: &mut Emu, hwnd: u32, msg: u32, wp: u32, lp: u32) -> u32 {
    if let Some(r) = common(emu, hwnd, msg, wp, lp) {
        return r;
    }
    match msg {
        WM_CREATE => {
            if let Some(w) = tree::win_mut(&mut emu.user, hwnd) {
                w.ctl = ControlState::Static(StaticState::default());
            }
            0
        }
        WM_PAINT => {
            paint_static(emu, hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_NCHITTEST => {
            if style(emu, hwnd) & SS_NOTIFY != 0 { HTCLIENT as u32 } else { HTTRANSPARENT as u32 }
        }
        WM_LBUTTONDOWN => {
            if style(emu, hwnd) & SS_NOTIFY != 0 {
                notify(emu, hwnd, STN_CLICKED);
            }
            0
        }
        WM_GETDLGCODE => DLGC_STATIC,
        STM_SETIMAGE => set_image(emu, hwnd, lp),
        STM_GETIMAGE => image(emu, hwnd),
        _ => defproc::def_window_proc(emu, hwnd, msg, wp, lp),
    }
}

fn paint_static(emu: &mut Emu, hwnd: u32) {
    let s = style(emu, hwnd);
    let kind = s & SS_TYPEMASK;
    let en = enabled(emu, hwnd);
    let t = text(emu, hwnd);
    let img = image(emu, hwnd);
    paint_with(emu, hwnd, |emu, hdc, rc| {
        let solid = |k| match k {
            SS_BLACKRECT | SS_BLACKFRAME => Some(COLOR_WINDOWFRAME),
            SS_GRAYRECT | SS_GRAYFRAME => Some(COLOR_BTNSHADOW),
            SS_WHITERECT | SS_WHITEFRAME => Some(COLOR_WINDOW),
            _ => None,
        };
        if let Some(ci) = solid(kind) {
            if matches!(kind, SS_BLACKRECT | SS_GRAYRECT | SS_WHITERECT) {
                gfx::fill_sys(emu, hdc, rc, ci);
            } else {
                let brush = ctl_brush(emu, hwnd, hdc, WM_CTLCOLORSTATIC);
                gfx::fill_brush(emu, hdc, rc, brush);
                let c = gfx::sys_color(emu, ci);
                gfx::frame(emu, hdc, rc, c);
            }
            return;
        }
        let brush = ctl_brush(emu, hwnd, hdc, WM_CTLCOLORSTATIC);
        gfx::fill_brush(emu, hdc, rc, brush);
        match kind {
            SS_BITMAP => {
                if let Some((bw, bh)) = gfx::bitmap_size(emu, img) {
                    let (x, y) = if s & SS_CENTERIMAGE != 0 { ((rc.width() - bw) / 2, (rc.height() - bh) / 2) } else { (0, 0) };
                    gfx::blit_bitmap(emu, hdc, img, x, y);
                }
            }
            SS_ICON => {
                if img != 0 {
                    gfx::hle_call(emu, "coredll.dll", "DrawIcon", &[hdc, 0, 0, img]);
                }
            }
            _ => {
                let mut fmt = match kind {
                    SS_CENTER => DT_CENTER | DT_WORDBREAK,
                    SS_RIGHT => DT_RIGHT | DT_WORDBREAK,
                    SS_LEFTNOWORDWRAP => DT_LEFT | DT_SINGLELINE,
                    _ => DT_LEFT | DT_WORDBREAK,
                };
                if s & SS_NOPREFIX != 0 {
                    fmt |= DT_NOPREFIX;
                }
                if s & SS_CENTERIMAGE != 0 {
                    fmt = (fmt & !DT_WORDBREAK) | DT_VCENTER | DT_SINGLELINE;
                }
                // The text colour comes from WM_CTLCOLORSTATIC (already set on the DC); only grey it when disabled.
                gfx::set_bk_mode(emu, hdc, TRANSPARENT);
                if en {
                    gfx::text(emu, hdc, &t, rc, fmt);
                } else {
                    label(emu, hdc, &t, rc, fmt, false, COLOR_STATICTEXT);
                }
            }
        }
    });
}
