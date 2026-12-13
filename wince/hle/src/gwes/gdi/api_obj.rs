//! coredll exports: object creation, stock objects, GetObjectW, DeleteObject, system colours.

use super::constants::*;
use super::ctx::with_bitmap;
use super::dib::{parse_bitmapinfo, u32_at};
use super::images::{create_dib_section, create_owned, read_bitmapinfo};
use super::lifecycle;
use super::objects::{Brush, BrushKind, GdiObj, LogFont, Pen};
use super::pixfmt::{default_table, PixFmt};
use super::surface::{get_px, Surf, SurfDesc};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;
use crate::platform::LogLevel;

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "GetStockObject", get_stock_object);
    t.def(DLL, "DeleteObject", delete_object);
    t.def(DLL, "GetObjectW", get_object_w);
    t.def(DLL, "CreateSolidBrush", create_solid_brush);
    t.def(DLL, "CreatePatternBrush", create_pattern_brush);
    t.def(DLL, "CreateDIBPatternBrushPt", create_dib_pattern_brush_pt);
    t.def(DLL, "CreatePen", create_pen);
    t.def(DLL, "CreatePenIndirect", create_pen_indirect);
    t.def(DLL, "CreateFontIndirectW", create_font_indirect_w);
    t.def(DLL, "GetSysColor", get_sys_color);
    t.def(DLL, "GetSysColorBrush", get_sys_color_brush);
    t.def(DLL, "CreateBitmap", create_bitmap);
    t.def(DLL, "CreateCompatibleBitmap", create_compatible_bitmap);
    t.def(DLL, "CreateDIBSection", create_dib_section_api);
}

fn get_stock_object(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let i = c.arg(emu, 0);
    ApiResult::Ret(emu.gdi.stock.get(i as usize).copied().unwrap_or(0))
}

fn delete_object(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::bool(lifecycle::delete_object(emu, h))
}

/// Little-endian struct builder.
#[derive(Default)]
pub struct Le(pub Vec<u8>);
impl Le {
    pub fn u32(&mut self, v: u32) -> &mut Le {
        self.0.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Le {
        self.u32(v as u32)
    }
    pub fn u16(&mut self, v: u32) -> &mut Le {
        self.0.extend_from_slice(&(v as u16).to_le_bytes());
        self
    }
    pub fn u8(&mut self, v: u8) -> &mut Le {
        self.0.push(v);
        self
    }
    /// A fixed-size WCHAR array, NUL-padded.
    pub fn wchars(&mut self, s: &str, n: usize) -> &mut Le {
        let mut u: Vec<u16> = s.encode_utf16().take(n - 1).collect();
        u.resize(n, 0);
        for c in u {
            self.u16(c as u32);
        }
        self
    }
}

/// LOGFONTW bytes (CE layout, 92 bytes).
pub fn logfont_bytes(f: &LogFont) -> Vec<u8> {
    let mut b = Le::default();
    b.i32(f.height).i32(f.width).i32(f.escapement).i32(f.orientation).i32(f.weight);
    b.u8(f.italic).u8(f.underline).u8(f.strikeout).u8(f.charset);
    b.u8(f.out_precision).u8(f.clip_precision).u8(f.quality).u8(f.pitch_family);
    b.wchars(&f.face, LF_FACESIZE);
    b.0
}

pub fn read_logfont(emu: &mut Emu, addr: u32) -> LogFont {
    let d = mem::read(emu, addr, SIZEOF_LOGFONTW as usize);
    let i = |o: usize| u32_at(&d, o).unwrap_or(0) as i32;
    let face: Vec<u16> = (0..LF_FACESIZE).map(|k| u16::from_le_bytes([d[28 + 2 * k], d[29 + 2 * k]])).take_while(|&c| c != 0).collect();
    LogFont {
        height: i(0),
        width: i(4),
        escapement: i(8),
        orientation: i(12),
        weight: i(16),
        italic: d[20],
        underline: d[21],
        strikeout: d[22],
        charset: d[23],
        out_precision: d[24],
        clip_precision: d[25],
        quality: d[26],
        pitch_family: d[27],
        face: String::from_utf16_lossy(&face),
    }
}

/// The bytes GetObjectW reports for an object.
fn object_bytes(emu: &Emu, h: u32, cb: u32) -> Option<Vec<u8>> {
    let mut b = Le::default();
    match emu.gdi.obj(h)? {
        GdiObj::Pen(p) => {
            b.u32(p.style).i32(p.width).i32(0).u32(p.color);
        }
        GdiObj::Brush(br) => {
            b.u32(br.log.0).u32(br.log.1).u32(br.log.2);
        }
        GdiObj::Font(f) => return Some(logfont_bytes(f)),
        GdiObj::Palette(p) => {
            b.u16(p.len() as u32);
        }
        GdiObj::Bitmap(bm) => {
            let d = &bm.desc;
            b.i32(0).i32(d.width).i32(d.height).i32(d.stride as i32).u16(1).u16(d.fmt.bpp).u32(bm.guest_bits());
            if let Some(info) = &bm.dib
                && (cb == 0 || cb >= SIZEOF_DIBSECTION)
            {
                b.u32(BITMAPINFOHEADER_SIZE).i32(info.width).i32(info.raw_height).u16(1).u16(info.bpp);
                b.u32(info.compression).u32(info.image_len() as u32).i32(0).i32(0).u32(info.clr_used).u32(0);
                for m in info.masks {
                    b.u32(m);
                }
                b.u32(0).u32(0);
            }
        }
        _ => return None,
    }
    Some(b.0)
}

/// int GetObjectW(HGDIOBJ, int cbBuffer, LPVOID lpvObject)
fn get_object_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, cb, out) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some(bytes) = object_bytes(emu, h, if out == 0 { 0 } else { cb }) else {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::Ret(0);
    };
    if out == 0 {
        return ApiResult::Ret(bytes.len() as u32);
    }
    // BITMAP and LOGPEN are all-or-nothing; other structures are truncated to the buffer.
    let min = match emu.gdi.obj(h) {
        Some(GdiObj::Bitmap(_)) => SIZEOF_BITMAP,
        Some(GdiObj::Pen(_)) => SIZEOF_LOGPEN,
        _ => 0,
    };
    if (cb as i32) < 0 || (cb as i32) < min as i32 {
        return ApiResult::Ret(0);
    }
    let n = bytes.len().min(cb as usize);
    mem::write(emu, out, &bytes[..n]);
    ApiResult::Ret(n as u32)
}

