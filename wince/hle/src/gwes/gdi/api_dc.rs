//! coredll exports: DC creation and state, device caps, printing (unsupported).

use super::constants::*;
use super::lifecycle;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::gwes::Point;
use crate::mem;
use crate::platform::LogLevel;

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "CreateCompatibleDC", create_compatible_dc);
    t.def(DLL, "CreateDCW", create_dc_w);
    t.def(DLL, "DeleteDC", delete_dc);
    t.def(DLL, "SaveDC", save_dc);
    t.def(DLL, "RestoreDC", restore_dc);
    t.def(DLL, "SelectObject", select_object);
    t.def(DLL, "SelectPalette", select_palette);
    t.def(DLL, "SetBkColor", set_bk_color);
    t.def(DLL, "GetBkColor", get_bk_color);
    t.def(DLL, "SetBkMode", set_bk_mode);
    t.def(DLL, "SetTextColor", set_text_color);
    t.def(DLL, "GetTextColor", get_text_color);
    t.def(DLL, "SetROP2", set_rop2);
    t.def(DLL, "SetBrushOrgEx", set_brush_org_ex);
    t.def(DLL, "SetViewportOrgEx", set_viewport_org_ex);
    t.def(DLL, "GetDeviceCaps", get_device_caps);
    t.def(DLL, "StartDocW", print_unsupported);
    t.def(DLL, "EndDoc", print_unsupported);
    t.def(DLL, "StartPage", print_unsupported);
    t.def(DLL, "EndPage", print_unsupported);
    t.def(DLL, "AbortDoc", print_unsupported);
    t.def(DLL, "SetAbortProc", print_unsupported);
}

/// HDC CreateCompatibleDC(HDC hdc)
fn create_compatible_dc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    if hdc != 0 && emu.gdi.dc(hdc).is_none() {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(lifecycle::create_memory_dc(emu))
}

/// HDC CreateDCW(LPCWSTR driver, LPCWSTR device, LPCWSTR output, const DEVMODEW *init)
fn create_dc_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (pdrv, pdev) = (c.arg(emu, 0), c.arg(emu, 1));
    let drv = if pdrv != 0 { mem::wstr(emu, pdrv, Some(64)) } else { String::new() };
    let dev = if pdev != 0 { mem::wstr(emu, pdev, Some(64)) } else { String::new() };
    let is_display = |s: &str| s.trim_end_matches(':').eq_ignore_ascii_case("DISPLAY");
    if is_display(&drv) || is_display(&dev) || (drv.is_empty() && dev.is_empty()) {
        return ApiResult::Ret(lifecycle::create_display_dc(emu));
    }
    emu.log(LogLevel::Warn, "gdi", &format!("CreateDCW({drv:?}, {dev:?}): only the display is supported"));
    c.set_last_error(emu, ERROR_NOT_SUPPORTED);
    ApiResult::Ret(0)
}

fn delete_dc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    ApiResult::bool(lifecycle::delete_dc(emu, hdc))
}

fn save_dc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    ApiResult::Ret(lifecycle::save_dc(emu, hdc))
}

fn restore_dc(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, n) = (c.arg(emu, 0), c.arg_i(emu, 1));
    ApiResult::bool(lifecycle::restore_dc(emu, hdc, n))
}

fn select_object(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, h) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::Ret(lifecycle::select_object(emu, hdc, h))
}

/// HPALETTE SelectPalette(HDC, HPALETTE, BOOL bForceBackground)
fn select_palette(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, hpal) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::Ret(lifecycle::select_palette(emu, hdc, hpal))
}

/// Swaps one DC field, returning the old value (or `fail` for a bad DC).
fn swap_field(emu: &mut Emu, c: &ApiCall, fail: u32, f: fn(&mut super::dc::DcState) -> &mut u32) -> ApiResult {
    let (hdc, v) = (c.arg(emu, 0), c.arg(emu, 1));
    match emu.gdi.dc_mut(hdc) {
        Some(dc) => ApiResult::Ret(std::mem::replace(f(&mut dc.st), v)),
        None => ApiResult::Ret(fail),
    }
}

