//! coredll exports: bitmaps, icons and image lists loaded from resources and files.

use super::constants::*;
use super::imagelist::{self, ImageList};
use super::images::{bitmap_from_file_data, bitmap_from_packed, decode_icon, load_icon_resource, read_resource, scaled_copy, system_icon};
use super::lifecycle::delete_object;
use super::objects::GdiObj;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::loader::{self, ResId};
use crate::platform::LogLevel;
use crate::{fs, mem};

const DLL: &str = "coredll.dll";
/// ICONDIRENTRY size in .ico/.cur files.
const SIZEOF_ICONDIRENTRY: usize = 16;

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "LoadBitmapW", load_bitmap_w);
    t.def(DLL, "LoadImageW", load_image_w);
    t.def(DLL, "LoadIconW", load_icon_w);
    t.def(DLL, "DestroyIcon", destroy_icon);
    t.def(DLL, "ExtractIconExW", extract_icon_ex_w);
    t.def(DLL, "SHLoadDIBitmap", sh_load_dibitmap);
    t.def(DLL, "ImageList_Create", il_create);
    t.def(DLL, "ImageList_Add", il_add);
    t.def(DLL, "ImageList_Merge", il_merge);
    t.def(DLL, "ImageList_Draw", il_draw);
    t.def(DLL, "ImageList_GetImageCount", il_get_image_count);
    t.def(DLL, "ImageList_Destroy", il_destroy);
    t.def(DLL, "ImageList_LoadImage", il_load_image);
}

fn not_found(emu: &mut Emu, c: &ApiCall, what: &str) -> ApiResult {
    emu.log(LogLevel::Warn, "gdi", &format!("{}: {what} not found", c.name));
    c.set_last_error(emu, ERROR_RESOURCE_NAME_NOT_FOUND);
    ApiResult::Ret(0)
}

fn resource_bitmap(emu: &mut Emu, hinst: u32, name: &ResId, dib_section: bool) -> Option<u32> {
    let data = read_resource(emu, hinst, RT_BITMAP, name)?;
    bitmap_from_packed(emu, &data, dib_section)
}

/// HBITMAP LoadBitmapW(HINSTANCE, LPCWSTR name)
fn load_bitmap_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, pname) = (c.arg(emu, 0), c.arg(emu, 1));
    let name = loader::read_res_id(emu, pname);
    match resource_bitmap(emu, hinst, &name, false) {
        Some(h) => ApiResult::Ret(h),
        None => not_found(emu, c, &format!("bitmap {name:?}")),
    }
}

/// Icon or cursor from .ico/.cur file data.
fn icon_from_file(emu: &mut Emu, data: &[u8], cx: i32, cy: i32, cursor: bool) -> Option<u32> {
    let count = u16::from_le_bytes([*data.get(4)?, *data.get(5)?]) as usize;
    let mut best: Option<(i32, usize)> = None;
    for i in 0..count {
        let e = data.get(SIZEOF_GRPICONDIR + i * SIZEOF_ICONDIRENTRY..SIZEOF_GRPICONDIR + (i + 1) * SIZEOF_ICONDIRENTRY)?;
        let (w, h) = (if e[0] == 0 { 256 } else { e[0] as i32 }, if e[1] == 0 { 256 } else { e[1] as i32 });
        let score = (w - cx).abs() + (h - cy).abs();
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, i));
        }
    }
    let e = &data[SIZEOF_GRPICONDIR + best?.1 * SIZEOF_ICONDIRENTRY..];
    let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
    let off = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
    let mut icon = decode_icon(data.get(off..off.checked_add(size)?)?, false)?;
    if cursor {
        icon.cursor = true;
        icon.hotspot = (u16::from_le_bytes([e[4], e[5]]) as i32, u16::from_le_bytes([e[6], e[7]]) as i32);
    }
    Some(emu.gdi.alloc(GdiObj::Icon(icon)))
}

/// HANDLE LoadImageW(HINSTANCE, LPCWSTR name, UINT type, int cx, int cy, UINT fuLoad)
fn load_image_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, pname, ty) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let (cx, cy, flags) = (c.arg_i(emu, 3), c.arg_i(emu, 4), c.arg(emu, 5));
    let dib = flags & LR_CREATEDIBSECTION != 0;
    let icon_cx = if cx > 0 { cx } else { ICON_SIZE };
    let icon_cy = if cy > 0 { cy } else { ICON_SIZE };
    let h = if flags & LR_LOADFROMFILE != 0 {
        let path = mem::wstr(emu, pname, Some(260));
        let Some(data) = fs::read_all(emu, &path) else {
            c.set_last_error(emu, ERROR_FILE_NOT_FOUND);
            return ApiResult::Ret(0);
        };
        match ty {
            IMAGE_BITMAP => bitmap_from_file_data(emu, &data, dib),
            IMAGE_ICON | IMAGE_CURSOR => icon_from_file(emu, &data, icon_cx, icon_cy, ty == IMAGE_CURSOR),
            _ => None,
        }
    } else {
        let name = loader::read_res_id(emu, pname);
        match (ty, hinst, &name) {
            (IMAGE_ICON, 0, ResId::Id(id)) => system_icon(emu, *id as u32),
            (IMAGE_BITMAP, _, _) => resource_bitmap(emu, hinst, &name, dib),
            (IMAGE_ICON | IMAGE_CURSOR, _, _) => load_icon_resource(emu, hinst, &name, icon_cx, icon_cy, ty == IMAGE_CURSOR),
            _ => None,
        }
    };
    let h = match (h, ty) {
        (Some(b), IMAGE_BITMAP) if cx > 0 || cy > 0 => {
            let (w0, h0) = emu.gdi.bitmap(b).map_or((0, 0), |x| (x.desc.width, x.desc.height));
            scaled_copy(emu, b, if cx > 0 { cx } else { w0 }, if cy > 0 { cy } else { h0 })
        }
        (h, _) => h,
    };
    match h {
        Some(h) => ApiResult::Ret(h),
        None => not_found(emu, c, "image"),
    }
}

