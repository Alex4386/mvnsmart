//! coredll exports: text output, measurement, metrics and font enumeration.

use super::api_obj::{logfont_bytes, Le};
use super::constants::*;
use super::drawtext;
use super::objects::LogFont;
use super::text::{advances, dc_font, map_face, resolve_font, text_out, FontInfo, Run};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::gwes::{Point, Rect};
use crate::{kernel, mem};

const DLL: &str = "coredll.dll";
/// NEWTEXTMETRIC.ntmFlags: regular style.
const NTM_REGULAR: u32 = 0x0000_0040;
/// NEWTEXTMETRIC.ntmSizeEM of TrueType fonts.
const TT_EM_SIZE: u32 = 2048;
/// Upper bound on string lengths taken from guest arguments.
const MAX_TEXT: u32 = 1 << 20;

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "ExtTextOutW", ext_text_out_w);
    t.def(DLL, "DrawTextW", draw_text_w);
    t.def(DLL, "GetTextExtentExPointW", get_text_extent_ex_point_w);
    t.def(DLL, "GetTextMetricsW", get_text_metrics_w);
    t.def(DLL, "GetTextFaceW", get_text_face_w);
    t.def(DLL, "EnumFontFamiliesW", enum_font_families_w);
}

/// `n` UTF-16 units at `p` as chars (lone surrogates become U+FFFD).
fn read_chars(emu: &mut Emu, p: u32, n: u32) -> Vec<char> {
    let d = mem::read(emu, p, n.min(MAX_TEXT) as usize * 2);
    let u: Vec<u16> = d.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    char::decode_utf16(u).map(|r| r.unwrap_or('\u{FFFD}')).collect()
}

/// BOOL ExtTextOutW(HDC, int x, int y, UINT options, const RECT*, LPCWSTR, UINT count, const int *lpDx)
fn ext_text_out_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, x, y, opts) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg_i(emu, 2), c.arg(emu, 3));
    let (prc, ps, n, pdx) = (c.arg(emu, 4), c.arg(emu, 5), c.arg(emu, 6), c.arg(emu, 7));
    let Some(dc) = emu.gdi.dc(hdc) else { return ApiResult::bool(false) };
    let (align, cur) = (dc.st.text_align, dc.st.cur_pos);
    let rect = (prc != 0).then(|| Rect::read(emu, prc));
    let chars = if ps != 0 && n > 0 { read_chars(emu, ps, n) } else { Vec::new() };
    let dx: Option<Vec<i32>> = (pdx != 0 && !chars.is_empty())
        .then(|| mem::read(emu, pdx, chars.len() * 4).as_chunks::<4>().0.iter().map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect());
    let opaque = rect.filter(|_| opts & ETO_OPAQUE != 0);
    let clip = rect.filter(|_| opts & ETO_CLIPPED != 0);
    let (x, y) = if align & TA_UPDATECP != 0 { (cur.x, cur.y) } else { (x, y) };
    let run = Run { chars: &chars, dx: dx.as_deref(), underline_at: None };
    let w = text_out(emu, hdc, x, y, &run, align, opaque, clip);
    if align & TA_UPDATECP != 0
        && let Some(dc) = emu.gdi.dc_mut(hdc)
    {
        dc.st.cur_pos = Point { x: x + w, y };
    }
    ApiResult::bool(true)
}

/// int DrawTextW(HDC, LPCWSTR, int count, LPRECT, UINT format)
fn draw_text_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, ps, n, prc, fmt) = (c.arg(emu, 0), c.arg(emu, 1), c.arg_i(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    if ps == 0 || prc == 0 || emu.gdi.dc(hdc).is_none() {
        return ApiResult::Ret(0);
    }
    let text: String = if n < 0 { mem::wstr(emu, ps, None) } else { read_chars(emu, ps, n as u32).into_iter().collect() };
    let mut r = Rect::read(emu, prc);
    let h = drawtext::draw_text(emu, hdc, &text, &mut r, fmt);
    // Under DT_TABSTOP the DT_CALCRECT bit is part of the tab width.
    if fmt & DT_CALCRECT != 0 && fmt & DT_TABSTOP == 0 {
        r.write(emu, prc);
    }
    ApiResult::Ret(h as u32)
}

/// Text extent with fit: (cumulative extents, number of characters fitting in `max` if given).
pub fn extent_ex(emu: &mut Emu, f: &FontInfo, chars: &[char], max: Option<i32>) -> (Vec<i32>, usize) {
    let adv = advances(emu, f, chars);
    let mut acc = 0;
    let ext: Vec<i32> = adv.iter().map(|a| {
        acc += a;
        acc
    }).collect();
    let fit = max.map_or(chars.len(), |m| ext.iter().take_while(|&&e| e <= m).count());
    (ext, fit)
}

/// BOOL GetTextExtentExPointW(HDC, LPCWSTR, int count, int maxExtent, LPINT lpnFit, LPINT alpDx, LPSIZE)
fn get_text_extent_ex_point_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, ps, n, max) = (c.arg(emu, 0), c.arg(emu, 1), c.arg_i(emu, 2), c.arg_i(emu, 3));
    let (pfit, pdx, psize) = (c.arg(emu, 4), c.arg(emu, 5), c.arg(emu, 6));
    if emu.gdi.dc(hdc).is_none() || n < 0 || (ps == 0 && n > 0) {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::bool(false);
    }
    let chars = if n > 0 { read_chars(emu, ps, n as u32) } else { Vec::new() };
    let f = dc_font(emu, hdc);
    let (ext, fit) = extent_ex(emu, &f, &chars, (pfit != 0).then_some(max));
    if pfit != 0 {
        mem::w32(emu, pfit, fit as u32);
    }
    if pdx != 0 && !ext.is_empty() {
        let b: Vec<u8> = ext.iter().flat_map(|e| e.to_le_bytes()).collect();
        mem::write(emu, pdx, &b);
    }
    if psize != 0 {
        mem::w32(emu, psize, ext.last().copied().unwrap_or(0) as u32);
        mem::w32(emu, psize + 4, f.height() as u32);
    }
    ApiResult::bool(true)
}

