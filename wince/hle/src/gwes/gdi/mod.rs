//! GDI: device contexts, GDI objects, rasterisation, text, images, the 16bpp screen and presenting it.
//! Owner: gdi agent. The pub signatures in this file are the contract: keep them. Add submodules freely.

use super::{Point, Rect};
use crate::api::ApiTable;
use crate::emu::Emu;

#[derive(Default)]
pub struct GdiState {}

/// Creates the RGB565 screen (cfg.screen_width x cfg.screen_height) and stock objects.
pub fn init(emu: &mut Emu) {
    let _ = emu;
}

pub fn register(t: &mut ApiTable) {
    let _ = t;
}

/// A DC drawing on the screen. `origin` = client (or window) origin in screen coordinates; `clip` = the visible
/// area in screen coordinates. Returns an HDC.
pub fn create_screen_dc(emu: &mut Emu, hwnd: u32, origin: Point, clip: Rect) -> u32 {
    let _ = (emu, hwnd, origin, clip);
    todo!("gdi::create_screen_dc")
}

pub fn update_screen_dc(emu: &mut Emu, hdc: u32, origin: Point, clip: Rect) {
    let _ = (emu, hdc, origin, clip);
    todo!("gdi::update_screen_dc")
}

pub fn delete_dc(emu: &mut Emu, hdc: u32) {
    let _ = (emu, hdc);
    todo!("gdi::delete_dc")
}

/// Fills with a COLORREF (logical coordinates).
pub fn fill_rect(emu: &mut Emu, hdc: u32, r: Rect, colorref: u32) {
    let _ = (emu, hdc, r, colorref);
    todo!("gdi::fill_rect")
}

/// FillRect with an HBRUSH or a COLOR_xxx + 1 value. False if neither.
pub fn fill_rect_brush(emu: &mut Emu, hdc: u32, r: Rect, hbrush: u32) -> bool {
    let _ = (emu, hdc, r, hbrush);
    todo!("gdi::fill_rect_brush")
}

/// DrawTextW with the DC's font and colours. `r` is updated for DT_CALCRECT. Returns the text height.
pub fn draw_text(emu: &mut Emu, hdc: u32, text: &str, r: &mut Rect, format: u32) -> i32 {
    let _ = (emu, hdc, text, r, format);
    todo!("gdi::draw_text")
}

pub fn draw_edge(emu: &mut Emu, hdc: u32, r: Rect, edge: u32, flags: u32) {
    let _ = (emu, hdc, r, edge, flags);
    todo!("gdi::draw_edge")
}

/// GetSysColor.
pub fn sys_color(index: u32) -> u32 {
    let _ = index;
    todo!("gdi::sys_color")
}

/// Replaces a region handle's contents (GetUpdateRgn). False if hrgn is not a region.
pub fn set_region_rects(emu: &mut Emu, hrgn: u32, rects: &[Rect]) -> bool {
    let _ = (emu, hrgn, rects);
    todo!("gdi::set_region_rects")
}

/// Marks a screen area changed.
pub fn invalidate_screen(emu: &mut Emu, r: Rect) {
    let _ = (emu, r);
    todo!("gdi::invalidate_screen")
}

/// Sends dirty screen areas to Platform::present (RGBA). Cheap when nothing changed.
pub fn present(emu: &mut Emu) {
    let _ = emu;
}

/// (width, height) of the screen.
pub fn screen_size(emu: &Emu) -> (u32, u32) {
    (emu.cfg.screen_width, emu.cfg.screen_height)
}