fn get_field(emu: &mut Emu, c: &ApiCall, fail: u32, f: fn(&super::dc::DcState) -> u32) -> ApiResult {
    let hdc = c.arg(emu, 0);
    ApiResult::Ret(emu.gdi.dc(hdc).map_or(fail, |d| f(&d.st)))
}

fn set_bk_color(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    swap_field(emu, c, CLR_INVALID, |s| &mut s.bk_color)
}
fn get_bk_color(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    get_field(emu, c, CLR_INVALID, |s| s.bk_color)
}
fn set_text_color(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    swap_field(emu, c, CLR_INVALID, |s| &mut s.text_color)
}
fn get_text_color(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    get_field(emu, c, CLR_INVALID, |s| s.text_color)
}

fn set_bk_mode(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let mode = c.arg(emu, 1);
    if mode != TRANSPARENT && mode != OPAQUE {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    swap_field(emu, c, 0, |s| &mut s.bk_mode)
}

fn set_rop2(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let op = c.arg(emu, 1);
    if !(R2_BLACK..=R2_WHITE).contains(&op) {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    swap_field(emu, c, 0, |s| &mut s.rop2)
}

/// Shared by SetBrushOrgEx/SetViewportOrgEx: (hdc, x, y, LPPOINT old).
fn set_point(emu: &mut Emu, c: &ApiCall, f: fn(&mut super::dc::DcState) -> &mut Point) -> ApiResult {
    let (hdc, x, y, out) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2), c.arg(emu, 3));
    let Some(dc) = emu.gdi.dc_mut(hdc) else { return ApiResult::bool(false) };
    let old = std::mem::replace(f(&mut dc.st), Point { x, y });
    if out != 0 {
        mem::w32(emu, out, old.x as u32);
        mem::w32(emu, out + 4, old.y as u32);
    }
    ApiResult::bool(true)
}

fn set_brush_org_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    set_point(emu, c, |s| &mut s.brush_org)
}

fn set_viewport_org_ex(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    set_point(emu, c, |s| &mut s.vp_org)
}

/// GetDeviceCaps values of the display (memory DCs report the device they are compatible with: the display).
pub fn device_caps(emu: &Emu, index: u32) -> i32 {
    let (w, h) = super::screen_size(emu);
    let (w, h) = (w as i32, h as i32);
    let mm = |px: i32| (px * 254 + SCREEN_DPI * 5) / (SCREEN_DPI * 10);
    match index {
        DRIVERVERSION => DRIVER_VERSION_VALUE,
        TECHNOLOGY => DT_RASDISPLAY as i32,
        HORZSIZE => mm(w),
        VERTSIZE => mm(h),
        HORZRES | PHYSICALWIDTH => w,
        VERTRES | PHYSICALHEIGHT => h,
        BITSPIXEL => 16,
        PLANES => 1,
        NUMBRUSHES | NUMPENS | NUMCOLORS => -1,
        CLIPCAPS => CP_RECTANGLE as i32,
        RASTERCAPS => (RC_BITBLT | RC_BITMAP64 | RC_DI_BITMAP | RC_DIBTODEV | RC_STRETCHBLT | RC_STRETCHDIB) as i32,
        ASPECTX | ASPECTY => 36,
        ASPECTXY => 51,
        LOGPIXELSX | LOGPIXELSY => SCREEN_DPI,
        COLORRES => 16,
        _ => 0,
    }
}

fn get_device_caps(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, index) = (c.arg(emu, 0), c.arg(emu, 1));
    if emu.gdi.dc(hdc).is_none() {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(device_caps(emu, index) as u32)
}

/// Printing is not supported: every print-job API fails with SP_ERROR.
fn print_unsupported(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let name = c.name;
    emu.log(LogLevel::Warn, "gdi", &format!("{name}: printing is not supported"));
    c.set_last_error(emu, ERROR_NOT_SUPPORTED);
    ApiResult::Ret(SP_ERROR)
}
