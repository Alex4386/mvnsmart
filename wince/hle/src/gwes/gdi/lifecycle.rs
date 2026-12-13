//! Object lifetime: SelectObject, DeleteObject (deferred while selected), DeleteDC, SaveDC/RestoreDC.

use super::constants::*;
use super::dc::{Dc, DcKind, DcState};
use super::objects::{Bits, Entry, GdiObj};
use super::region::Region;
use crate::emu::Emu;
use crate::kernel;

/// Releases what an object owns outside the handle table (DIB section pages).
fn free_entry(emu: &mut Emu, e: Entry) {
    if let GdiObj::Bitmap(b) = e.obj
        && let Bits::Guest { addr, .. } = b.bits
    {
        kernel::free_pages(emu, addr);
    }
}

/// Frees objects whose deletion was deferred and that nothing selects any more.
fn reap_all(emu: &mut Emu, handles: &[u32]) {
    for &h in handles {
        if let Some(b) = emu.gdi.bitmap(h)
            && b.selected_in != 0
            && !emu.gdi.dc(b.selected_in).is_some_and(|d| d.references(h))
        {
            emu.gdi.bitmap_mut(h).unwrap().selected_in = 0;
        }
        if let Some(e) = emu.gdi.reap(h) {
            free_entry(emu, e);
        }
    }
}

fn state_handles(s: &DcState) -> [u32; 5] {
    [s.bitmap, s.brush, s.pen, s.font, s.palette]
}

/// DeleteObject.
pub fn delete_object(emu: &mut Emu, h: u32) -> bool {
    let g = &mut emu.gdi;
    let Some(e) = g.objs.get(&h) else { return false };
    if e.deleted {
        return false;
    }
    if e.stock {
        // Stock objects and system colour brushes cannot be deleted; the call is harmless.
        return true;
    }
    if matches!(e.obj, GdiObj::Dc(_) | GdiObj::Icon(_) | GdiObj::ImageList(_)) {
        return false;
    }
    if g.is_selected(h) {
        g.objs.get_mut(&h).unwrap().deleted = true;
        return true;
    }
    if let Some(e) = g.objs.remove(&h) {
        free_entry(emu, e);
    }
    true
}

/// Removes a DC and releases its selections.
pub fn delete_dc(emu: &mut Emu, hdc: u32) -> bool {
    if emu.gdi.dc(hdc).is_none() {
        return false;
    }
    let Some(Entry { obj: GdiObj::Dc(dc), .. }) = emu.gdi.objs.remove(&hdc) else { return false };
    let mut hs: Vec<u32> = state_handles(&dc.st).to_vec();
    for s in &dc.saved {
        hs.extend_from_slice(&state_handles(s));
    }
    reap_all(emu, &hs);
    true
}

/// SelectObject. Returns the previous object of that kind, a region complexity for regions, or 0 on failure.
pub fn select_object(emu: &mut Emu, hdc: u32, h: u32) -> u32 {
    let g = &mut emu.gdi;
    let Some(dc) = g.dc(hdc) else { return 0 };
    let is_mem = dc.kind == DcKind::Memory;
    let stock = g.is_stock(h);
    let kind = match g.obj(h) {
        Some(GdiObj::Bitmap(b)) => {
            if !is_mem || h == g.screen {
                return 0;
            }
            if !stock
                && b.selected_in != 0 && b.selected_in != hdc && g.dc(b.selected_in).is_some_and(|d| d.st.bitmap == h) {
                return 0;
            }
            1
        }
        Some(GdiObj::Brush(_)) => 2,
        Some(GdiObj::Pen(_)) => 3,
        Some(GdiObj::Font(_)) => 4,
        Some(GdiObj::Region(r)) => {
            let r = r.clone();
            return select_clip(emu, hdc, Some(&r));
        }
        _ => return 0,
    };
    let dc = g.dc_mut(hdc).unwrap();
    let slot = match kind {
        1 => &mut dc.st.bitmap,
        2 => &mut dc.st.brush,
        3 => &mut dc.st.pen,
        _ => &mut dc.st.font,
    };
    let old = std::mem::replace(slot, h);
    if kind == 1 && !stock {
        g.bitmap_mut(h).unwrap().selected_in = hdc;
    }
    if old != h {
        reap_all(emu, &[old]);
    }
    old
}

/// SelectClipRgn (a copy, device coordinates). None = remove the clip region. Returns the new complexity.
pub fn select_clip(emu: &mut Emu, hdc: u32, rgn: Option<&Region>) -> u32 {
    let g = &mut emu.gdi;
    let Some(dc) = g.dc(hdc) else { return ERROR };
    let vis = g.dc_device_rect(dc);
    let dc = g.dc_mut(hdc).unwrap();
    dc.st.clip = rgn.cloned();
    match rgn {
        Some(r) => r.intersect_rect(&vis).complexity(),
        None => SIMPLEREGION,
    }
}

/// SelectPalette: returns the previous palette.
pub fn select_palette(emu: &mut Emu, hdc: u32, hpal: u32) -> u32 {
    if !matches!(emu.gdi.obj(hpal), Some(GdiObj::Palette(_))) {
        return 0;
    }
    let Some(dc) = emu.gdi.dc_mut(hdc) else { return 0 };
    let old = std::mem::replace(&mut dc.st.palette, hpal);
    reap_all(emu, &[old]);
    old
}

pub fn save_dc(emu: &mut Emu, hdc: u32) -> u32 {
    emu.gdi.dc_mut(hdc).map_or(0, |d| d.save())
}

pub fn restore_dc(emu: &mut Emu, hdc: u32, n: i32) -> bool {
    let Some(dc) = emu.gdi.dc_mut(hdc) else { return false };
    let before: Vec<DcState> = dc.saved.clone();
    let Some(st) = dc.restore(n) else { return false };
    let old = std::mem::replace(&mut dc.st, st);
    let mut hs = state_handles(&old).to_vec();
    for s in &before {
        hs.extend_from_slice(&state_handles(s));
    }
    let bmp = dc.st.bitmap;
    if !emu.gdi.is_stock(bmp)
        && let Some(b) = emu.gdi.bitmap_mut(bmp)
    {
        b.selected_in = hdc;
    }
    reap_all(emu, &hs);
    true
}

/// CreateCompatibleDC: a memory DC with the default 1x1 monochrome bitmap selected.
pub fn create_memory_dc(emu: &mut Emu) -> u32 {
    let st = emu.gdi.default_dc_state(emu.gdi.default_bitmap);
    emu.gdi.alloc(GdiObj::Dc(Box::new(Dc { kind: DcKind::Memory, st, saved: Vec::new() })))
}

/// CreateDCW("DISPLAY").
pub fn create_display_dc(emu: &mut Emu) -> u32 {
    let st = emu.gdi.default_dc_state(emu.gdi.screen);
    emu.gdi.alloc(GdiObj::Dc(Box::new(Dc { kind: DcKind::Display, st, saved: Vec::new() })))
}