fn create_solid_brush(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let color = c.arg(emu, 0);
    ApiResult::Ret(emu.gdi.alloc(GdiObj::Brush(Brush { kind: BrushKind::Solid(color), log: (BS_SOLID, color, 0) })))
}

fn create_pattern_brush(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hbm = c.arg(emu, 0);
    let Some(b) = emu.gdi.bitmap(hbm) else { return ApiResult::Ret(0) };
    let (mono, fmt) = (b.is_mono_ddb(), b.desc.fmt.clone());
    let Some((w, h, px)) = with_bitmap(emu, hbm, |s: &mut Surf| (s.w(), s.h(), s.extract(0, 0, s.w(), s.h()))) else {
        return ApiResult::Ret(0);
    };
    if w <= 0 || h <= 0 {
        return ApiResult::Ret(0);
    }
    let px = if mono { px } else { px.iter().map(|&p| fmt.to_rgb(p)).collect() };
    let kind = BrushKind::Pattern { w, h, px, mono };
    ApiResult::Ret(emu.gdi.alloc(GdiObj::Brush(Brush { kind, log: (BS_PATTERN, 0, hbm) })))
}

/// HBRUSH CreateDIBPatternBrushPt(const void *lpPackedDIB, UINT iUsage)
fn create_dib_pattern_brush_pt(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, usage) = (c.arg(emu, 0), c.arg(emu, 1));
    if p == 0 {
        return ApiResult::Ret(0);
    }
    let head = read_bitmapinfo(emu, p, usage);
    let pal = super::pixfmt::default_palette();
    let Some(info) = parse_bitmapinfo(&head, usage, &pal) else { return ApiResult::Ret(0) };
    let bits = mem::read(emu, p + info.info_len as u32, info.image_len());
    let d = info.desc();
    let mut px = Vec::with_capacity((info.width * info.height) as usize);
    for y in 0..info.height {
        for x in 0..info.width {
            px.push(d.fmt.to_rgb(get_px(&d, &bits, x, y)));
        }
    }
    let kind = BrushKind::Pattern { w: info.width, h: info.height, px, mono: false };
    ApiResult::Ret(emu.gdi.alloc(GdiObj::Brush(Brush { kind, log: (BS_DIBPATTERNPT, usage, p) })))
}

