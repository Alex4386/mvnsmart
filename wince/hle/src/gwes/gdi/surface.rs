//! A pixel buffer view (any bpp, either orientation) and the raster-operation evaluators. Independent of Emu.

use super::pixfmt::PixFmt;

/// Geometry and format of a pixel buffer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfDesc {
    pub width: i32,
    pub height: i32,
    /// Bytes per row in memory.
    pub stride: usize,
    /// Row 0 in memory is the bottom row of the image.
    pub bottom_up: bool,
    pub fmt: PixFmt,
}

impl SurfDesc {
    pub fn new(width: i32, height: i32, fmt: PixFmt, stride: usize, bottom_up: bool) -> SurfDesc {
        SurfDesc { width, height, stride, bottom_up, fmt }
    }
    /// DWORD-aligned rows (DIBs).
    pub fn dib_stride(width: i32, bpp: u32) -> usize {
        ((width.max(0) as usize * bpp as usize).div_ceil(32)) * 4
    }
    /// WORD-aligned rows (DDBs, CreateBitmap).
    pub fn ddb_stride(width: i32, bpp: u32) -> usize {
        ((width.max(0) as usize * bpp as usize).div_ceil(16)) * 2
    }
    pub fn byte_len(&self) -> usize {
        self.stride * self.height.max(0) as usize
    }
    #[inline]
    pub fn row_offset(&self, y: i32) -> usize {
        let r = if self.bottom_up { self.height - 1 - y } else { y };
        r as usize * self.stride
    }
}

/// A mutable view of pixels.
pub struct Surf<'a> {
    pub d: &'a SurfDesc,
    pub bits: &'a mut [u8],
}

/// Reads one native pixel from raw bits (no bounds check on x/y beyond the slice).
#[inline]
pub fn get_px(d: &SurfDesc, bits: &[u8], x: i32, y: i32) -> u32 {
    let o = d.row_offset(y);
    let x = x as usize;
    match d.fmt.bpp {
        16 => {
            let i = o + x * 2;
            u16::from_le_bytes([bits[i], bits[i + 1]]) as u32
        }
        32 => {
            let i = o + x * 4;
            u32::from_le_bytes([bits[i], bits[i + 1], bits[i + 2], bits[i + 3]])
        }
        24 => {
            let i = o + x * 3;
            bits[i] as u32 | (bits[i + 1] as u32) << 8 | (bits[i + 2] as u32) << 16
        }
        8 => bits[o + x] as u32,
        bpp @ (1 | 2 | 4) => {
            let bit = x * bpp as usize;
            let byte = bits[o + bit / 8];
            let shift = 8 - bpp as usize - (bit % 8);
            (byte as u32 >> shift) & ((1 << bpp) - 1)
        }
        _ => 0,
    }
}

#[inline]
pub fn set_px(d: &SurfDesc, bits: &mut [u8], x: i32, y: i32, v: u32) {
    let o = d.row_offset(y);
    let x = x as usize;
    match d.fmt.bpp {
        16 => {
            let i = o + x * 2;
            bits[i..i + 2].copy_from_slice(&(v as u16).to_le_bytes());
        }
        32 => {
            let i = o + x * 4;
            bits[i..i + 4].copy_from_slice(&v.to_le_bytes());
        }
        24 => {
            let i = o + x * 3;
            bits[i] = v as u8;
            bits[i + 1] = (v >> 8) as u8;
            bits[i + 2] = (v >> 16) as u8;
        }
        8 => bits[o + x] = v as u8,
        bpp @ (1 | 2 | 4) => {
            let bit = x * bpp as usize;
            let i = o + bit / 8;
            let shift = 8 - bpp as usize - (bit % 8);
            let m = (((1u32 << bpp) - 1) << shift) as u8;
            bits[i] = (bits[i] & !m) | (((v << shift) as u8) & m);
        }
        _ => {}
    }
}

