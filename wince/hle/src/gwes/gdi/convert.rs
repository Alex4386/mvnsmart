//! Converting pixels between surface formats, with the Windows monochrome rules. Independent of Emu.

use super::pixfmt::PixFmt;

/// Describes the source of a blit for conversion.
#[derive(Clone, Debug)]
pub struct SrcFmt {
    pub fmt: PixFmt,
    /// Monochrome DDB: 0 bits take the destination DC's text colour, 1 bits its background colour.
    pub mono_ddb: bool,
    /// Background colour (COLORREF) of the source DC: colour -> monochrome maps it to 1 (white), the rest to 0.
    pub bk_color: u32,
}

/// Destination side of a conversion.
#[derive(Clone, Debug)]
pub struct DstFmt<'a> {
    pub fmt: &'a PixFmt,
    pub mono_ddb: bool,
    pub text_color: u32,
    pub bk_color: u32,
}

/// Converts native source pixels to native destination pixels.
pub fn convert(px: &[u32], src: &SrcFmt, dst: &DstFmt) -> Vec<u32> {
    if src.mono_ddb && dst.mono_ddb {
        return px.to_vec();
    }
    if src.mono_ddb {
        let fg = dst.fmt.from_rgb(dst.text_color);
        let bg = dst.fmt.from_rgb(dst.bk_color);
        return px.iter().map(|&p| if p == 0 { fg } else { bg }).collect();
    }
    if dst.mono_ddb {
        let key = src.fmt.from_rgb(src.bk_color);
        return px.iter().map(|&p| (p == key) as u32).collect();
    }
    if src.fmt == *dst.fmt {
        return px.to_vec();
    }
    // Memoise the last value: images are mostly runs of equal pixels.
    let mut last_in = u32::MAX;
    let mut last_out = 0;
    let mut first = true;
    px.iter()
        .map(|&p| {
            if first || p != last_in {
                first = false;
                last_in = p;
                last_out = dst.fmt.from_rgb(src.fmt.to_rgb(p));
            }
            last_out
        })
        .collect()
}

/// Converts native pixels to COLORREFs (monochrome DDBs through their black/white table).
pub fn to_colorrefs(px: &[u32], fmt: &PixFmt) -> Vec<u32> {
    px.iter().map(|&p| fmt.to_rgb(p)).collect()
}
