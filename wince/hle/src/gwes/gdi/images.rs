//! Bitmap creation (DDBs, DIB sections), bitmaps from DIB/BMP data, resource bitmaps, icons and cursors.

use super::constants::*;
use super::ctx::with_bitmap;
use super::dib::{parse_bitmapinfo, parse_bmp_file, take_bits, u32_at, DibInfo};
use super::objects::{Bitmap, Bits, GdiObj, Icon};
use super::pixfmt::{nearest, PixFmt};
use super::surface::{get_px, Surf, SurfDesc};
use crate::emu::Emu;
use crate::loader::{self, ResId};
use crate::{kernel, mem};
use wince_core::abi::{PTE_PRESENT, PTE_WRITE};

/// A GDI-owned bitmap (DDB). `bits` (if given) are copied in, rows in the bitmap's own layout.
pub fn create_owned(emu: &mut Emu, desc: SurfDesc, bits: Option<&[u8]>) -> u32 {
    let mut b = Bitmap::owned(desc);
    if let (Some(src), Bits::Owned(v)) = (bits, &mut b.bits) {
        let n = src.len().min(v.len());
        v[..n].copy_from_slice(&src[..n]);
    }
    emu.gdi.alloc(GdiObj::Bitmap(b))
}

/// CreateDIBSection core: allocates the bits in guest memory (contiguous pages shared with GDI). Returns
/// (HBITMAP, bits address).
pub fn create_dib_section(emu: &mut Emu, info: &DibInfo, init: Option<&[u8]>) -> Option<(u32, u32)> {
    let len = info.image_len();
    let pages = (len.max(1) as u32).div_ceil(4096) * 4096;
    let addr = kernel::alloc_pages(emu, pages, PTE_PRESENT | PTE_WRITE, true);
    if addr == 0 {
        return None;
    }
    if let Some(src) = init {
        let data = take_bits(src, len);
        match kernel::host_slice(emu, addr, len) {
            Some(sl) => sl.copy_from_slice(&data),
            None => mem::write(emu, addr, &data),
        }
    }
    let b = Bitmap { desc: info.desc(), bits: Bits::Guest { addr, len }, dib: Some(info.clone()), selected_in: 0 };
    Some((emu.gdi.alloc(GdiObj::Bitmap(b)), addr))
}

/// A bitmap from a DIB: an owned bitmap in the DIB's own format, or a DIB section.
pub fn bitmap_from_dib(emu: &mut Emu, info: &DibInfo, bits: &[u8], dib_section: bool) -> Option<u32> {
    if dib_section {
        return create_dib_section(emu, info, Some(bits)).map(|(h, _)| h);
    }
    let mut data = take_bits(bits, info.image_len());
    let mut desc = info.desc();
    if info.bpp == 1 {
        mono_from_table(&info.fmt.palette, &mut data);
        desc.fmt = PixFmt::mono();
    }
    Some(create_owned(emu, desc, Some(&data)))
}

/// A 1bpp DIB becoming a monochrome DDB: each colour-table entry maps to the nearest of black (0) and white (1),
/// so a (white, black) table inverts the bits and a table of two dark or two light colours gives a solid bitmap.
pub fn mono_from_table(table: &[u32], bits: &mut [u8]) {
    let white = |i: usize| nearest(&[0x000000, 0xFFFFFF], table.get(i).copied().unwrap_or(0), 1) == 1;
    match (white(0), white(1)) {
        (false, true) => {}
        (true, false) => bits.iter_mut().for_each(|b| *b = !*b),
        (false, false) => bits.fill(0),
        (true, true) => bits.fill(0xFF),
    }
}

/// A packed DIB (BITMAPINFO followed by the bits), as stored in RT_BITMAP resources.
pub fn bitmap_from_packed(emu: &mut Emu, data: &[u8], dib_section: bool) -> Option<u32> {
    let info = parse_bitmapinfo(data, DIB_RGB_COLORS, &[])?;
    let bits = data.get(info.info_len..).unwrap_or(&[]);
    bitmap_from_dib(emu, &info, bits, dib_section)
}

/// A .bmp file.
pub fn bitmap_from_file_data(emu: &mut Emu, file: &[u8], dib_section: bool) -> Option<u32> {
    let (info, off) = parse_bmp_file(file)?;
    bitmap_from_dib(emu, &info, &file[off.min(file.len())..], dib_section)
}

pub fn read_resource(emu: &mut Emu, hmod: u32, ty: u16, name: &ResId) -> Option<Vec<u8>> {
    let (addr, size) = loader::find_resource(emu, hmod, &ResId::Id(ty), name)?;
    Some(mem::read(emu, addr, size as usize))
}

