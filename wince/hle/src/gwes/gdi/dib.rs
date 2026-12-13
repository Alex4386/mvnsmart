//! BITMAPINFO / BMP file parsing. Independent of Emu.

use super::constants::*;
use super::pixfmt::{default_table, rgb, PixFmt, MASKS_555, MASKS_565, MASKS_888};
use super::surface::SurfDesc;

/// A parsed BITMAPINFO.
#[derive(Clone, Debug, PartialEq)]
pub struct DibInfo {
    pub header_size: u32,
    pub width: i32,
    /// |biHeight|
    pub height: i32,
    /// biHeight as given (sign = orientation).
    pub raw_height: i32,
    pub bottom_up: bool,
    pub bpp: u32,
    pub compression: u32,
    pub size_image: u32,
    pub clr_used: u32,
    pub fmt: PixFmt,
    /// [R, G, B] masks for 16/32 bpp (as interpreted), for DIBSECTION.dsBitfields.
    pub masks: [u32; 3],
    /// Byte length of header + masks + colour table: the bits of a packed DIB start here.
    pub info_len: usize,
}

impl DibInfo {
    pub fn stride(&self) -> usize {
        SurfDesc::dib_stride(self.width, self.bpp)
    }
    pub fn image_len(&self) -> usize {
        self.stride() * self.height as usize
    }
    pub fn desc(&self) -> SurfDesc {
        SurfDesc::new(self.width, self.height, self.fmt.clone(), self.stride(), self.bottom_up)
    }
}

#[inline]
fn u16_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]]) as u32)
}
#[inline]
pub fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Parses a BITMAPINFO (BITMAPCOREHEADER, BITMAPINFOHEADER or V4/V5 header, masks, colour table).
/// `usage` = DIB_RGB_COLORS or DIB_PAL_COLORS (indices into `dc_palette`).
pub fn parse_bitmapinfo(b: &[u8], usage: u32, dc_palette: &[u32]) -> Option<DibInfo> {
    let hs = u32_at(b, 0)?;
    let (width, raw_height, bpp, compression, size_image, clr_used, quad);
    if hs == BITMAPCOREHEADER_SIZE {
        width = u16_at(b, 4)? as i32;
        raw_height = u16_at(b, 6)? as i32;
        bpp = u16_at(b, 10)?;
        compression = BI_RGB;
        size_image = 0;
        clr_used = 0;
        quad = 3usize;
    } else if hs >= BITMAPINFOHEADER_SIZE {
        width = u32_at(b, 4)? as i32;
        raw_height = u32_at(b, 8)? as i32;
        bpp = u16_at(b, 14)?;
        compression = u32_at(b, 16)?;
        size_image = u32_at(b, 20)?;
        clr_used = u32_at(b, 32)?;
        quad = 4usize;
    } else {
        return None;
    }
    if width <= 0 || raw_height == 0 || !matches!(bpp, 1 | 2 | 4 | 8 | 16 | 24 | 32) || width > 0x8000 || raw_height.unsigned_abs() > 0x8000 {
        return None;
    }
    let mut off = hs as usize;
    let mut alpha = 0;
    let masks = match compression {
        BI_RGB => match bpp {
            16 => MASKS_555,
            24 | 32 => MASKS_888,
            _ => [0; 3],
        },
        BI_BITFIELDS | BI_ALPHABITFIELDS => {
            if !(bpp == 16 || bpp == 32) {
                return None;
            }
            let base = if hs >= 52 { 40 } else { off };
            let m = [u32_at(b, base)?, u32_at(b, base + 4)?, u32_at(b, base + 8)?];
            if compression == BI_ALPHABITFIELDS || hs >= 56 {
                alpha = u32_at(b, base + 12).unwrap_or(0);
            }
            if hs < 52 {
                off += if compression == BI_ALPHABITFIELDS { 16 } else { 12 };
            }
            if m == [0, 0, 0] {
                if bpp == 16 { MASKS_565 } else { MASKS_888 }
            } else {
                m
            }
        }
        _ => return None, // BI_RLE8/BI_RLE4/JPEG/PNG: not supported by CE display drivers either.
    };
    let n_colors = if bpp <= 8 {
        if clr_used == 0 || clr_used > (1 << bpp) { 1usize << bpp } else { clr_used as usize }
    } else {
        clr_used as usize
    };
    let entry = if usage == DIB_PAL_COLORS && hs != BITMAPCOREHEADER_SIZE { 2 } else { quad };
    let mut table = Vec::with_capacity(n_colors);
    for i in 0..n_colors {
        let o = off + i * entry;
        if entry == 2 {
            let idx = u16_at(b, o).unwrap_or(0) as usize;
            table.push(dc_palette.get(idx).copied().unwrap_or(0));
        } else if let Some(q) = b.get(o..o + 3) {
            table.push(rgb(q[2] as u32, q[1] as u32, q[0] as u32));
        } else {
            break;
        }
    }
    off += n_colors * entry;
    let fmt = if bpp <= 8 {
        let mut t = table;
        if t.is_empty() {
            t = default_table(bpp);
        }
        t.resize(1 << bpp, 0);
        PixFmt::indexed(bpp, t)
    } else {
        PixFmt::masked(bpp, masks, alpha)
    };
    Some(DibInfo {
        header_size: hs,
        width,
        height: raw_height.abs(),
        raw_height,
        bottom_up: raw_height > 0,
        bpp,
        compression,
        size_image,
        clr_used,
        fmt,
        masks: if bpp > 8 { masks } else { [0; 3] },
        info_len: off,
    })
}

/// Parses a .bmp file: (info, offset of the bits in the file).
pub fn parse_bmp_file(file: &[u8]) -> Option<(DibInfo, usize)> {
    if u16_at(file, 0)? != BMP_SIGNATURE as u32 {
        return None;
    }
    let bf_off = u32_at(file, 10)? as usize;
    let info = parse_bitmapinfo(&file[BITMAPFILEHEADER_SIZE..], DIB_RGB_COLORS, &[])?;
    let packed = BITMAPFILEHEADER_SIZE + info.info_len;
    let off = if bf_off >= BITMAPFILEHEADER_SIZE + info.header_size as usize && bf_off < file.len() { bf_off } else { packed };
    Some((info, off))
}

/// Copies `src` into a zero-padded buffer of the image size (tolerates truncated files).
pub fn take_bits(src: &[u8], len: usize) -> Vec<u8> {
    let mut v = vec![0u8; len];
    let n = src.len().min(len);
    v[..n].copy_from_slice(&src[..n]);
    v
}