impl<'a> Surf<'a> {
    /// The buffer must hold `d.byte_len()` bytes (callers shrink `d.height` otherwise); panics if not.
    pub fn new(d: &'a SurfDesc, bits: &'a mut [u8]) -> Surf<'a> {
        assert!(bits.len() >= d.byte_len(), "surface buffer too small");
        Surf { d, bits }
    }
    pub fn w(&self) -> i32 {
        self.d.width
    }
    pub fn h(&self) -> i32 {
        self.d.height
    }
    pub fn fmt(&self) -> &PixFmt {
        &self.d.fmt
    }
    #[inline]
    pub fn get(&self, x: i32, y: i32) -> u32 {
        get_px(self.d, self.bits, x, y)
    }
    #[inline]
    pub fn set(&mut self, x: i32, y: i32, v: u32) {
        set_px(self.d, self.bits, x, y, v)
    }
    /// Native pixels of a rectangle (row-major, clipped to the surface; outside pixels read 0).
    pub fn extract(&self, x0: i32, y0: i32, w: i32, h: i32) -> Vec<u32> {
        // usize arithmetic: w * h overflows i32 for large rectangles (callers bound the area).
        let (wu, hu) = (w.max(0) as usize, h.max(0) as usize);
        let mut out = vec![0u32; wu * hu];
        for y in 0..hu {
            let sy = i64::from(y0) + y as i64;
            if sy < 0 || sy >= i64::from(self.h()) {
                continue;
            }
            for x in 0..wu {
                let sx = i64::from(x0) + x as i64;
                if sx >= 0 && sx < i64::from(self.w()) {
                    out[y * wu + x] = self.get(sx as i32, sy as i32);
                }
            }
        }
        out
    }
}

/// Applies a binary raster operation (R2_*, 1..=16) to pen `p` and destination `d`.
#[inline]
pub fn rop2(op: u32, p: u32, d: u32) -> u32 {
    match op {
        13 => p,
        11 => d,
        7 => p ^ d,
        _ => {
            let t = op.wrapping_sub(1) & 0xF;
            let mut r = 0;
            if t & 1 != 0 {
                r |= !p & !d;
            }
            if t & 2 != 0 {
                r |= !p & d;
            }
            if t & 4 != 0 {
                r |= p & !d;
            }
            if t & 8 != 0 {
                r |= p & d;
            }
            r
        }
    }
}

/// Applies a ternary raster operation (the ROP3 index byte, bits 16..23 of the ROP code) to pattern, source and
/// destination. Bit (P<<2 | S<<1 | D) of the index is the result for those input bits.
#[inline]
pub fn rop3(idx: u8, p: u32, s: u32, d: u32) -> u32 {
    match idx {
        0xCC => s,
        0xF0 => p,
        0xAA => d,
        0x00 => 0,
        0xFF => u32::MAX,
        0x88 => s & d,
        0xEE => s | d,
        0x66 => s ^ d,
        0x5A => p ^ d,
        0x55 => !d,
        0x33 => !s,
        0x44 => s & !d,
        0xBB => !s | d,
        0xC0 => p & s,
        0x11 => !(s | d),
        _ => {
            let mut r = 0u32;
            for m in 0..8u8 {
                if idx & (1 << m) == 0 {
                    continue;
                }
                let pp = if m & 4 != 0 { p } else { !p };
                let ss = if m & 2 != 0 { s } else { !s };
                let dd = if m & 1 != 0 { d } else { !d };
                r |= pp & ss & dd;
            }
            r
        }
    }
}

/// The ROP3 index byte of a ROP code.
#[inline]
pub fn rop_index(rop: u32) -> u8 {
    (rop >> 16) as u8
}

/// Does the ROP read the source?
pub fn rop_uses_src(idx: u8) -> bool {
    ((idx >> 2) & 0x33) != (idx & 0x33)
}

/// Does the ROP read the pattern?
pub fn rop_uses_pat(idx: u8) -> bool {
    ((idx >> 4) & 0x0F) != (idx & 0x0F)
}

/// Does the ROP read the destination?
pub fn rop_uses_dst(idx: u8) -> bool {
    ((idx >> 1) & 0x55) != (idx & 0x55)
}
