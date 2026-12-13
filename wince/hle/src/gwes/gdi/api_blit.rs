//! coredll exports: BitBlt, StretchBlt, PatBlt, StretchDIBits, SetDIBitsToDevice, TransparentImage.

use super::blit::{dib_to_device, pat_blt, stretch_blt, transparent_image, SRect};
use super::constants::*;
use super::dib::parse_bitmapinfo;
use super::images::read_bitmapinfo;
use super::objects::GdiObj;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "BitBlt", bit_blt);
    t.def(DLL, "StretchBlt", stretch_blt_api);
    t.def(DLL, "PatBlt", pat_blt_api);
    t.def(DLL, "StretchDIBits", stretch_dibits);
    t.def(DLL, "SetDIBitsToDevice", set_dibits_to_device);
    t.def(DLL, "TransparentImage", transparent_image_api);
}

fn srect(emu: &mut Emu, c: &ApiCall, i: usize) -> SRect {
    SRect { x: c.arg_i(emu, i), y: c.arg_i(emu, i + 1), w: c.arg_i(emu, i + 2), h: c.arg_i(emu, i + 3) }
}

/// BOOL BitBlt(HDC dst, int x, int y, int w, int h, HDC src, int sx, int sy, DWORD rop)
fn bit_blt(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let d = srect(emu, c, 1);
    let (hsrc, sx, sy, rop) = (c.arg(emu, 5), c.arg_i(emu, 6), c.arg_i(emu, 7), c.arg(emu, 8));
    let s = SRect { x: sx, y: sy, w: d.w, h: d.h };
    ApiResult::bool(stretch_blt(emu, hdc, d, hsrc, s, rop))
}

/// BOOL StretchBlt(HDC dst, int x, int y, int w, int h, HDC src, int sx, int sy, int sw, int sh, DWORD rop)
fn stretch_blt_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let d = srect(emu, c, 1);
    let hsrc = c.arg(emu, 5);
    let s = srect(emu, c, 6);
    let rop = c.arg(emu, 10);
    ApiResult::bool(stretch_blt(emu, hdc, d, hsrc, s, rop))
}

/// BOOL PatBlt(HDC, int x, int y, int w, int h, DWORD rop)
fn pat_blt_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let d = srect(emu, c, 1);
    let rop = c.arg(emu, 5);
    ApiResult::bool(pat_blt(emu, hdc, d, rop))
}

fn dc_palette(emu: &Emu, hdc: u32) -> Vec<u32> {
    match emu.gdi.dc(hdc).and_then(|d| emu.gdi.obj(d.st.palette)) {
        Some(GdiObj::Palette(p)) => p.clone(),
        _ => super::pixfmt::default_palette(),
    }
}

/// Reads storage rows [lo, hi) of a DIB's bits.
fn read_rows(emu: &mut Emu, bits: u32, stride: usize, lo: i32, hi: i32) -> Vec<u8> {
    if hi <= lo {
        return Vec::new();
    }
    mem::read(emu, bits + (lo as usize * stride) as u32, (hi - lo) as usize * stride)
}

/// int StretchDIBits(HDC, xD, yD, wD, hD, xS, yS, wS, hS, const void *bits, const BITMAPINFO*, UINT usage, DWORD rop)
fn stretch_dibits(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let d = srect(emu, c, 1);
    let s = srect(emu, c, 5);
    let (pbits, pbmi, usage, rop) = (c.arg(emu, 9), c.arg(emu, 10), c.arg(emu, 11), c.arg(emu, 12));
    if pbits == 0 || pbmi == 0 || emu.gdi.dc(hdc).is_none() {
        return ApiResult::Ret(0);
    }
    let head = read_bitmapinfo(emu, pbmi, usage);
    let pal = dc_palette(emu, hdc);
    let Some(info) = parse_bitmapinfo(&head, usage, &pal) else { return ApiResult::Ret(0) };
    let (sn, _, _) = s.norm();
    let (lo, hi) = (sn.top.clamp(0, info.height), sn.bottom.clamp(0, info.height));
    let rows = read_rows(emu, pbits, info.stride(), lo, hi);
    if !dib_to_device(emu, hdc, d, &info, &rows, lo, s, rop) {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(s.h.unsigned_abs())
}

/// int SetDIBitsToDevice(HDC, xD, yD, w, h, xS, yS, UINT startScan, UINT lines, const void *bits,
///                       const BITMAPINFO*, UINT usage)
fn set_dibits_to_device(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let d = srect(emu, c, 1);
    let (sx, sy) = (c.arg_i(emu, 5), c.arg_i(emu, 6));
    let (start, lines, pbits, pbmi, usage) = (c.arg(emu, 7) as i32, c.arg(emu, 8) as i32, c.arg(emu, 9), c.arg(emu, 10), c.arg(emu, 11));
    if pbits == 0 || pbmi == 0 || emu.gdi.dc(hdc).is_none() || d.w <= 0 || d.h <= 0 {
        return ApiResult::Ret(0);
    }
    let head = read_bitmapinfo(emu, pbmi, usage);
    let pal = dc_palette(emu, hdc);
    let Some(info) = parse_bitmapinfo(&head, usage, &pal) else { return ApiResult::Ret(0) };
    let lines = lines.clamp(0, (info.height - start).max(0));
    if lines == 0 {
        return ApiResult::Ret(0);
    }
    let rows = read_rows(emu, pbits, info.stride(), 0, lines);
    let s = SRect { x: sx, y: sy, w: d.w, h: d.h };
    if !dib_to_device(emu, hdc, d, &info, &rows, start, s, SRCCOPY) {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(lines as u32)
}

/// BOOL TransparentImage(HDC dst, xD, yD, wD, hD, HANDLE src (HDC or HBITMAP), xS, yS, wS, hS, COLORREF key)
fn transparent_image_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hdc = c.arg(emu, 0);
    let d = srect(emu, c, 1);
    let hsrc = c.arg(emu, 5);
    let s = srect(emu, c, 6);
    let key = c.arg(emu, 10);
    ApiResult::bool(transparent_image(emu, hdc, d, hsrc, s, key))
}