/// HICON LoadIconW(HINSTANCE, LPCWSTR name)
fn load_icon_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, pname) = (c.arg(emu, 0), c.arg(emu, 1));
    let name = loader::read_res_id(emu, pname);
    let h = match (hinst, &name) {
        (0, ResId::Id(id)) => system_icon(emu, *id as u32),
        _ => load_icon_resource(emu, hinst, &name, ICON_SIZE, ICON_SIZE, false),
    };
    match h {
        Some(h) => ApiResult::Ret(h),
        None => not_found(emu, c, &format!("icon {name:?}")),
    }
}

fn destroy_icon(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    if !matches!(emu.gdi.obj(h), Some(GdiObj::Icon(_))) {
        c.set_last_error(emu, ERROR_INVALID_HANDLE);
        return ApiResult::bool(false);
    }
    if !emu.gdi.is_stock(h) {
        emu.gdi.objs.remove(&h);
    }
    ApiResult::bool(true)
}

/// UINT ExtractIconExW(LPCWSTR file, int index, HICON *large, HICON *small, UINT n): icons inside other executables
/// are not extracted; reports none (documented behaviour for files without icons).
fn extract_icon_ex_w(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (pl, ps, n) = (c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    for p in [pl, ps] {
        if p != 0 && n > 0 {
            mem::w32(emu, p, 0);
        }
    }
    ApiResult::Ret(0)
}

/// HBITMAP SHLoadDIBitmap(LPCTSTR file): a DIB section from a .bmp file.
fn sh_load_dibitmap(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if p == 0 {
        return ApiResult::Ret(0);
    }
    let path = mem::wstr(emu, p, Some(260));
    let Some(data) = fs::read_all(emu, &path) else {
        c.set_last_error(emu, ERROR_FILE_NOT_FOUND);
        return ApiResult::Ret(0);
    };
    match bitmap_from_file_data(emu, &data, true) {
        Some(h) => ApiResult::Ret(h),
        None => {
            emu.log(LogLevel::Warn, "gdi", &format!("SHLoadDIBitmap({path}): not a supported BMP"));
            ApiResult::Ret(0)
        }
    }
}

fn il_create(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (cx, cy, flags, init, grow) = (c.arg_i(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2), c.arg_i(emu, 3), c.arg_i(emu, 4));
    if cx <= 0 || cy <= 0 {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(emu.gdi.alloc(GdiObj::ImageList(ImageList::new(cx, cy, flags, init, grow))))
}

fn il_add(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, bm, mask) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    ApiResult::Ret(imagelist::add(emu, h, bm, mask) as u32)
}

fn il_merge(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h1, i1, h2, i2) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2), c.arg_i(emu, 3));
    let (dx, dy) = (c.arg_i(emu, 4), c.arg_i(emu, 5));
    ApiResult::Ret(imagelist::merge(emu, h1, i1, h2, i2, dx, dy))
}

fn il_draw(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, i, hdc, x, y, style) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2), c.arg_i(emu, 3), c.arg_i(emu, 4), c.arg(emu, 5));
    ApiResult::bool(imagelist::draw_image(emu, h, i, hdc, x, y, style))
}

fn il_get_image_count(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    ApiResult::Ret(imagelist::imagelist_mut(emu, h).map_or(0, |l| l.images.len() as u32))
}

fn il_destroy(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let ok = matches!(emu.gdi.obj(h), Some(GdiObj::ImageList(_)));
    if ok {
        emu.gdi.objs.remove(&h);
    }
    ApiResult::bool(ok)
}

/// HIMAGELIST ImageList_LoadImage(HINSTANCE, LPCWSTR bmp, int cx, int grow, COLORREF mask, UINT type, UINT flags)
fn il_load_image(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, pname, cx, grow) = (c.arg(emu, 0), c.arg(emu, 1), c.arg_i(emu, 2), c.arg_i(emu, 3));
    let (key, ty, flags) = (c.arg(emu, 4), c.arg(emu, 5), c.arg(emu, 6));
    if ty != IMAGE_BITMAP {
        emu.log(LogLevel::Warn, "gdi", "ImageList_LoadImage: only IMAGE_BITMAP is supported");
        return ApiResult::Ret(0);
    }
    let bm = if flags & LR_LOADFROMFILE != 0 {
        let path = mem::wstr(emu, pname, Some(260));
        fs::read_all(emu, &path).and_then(|d| bitmap_from_file_data(emu, &d, false))
    } else {
        let name = loader::read_res_id(emu, pname);
        resource_bitmap(emu, hinst, &name, false)
    };
    let Some(bm) = bm else { return not_found(emu, c, "bitmap") };
    let (w, h) = emu.gdi.bitmap(bm).map_or((0, 0), |b| (b.desc.width, b.desc.height));
    let cx = if cx > 0 { cx } else { h.max(1) };
    let il_flags = if key != CLR_NONE { ILC_MASK } else { 0 };
    let himl = emu.gdi.alloc(GdiObj::ImageList(ImageList::new(cx, h, il_flags, w / cx.max(1), grow)));
    imagelist::add_keyed(emu, himl, bm, key);
    delete_object(emu, bm);
    ApiResult::Ret(himl)
}