fn new_pen(emu: &mut Emu, style: u32, width: i32, color: u32) -> u32 {
    let s = style & PS_STYLE_MASK;
    // CE supports PS_SOLID, PS_DASH and PS_NULL; other styles draw solid.
    let s = if s == PS_DASH || s == PS_NULL { s } else { PS_SOLID };
    emu.gdi.alloc(GdiObj::Pen(Pen { style: s, width: width.max(0), color }))
}

fn create_pen(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (style, width, color) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2));
    ApiResult::Ret(new_pen(emu, style, width, color))
}

fn create_pen_indirect(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return ApiResult::Ret(0);
    }
    let (style, width, color) = (mem::r32(emu, p), mem::r32(emu, p + 4) as i32, mem::r32(emu, p + 12));
    ApiResult::Ret(new_pen(emu, style, width, color))
}

fn create_font_indirect_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let lf = read_logfont(emu, p);
    ApiResult::Ret(emu.gdi.alloc(GdiObj::Font(lf)))
}

fn get_sys_color(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let i = c.arg(emu, 0);
    ApiResult::Ret(super::sys_color(i))
}

fn get_sys_color_brush(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let i = c.arg(emu, 0) & !SYS_COLOR_INDEX_FLAG;
    ApiResult::Ret(emu.gdi.sys_brushes.get(i as usize).copied().unwrap_or(0))
}

/// The format of a DDB with `bpp` bits per pixel on this display.
fn ddb_format(bpp: u32) -> Option<PixFmt> {
    Some(match bpp {
        1 => PixFmt::mono(),
        2 | 4 | 8 => PixFmt::indexed(bpp, default_table(bpp)),
        16 => PixFmt::rgb565(),
        24 | 32 => PixFmt::rgb888(bpp),
        _ => return None,
    })
}

/// HBITMAP CreateBitmap(int w, int h, UINT planes, UINT bpp, const void *bits)
fn create_bitmap(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (w, h, planes, bpp, bits) = (c.arg_i(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    if w == 0 || h == 0 {
        return ApiResult::Ret(emu.gdi.default_bitmap);
    }
    let Some(fmt) = ddb_format(bpp).filter(|_| planes == 1 && w > 0 && h > 0 && w <= 0x8000 && h <= 0x8000) else {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    };
    let desc = SurfDesc::new(w, h, fmt, SurfDesc::ddb_stride(w, bpp), false);
    let data = (bits != 0).then(|| mem::read(emu, bits, desc.byte_len()));
    ApiResult::Ret(create_owned(emu, desc, data.as_deref()))
}

/// HBITMAP CreateCompatibleBitmap(HDC, int w, int h): the format of the bitmap selected in the DC.
fn create_compatible_bitmap(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, w, h) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2));
    let Some(dc) = emu.gdi.dc(hdc) else { return ApiResult::Ret(0) };
    if w == 0 || h == 0 {
        return ApiResult::Ret(emu.gdi.default_bitmap);
    }
    if w < 0 || h < 0 || w > 0x8000 || h > 0x8000 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let fmt = emu.gdi.bitmap(dc.st.bitmap).map_or_else(PixFmt::rgb565, |b| b.desc.fmt.clone());
    let stride = SurfDesc::ddb_stride(w, fmt.bpp);
    ApiResult::Ret(create_owned(emu, SurfDesc::new(w, h, fmt, stride, false), None))
}

/// HBITMAP CreateDIBSection(HDC, const BITMAPINFO*, UINT iUsage, void **ppvBits, HANDLE hSection, DWORD offset)
fn create_dib_section_api(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, pbmi, usage, ppv, hsection) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    if ppv != 0 {
        mem::w32(emu, ppv, 0);
    }
    if pbmi == 0 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let head = read_bitmapinfo(emu, pbmi, usage);
    let pal = match emu.gdi.dc(hdc).and_then(|d| emu.gdi.obj(d.st.palette)) {
        Some(GdiObj::Palette(p)) => p.clone(),
        _ => super::pixfmt::default_palette(),
    };
    let Some(info) = parse_bitmapinfo(&head, usage, &pal) else {
        emu.log(LogLevel::Warn, "gdi", "CreateDIBSection: unsupported BITMAPINFO");
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    };
    if hsection != 0 {
        emu.log(LogLevel::Warn, "gdi", "CreateDIBSection: hSection ignored; bits allocated by GDI");
    }
    let Some((h, bits)) = create_dib_section(emu, &info, None) else {
        c.set_last_error(emu, ERROR_NOT_ENOUGH_MEMORY);
        return ApiResult::Ret(0);
    };
    if ppv != 0 {
        mem::w32(emu, ppv, bits);
    }
    ApiResult::Ret(h)
}