/// Nearest-neighbour copy of a bitmap at a new size, same format (LoadImage with cx/cy).
pub fn scaled_copy(emu: &mut Emu, h: u32, cx: i32, cy: i32) -> Option<u32> {
    let b = emu.gdi.bitmap(h)?;
    let (src_desc, dib) = (b.desc.clone(), b.dib.clone());
    if cx <= 0 || cy <= 0 || (cx == src_desc.width && cy == src_desc.height) {
        return Some(h);
    }
    let px = with_bitmap(emu, h, |s: &mut Surf| s.extract(0, 0, s.w(), s.h()))?;
    let stride = SurfDesc::dib_stride(cx, src_desc.fmt.bpp);
    let desc = SurfDesc::new(cx, cy, src_desc.fmt.clone(), stride, src_desc.bottom_up);
    let mut buf = vec![0u8; desc.byte_len()];
    {
        let mut s = Surf::new(&desc, &mut buf);
        for y in 0..cy {
            let sy = (y * src_desc.height / cy).min(src_desc.height - 1);
            for x in 0..cx {
                let sx = (x * src_desc.width / cx).min(src_desc.width - 1);
                s.set(x, y, px[(sy * src_desc.width + sx) as usize]);
            }
        }
    }
    let nh = match dib {
        Some(mut info) => {
            info.width = cx;
            info.height = cy;
            info.raw_height = if info.bottom_up { cy } else { -cy };
            create_dib_section(emu, &info, Some(&buf))?.0
        }
        None => create_owned(emu, desc, Some(&buf)),
    };
    super::lifecycle::delete_object(emu, h);
    Some(nh)
}

/// Decodes an RT_ICON / RT_CURSOR image (cursors start with a 4-byte hotspot): XOR DIB plus AND mask.
pub fn decode_icon(data: &[u8], cursor: bool) -> Option<Icon> {
    let (hotspot, d) = if cursor {
        let hx = u16::from_le_bytes([*data.first()?, *data.get(1)?]) as i32;
        let hy = u16::from_le_bytes([*data.get(2)?, *data.get(3)?]) as i32;
        ((hx, hy), &data[SIZEOF_CURSOR_HOTSPOT..])
    } else {
        ((0, 0), data)
    };
    let mut info = parse_bitmapinfo(d, DIB_RGB_COLORS, &[])?;
    // The header height covers XOR + AND.
    let h = info.height / 2;
    info.height = h;
    info.raw_height = h;
    let w = info.width;
    let xor_desc = info.desc();
    let xor = take_bits(d.get(info.info_len..).unwrap_or(&[]), xor_desc.byte_len());
    let and_desc = SurfDesc::new(w, h, PixFmt::mono(), SurfDesc::dib_stride(w, 1), true);
    let and_off = info.info_len + xor_desc.byte_len();
    let and = take_bits(d.get(and_off..).unwrap_or(&[]), and_desc.byte_len());
    let has_alpha = info.bpp == 32 && (0..w * h).any(|i| xor.get(i as usize * 4 + 3).is_some_and(|&a| a != 0));
    let mut px = Vec::with_capacity((w * h) as usize);
    let mut opaque = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = get_px(&xor_desc, &xor, x, y);
            px.push(xor_desc.fmt.to_rgb(v));
            let transparent = if has_alpha { (v >> 24) < 128 } else { get_px(&and_desc, &and, x, y) != 0 };
            opaque.push(!transparent);
        }
    }
    Some(Icon { w, h, px, opaque, hotspot, cursor })
}

/// Picks the RT_ICON id from an RT_GROUP_ICON / RT_GROUP_CURSOR directory closest to cx x cy.
pub fn pick_group_entry(dir: &[u8], cx: i32, cy: i32, cursor: bool) -> Option<u16> {
    let count = u16::from_le_bytes([*dir.get(4)?, *dir.get(5)?]) as usize;
    let mut best: Option<(i64, u16)> = None;
    for i in 0..count {
        let e = dir.get(SIZEOF_GRPICONDIR + i * SIZEOF_GRPICONDIRENTRY..SIZEOF_GRPICONDIR + (i + 1) * SIZEOF_GRPICONDIRENTRY)?;
        let (w, h) = if cursor {
            (u16::from_le_bytes([e[0], e[1]]) as i32, u16::from_le_bytes([e[2], e[3]]) as i32 / 2)
        } else {
            (if e[0] == 0 { 256 } else { e[0] as i32 }, if e[1] == 0 { 256 } else { e[1] as i32 })
        };
        let bpp = u16::from_le_bytes([e[6], e[7]]) as i64;
        let id = u16::from_le_bytes([e[12], e[13]]);
        let score = ((w - cx).abs() + (h - cy).abs()) as i64 * 1000 - bpp.min(32);
        if best.is_none_or(|(s, _)| score < s) {
            best = Some((score, id));
        }
    }
    best.map(|(_, id)| id)
}