/// TEXTMETRICW bytes (60) for a resolved font, optionally extended to NEWTEXTMETRICW (76).
pub fn textmetric_bytes(f: &FontInfo, new: bool) -> Vec<u8> {
    let m = &f.m;
    let lf = &f.lf;
    let fixed = lf.pitch_family & 3 == FIXED_PITCH || f.spec.face == "Courier New";
    // TMPF_FIXED_PITCH set means a *variable* pitch font.
    let pitch = (if fixed { 0 } else { TMPF_FIXED_PITCH }) | TMPF_VECTOR | TMPF_TRUETYPE | (lf.pitch_family & 0xF0);
    let mut b = Le::default();
    b.i32(f.height()).i32(m.ascent).i32(m.descent).i32(m.internal_leading).i32(0);
    b.i32(m.avg_char_width).i32(m.max_char_width).i32(f.spec.weight).i32(0).i32(SCREEN_DPI).i32(SCREEN_DPI);
    b.u16(0x20).u16(0xFFFC).u16(0x1F).u16(0x20);
    b.u8(f.spec.italic as u8).u8(f.underline as u8).u8(f.strikeout as u8).u8(pitch).u8(lf.charset);
    b.u8(0).u8(0).u8(0);
    if new {
        b.u32(NTM_REGULAR).u32(TT_EM_SIZE).u32(f.height() as u32).i32(m.avg_char_width);
    }
    b.0
}

fn get_text_metrics_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, p) = (c.arg(emu, 0), c.arg(emu, 1));
    if p == 0 || emu.gdi.dc(hdc).is_none() {
        return ApiResult::bool(false);
    }
    let f = dc_font(emu, hdc);
    let b = textmetric_bytes(&f, false);
    mem::write(emu, p, &b);
    ApiResult::bool(true)
}

/// int GetTextFaceW(HDC, int count, LPWSTR face)
fn get_text_face_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, n, p) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2));
    if emu.gdi.dc(hdc).is_none() {
        return ApiResult::Ret(0);
    }
    let f = dc_font(emu, hdc);
    let face = if f.lf.face.is_empty() { f.spec.face.clone() } else { f.lf.face.clone() };
    if p == 0 {
        return ApiResult::Ret(face.encode_utf16().count() as u32 + 1);
    }
    if n <= 0 {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(mem::write_wstr(emu, p, &face, Some(n as usize)) as u32)
}

/// (face, charset, pitch and family) of the families EnumFontFamiliesW reports.
const FAMILIES: [(&str, u8, u8); 5] = [
    ("Tahoma", ANSI_CHARSET, VARIABLE_PITCH | FF_SWISS),
    ("Courier New", ANSI_CHARSET, FIXED_PITCH | FF_MODERN),
    ("굴림", HANGEUL_CHARSET, VARIABLE_PITCH | FF_SWISS),
    ("돋움", HANGEUL_CHARSET, VARIABLE_PITCH | FF_SWISS),
    ("바탕", HANGEUL_CHARSET, VARIABLE_PITCH | FF_ROMAN),
];

/// int EnumFontFamiliesW(HDC, LPCWSTR family, FONTENUMPROC, LPARAM): calls back with ENUMLOGFONTW and
/// NEWTEXTMETRICW in guest memory. Returns the last callback result.
fn enum_font_families_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hdc, pfam, proc_, lparam) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if proc_ == 0 || emu.gdi.dc(hdc).is_none() {
        return ApiResult::Ret(0);
    }
    let want = (pfam != 0).then(|| mem::wstr(emu, pfam, Some(LF_FACESIZE))).filter(|s| !s.is_empty());
    let list: Vec<_> = FAMILIES
        .iter()
        .filter(|(face, _, _)| want.as_ref().is_none_or(|w| w.eq_ignore_ascii_case(face) || map_face(w) == map_face(face)))
        .collect();
    let mut ret = 1;
    if list.is_empty() {
        return ApiResult::Ret(ret);
    }
    let size = SIZEOF_ENUMLOGFONTW + SIZEOF_NEWTEXTMETRICW;
    let buf = kernel::heap_alloc(emu, size, true);
    if buf == 0 {
        return ApiResult::Ret(0);
    }
    let (plf, ptm) = (buf, buf + SIZEOF_ENUMLOGFONTW);
    for &&(face, charset, pf) in &list {
        let lf = LogFont { height: DEFAULT_FONT_HEIGHT, weight: FW_NORMAL, charset, pitch_family: pf, face: face.into(), ..Default::default() };
        let f = resolve_font(emu, &lf);
        let mut elf = logfont_bytes(&lf);
        let mut extra = Le::default();
        extra.wchars(face, LF_FULLFACESIZE).wchars("Regular", LF_FACESIZE);
        elf.extend_from_slice(&extra.0);
        mem::write(emu, plf, &elf);
        mem::write(emu, ptm, &textmetric_bytes(&f, true));
        ret = kernel::call_guest(emu, proc_, &[plf, ptm, TRUETYPE_FONTTYPE, lparam]);
        if ret == 0 {
            break;
        }
    }
    kernel::heap_free(emu, buf);
    ApiResult::Ret(ret)
}
