//! Pixel formats and colour conversion. Colours outside a surface are COLORREFs (0x00BBGGRR).
//! "Native" values are what a surface stores per pixel (palette index, masked RGB, ...).

/// One colour channel of a masked format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Chan {
    pub shift: u32,
    pub bits: u32,
}

impl Chan {
    pub fn from_mask(mask: u32) -> Chan {
        if mask == 0 {
            return Chan::default();
        }
        let shift = mask.trailing_zeros();
        let bits = (mask >> shift).trailing_ones();
        Chan { shift, bits }
    }
    #[inline]
    fn max(&self) -> u32 {
        if self.bits >= 32 { u32::MAX } else { (1u32 << self.bits) - 1 }
    }
    /// An 8-bit channel value to this channel. Narrower channels keep the top bits (truncation), as Windows and the
    /// CE display drivers do, so a COLORREF maps to the same RGB565 value an application computes with
    /// `(r >> 3) << 11 | ...` (colour keys of TransparentImage depend on that). Wider channels replicate the bits.
    #[inline]
    pub fn pack(&self, c8: u32) -> u32 {
        let c8 = c8 & 0xFF;
        match self.bits {
            0 => 0,
            1..=8 => (c8 >> (8 - self.bits)) << self.shift,
            _ => {
                let m = self.max() as u64;
                (((c8 as u64 * m + 127) / 255) as u32) << self.shift
            }
        }
    }
    #[inline]
    pub fn unpack(&self, v: u32) -> u32 {
        if self.bits == 0 {
            return 0;
        }
        let m = self.max();
        let x = (v >> self.shift) & m;
        match self.bits {
            8 => x,
            5 => (x << 3) | (x >> 2),
            6 => (x << 2) | (x >> 4),
            _ => ((x as u64 * 255 + m as u64 / 2) / m as u64) as u32,
        }
    }
    pub fn mask(&self) -> u32 {
        if self.bits == 0 { 0 } else { self.max() << self.shift }
    }
}

/// How a surface stores its pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixFmt {
    /// 1, 2, 4, 8, 16, 24 or 32.
    pub bpp: u32,
    pub r: Chan,
    pub g: Chan,
    pub b: Chan,
    /// Alpha channel of BI_ALPHABITFIELDS formats; written opaque.
    pub a: Chan,
    /// COLORREFs for bpp <= 8.
    pub palette: Vec<u32>,
}

pub const MASKS_565: [u32; 3] = [0xF800, 0x07E0, 0x001F];
pub const MASKS_555: [u32; 3] = [0x7C00, 0x03E0, 0x001F];
pub const MASKS_888: [u32; 3] = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF];

#[inline]
pub fn rgb(r: u32, g: u32, b: u32) -> u32 {
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16)
}
#[inline]
pub fn red(c: u32) -> u32 {
    c & 0xFF
}
#[inline]
pub fn green(c: u32) -> u32 {
    (c >> 8) & 0xFF
}
#[inline]
pub fn blue(c: u32) -> u32 {
    (c >> 16) & 0xFF
}

impl PixFmt {
    pub fn masked(bpp: u32, masks: [u32; 3], alpha: u32) -> PixFmt {
        PixFmt {
            bpp,
            r: Chan::from_mask(masks[0]),
            g: Chan::from_mask(masks[1]),
            b: Chan::from_mask(masks[2]),
            a: Chan::from_mask(alpha),
            palette: Vec::new(),
        }
    }
    pub fn rgb565() -> PixFmt {
        PixFmt::masked(16, MASKS_565, 0)
    }
    #[cfg(test)]
    pub fn rgb555() -> PixFmt {
        PixFmt::masked(16, MASKS_555, 0)
    }
    /// 24 or 32 bpp BI_RGB (B, G, R in memory order).
    pub fn rgb888(bpp: u32) -> PixFmt {
        PixFmt::masked(bpp, MASKS_888, 0)
    }
    pub fn indexed(bpp: u32, palette: Vec<u32>) -> PixFmt {
        PixFmt { bpp, r: Chan::default(), g: Chan::default(), b: Chan::default(), a: Chan::default(), palette }
    }
    /// Monochrome DDB: 0 = black, 1 = white.
    pub fn mono() -> PixFmt {
        PixFmt::indexed(1, vec![0x000000, 0xFFFFFF])
    }
    pub fn is_indexed(&self) -> bool {
        self.bpp <= 8
    }
    /// Every bit a pixel can hold set (WHITENESS, DSTINVERT).
    pub fn all_ones(&self) -> u32 {
        if self.bpp >= 32 { u32::MAX } else { (1u32 << self.bpp) - 1 }
    }
    /// The closest native value for a COLORREF.
    #[allow(clippy::wrong_self_convention)]
    pub fn from_rgb(&self, c: u32) -> u32 {
        if self.is_indexed() {
            return nearest(&self.palette, c, self.all_ones());
        }
        self.r.pack(red(c)) | self.g.pack(green(c)) | self.b.pack(blue(c)) | self.a.mask()
    }
    pub fn to_rgb(&self, v: u32) -> u32 {
        if self.is_indexed() {
            return self.palette.get(v as usize).copied().unwrap_or(if v == 0 { 0 } else { 0xFFFFFF });
        }
        rgb(self.r.unpack(v), self.g.unpack(v), self.b.unpack(v))
    }
}

/// Index of the palette entry closest to `c` (squared RGB distance). Empty palettes map to black/white.
pub fn nearest(pal: &[u32], c: u32, max_index: u32) -> u32 {
    if pal.is_empty() {
        let lum = red(c) * 30 + green(c) * 59 + blue(c) * 11;
        return if lum >= 128 * 100 { max_index } else { 0 };
    }
    let mut best = 0usize;
    let mut best_d = u32::MAX;
    for (i, &p) in pal.iter().enumerate() {
        let dr = red(p) as i32 - red(c) as i32;
        let dg = green(p) as i32 - green(c) as i32;
        let db = blue(p) as i32 - blue(c) as i32;
        let d = (dr * dr + dg * dg + db * db) as u32;
        if d < best_d {
            best_d = d;
            best = i;
            if d == 0 {
                break;
            }
        }
        if i as u32 >= max_index {
            break;
        }
    }
    best as u32
}

/// The 20 static colours of the CE/Windows default palette (DEFAULT_PALETTE).
pub fn default_palette() -> Vec<u32> {
    vec![
        0x000000, 0x000080, 0x008000, 0x008080, 0x800000, 0x800080, 0x808000, 0xC0C0C0, 0xC0DCC0, 0xF0CAA6, 0xF0FBFF,
        0xA4A0A0, 0x808080, 0x0000FF, 0x00FF00, 0x00FFFF, 0xFF0000, 0xFF00FF, 0xFFFF00, 0xFFFFFF,
    ]
}

/// The default colour table of an indexed DIB/bitmap that has none: a grey ramp for 1/2/4 bpp, else the
/// default palette padded with black.
pub fn default_table(bpp: u32) -> Vec<u32> {
    let n = 1usize << bpp.min(8);
    match bpp {
        1 => vec![0x000000, 0xFFFFFF],
        2 | 4 => (0..n).map(|i| {
            let v = (i * 255 / (n - 1)) as u32;
            rgb(v, v, v)
        }).collect(),
        _ => {
            let mut p = default_palette();
            p.resize(n, 0);
            p
        }
    }
}