/// LoadIcon/LoadImage(IMAGE_ICON/IMAGE_CURSOR) from a module's resources.
pub fn load_icon_resource(emu: &mut Emu, hmod: u32, name: &ResId, cx: i32, cy: i32, cursor: bool) -> Option<u32> {
    let (gty, ty) = if cursor { (RT_GROUP_CURSOR, RT_CURSOR) } else { (RT_GROUP_ICON, RT_ICON) };
    let dir = read_resource(emu, hmod, gty, name)?;
    let id = pick_group_entry(&dir, cx, cy, cursor)?;
    let data = read_resource(emu, hmod, ty, &ResId::Id(id))?;
    let icon = decode_icon(&data, cursor)?;
    Some(emu.gdi.alloc(GdiObj::Icon(icon)))
}

/// LoadIcon(NULL, IDI_xxx): a generated 32x32 system icon (a framed square, colour by kind).
pub fn system_icon(emu: &mut Emu, id: u32) -> Option<u32> {
    if let Some(&h) = emu.gdi.sys_icons.get(&id) {
        return Some(h);
    }
    let color = match id {
        IDI_APPLICATION | IDI_WINLOGO => 0xC0C0C0,
        IDI_HAND => 0x0000FF,
        IDI_QUESTION | IDI_ASTERISK => 0xFF0000,
        IDI_EXCLAMATION => 0x00FFFF,
        _ => return None,
    };
    let n = ICON_SIZE;
    let mut px = Vec::with_capacity((n * n) as usize);
    let mut opaque = Vec::with_capacity((n * n) as usize);
    for y in 0..n {
        for x in 0..n {
            let border = x < 3 || y < 3 || x >= n - 3 || y >= n - 3;
            let edge = x < 2 || y < 2 || x >= n - 2 || y >= n - 2;
            px.push(if border { 0x000000 } else { color });
            opaque.push(!edge || border);
        }
    }
    let h = emu.gdi.alloc_ex(GdiObj::Icon(Icon { w: n, h: n, px, opaque, hotspot: (0, 0), cursor: false }), true);
    emu.gdi.sys_icons.insert(id, h);
    Some(h)
}

/// Reads a BITMAPINFO (header, masks, colour table) from guest memory, touching only the bytes it occupies.
pub fn read_bitmapinfo(emu: &mut Emu, addr: u32, usage: u32) -> Vec<u8> {
    let hs = mem::r32(emu, addr) as usize;
    if hs == BITMAPCOREHEADER_SIZE as usize {
        let head = mem::read(emu, addr, hs);
        let bpp = u16::from_le_bytes([head[10], head[11]]) as u32;
        let n = if bpp <= 8 { 1usize << bpp } else { 0 };
        return mem::read(emu, addr, hs + n * 3);
    }
    if !(BITMAPINFOHEADER_SIZE as usize..=1024).contains(&hs) {
        return mem::read(emu, addr, 4);
    }
    let head = mem::read(emu, addr, hs);
    let bpp = u16::from_le_bytes([head[14], head[15]]) as u32;
    let comp = u32_at(&head, 16).unwrap_or(0);
    let clr = u32_at(&head, 32).unwrap_or(0).min(256) as usize;
    let masks = match comp {
        BI_BITFIELDS if hs == BITMAPINFOHEADER_SIZE as usize => 12,
        BI_ALPHABITFIELDS if hs == BITMAPINFOHEADER_SIZE as usize => 16,
        _ => 0,
    };
    let n = if bpp <= 8 { if clr == 0 || clr > (1 << bpp) { 1usize << bpp } else { clr } } else { clr };
    let entry = if usage == DIB_PAL_COLORS { 2 } else { 4 };
    mem::read(emu, addr, hs + masks + n * entry)
}

/// Draws an icon or cursor at (x, y) (logical), scaled to cx x cy (0 = natural size), honouring its mask.
pub fn draw_icon(emu: &mut Emu, hdc: u32, x: i32, y: i32, hicon: u32, cx: i32, cy: i32) -> bool {
    let Some(GdiObj::Icon(icon)) = emu.gdi.obj(hicon) else { return false };
    let icon = icon.clone();
    let Some(t) = super::ctx::target(emu, hdc) else { return false };
    let (w, h) = (if cx > 0 { cx } else { icon.w }, if cy > 0 { cy } else { icon.h });
    let img = super::raster::Img { w: icon.w, h: icon.h, px: icon.px.iter().map(|&c| t.native(c)).collect(), opaque: Some(icon.opaque) };
    let dr = t.rect(&crate::gwes::Rect::new(x, y, x + w, y + h));
    let pat = super::raster::Pat::None;
    super::ctx::draw(emu, &t, dr, |s, clip| super::raster::blit(s, clip, &dr, &img, false, false, &pat, 0xCC));
    true
}

/// (width, height, hotspot) of an icon or cursor.
pub fn icon_info(emu: &Emu, hicon: u32) -> Option<(i32, i32, (i32, i32))> {
    match emu.gdi.obj(hicon) {
        Some(GdiObj::Icon(i)) => Some((i.w, i.h, i.hotspot)),
        _ => None,
    }
}
