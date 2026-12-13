use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::dib::{parse_bitmapinfo, parse_bmp_file, take_bits};
use crate::gwes::gdi::images::{decode_icon, pick_group_entry};
use crate::gwes::gdi::surface::get_px;

/// BITMAPINFOHEADER bytes.
pub fn bih(w: i32, h: i32, bpp: u16, comp: u32, clr_used: u32) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&w.to_le_bytes());
    v.extend_from_slice(&h.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&bpp.to_le_bytes());
    v.extend_from_slice(&comp.to_le_bytes());
    v.extend_from_slice(&[0; 12]);
    v.extend_from_slice(&clr_used.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v
}

/// A .bmp file around a packed DIB.
pub fn bmp_file(packed_info: &[u8], bits: &[u8]) -> Vec<u8> {
    let off = 14 + packed_info.len();
    let mut f = vec![b'B', b'M'];
    f.extend_from_slice(&((off + bits.len()) as u32).to_le_bytes());
    f.extend_from_slice(&[0; 4]);
    f.extend_from_slice(&(off as u32).to_le_bytes());
    f.extend_from_slice(packed_info);
    f.extend_from_slice(bits);
    f
}

/// Decodes a .bmp into top-down COLORREFs.
fn decode(file: &[u8]) -> (i32, i32, Vec<u32>) {
    let (info, off) = parse_bmp_file(file).expect("bmp");
    let d = info.desc();
    let bits = take_bits(&file[off..], d.byte_len());
    let px = (0..info.height).flat_map(|y| (0..info.width).map(move |x| (x, y))).map(|(x, y)| d.fmt.to_rgb(get_px(&d, &bits, x, y))).collect();
    (info.width, info.height, px)
}

#[test]
fn bmp_24bpp_bottom_up() {
    // 2x2: bottom row (first in file) blue, green; top row red, white. Rows padded to 8 bytes.
    let bits = [0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0];
    let f = bmp_file(&bih(2, 2, 24, BI_RGB, 0), &bits);
    let (w, h, px) = decode(&f);
    assert_eq!((w, h), (2, 2));
    assert_eq!(px, vec![0x0000FF, 0xFFFFFF, 0xFF0000, 0x00FF00]);
}

#[test]
fn bmp_4bpp_palette_top_down() {
    let mut info = bih(3, -1, 4, BI_RGB, 2);
    info.extend_from_slice(&[0, 0, 0, 0, 0x10, 0x20, 0x30, 0]); // black, RGB(0x30,0x20,0x10)
    let f = bmp_file(&info, &[0x10, 0x10, 0, 0]);
    let (_, _, px) = decode(&f);
    assert_eq!(px, vec![0x102030, 0x000000, 0x102030]);
}

#[test]
fn bmp_16bpp_bitfields_565_and_555_default() {
    let mut info = bih(2, 1, 16, BI_BITFIELDS, 0);
    for m in [0xF800u32, 0x07E0, 0x001F] {
        info.extend_from_slice(&m.to_le_bytes());
    }
    let f = bmp_file(&info, &[0x00, 0xF8, 0x1F, 0x00]);
    assert_eq!(decode(&f).2, vec![0x0000FF, 0xFF0000]);
    let f555 = bmp_file(&bih(1, 1, 16, BI_RGB, 0), &[0x00, 0x7C, 0, 0]);
    assert_eq!(decode(&f555).2, vec![0x0000FF]);
}

#[test]
fn bmp_32bpp_and_1bpp_and_alphabitfields() {
    let f = bmp_file(&bih(1, 1, 32, BI_RGB, 0), &[0x11, 0x22, 0x33, 0x00]);
    assert_eq!(decode(&f).2, vec![0x112233]);
    let mut mono = bih(9, 1, 1, BI_RGB, 0);
    mono.extend_from_slice(&[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0]);
    let f1 = bmp_file(&mono, &[0x80, 0x80, 0, 0]);
    let px = decode(&f1).2;
    assert_eq!((px[0], px[1], px[8]), (0xFFFFFF, 0, 0xFFFFFF));
    let mut a = bih(1, 1, 32, BI_ALPHABITFIELDS, 0);
    for m in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
        a.extend_from_slice(&m.to_le_bytes());
    }
    let info = parse_bitmapinfo(&a, DIB_RGB_COLORS, &[]).unwrap();
    assert_eq!(info.info_len, 56);
    assert_eq!(info.fmt.from_rgb(0x0000FF) >> 24, 0xFF);
}

#[test]
fn core_header_and_pal_colors_and_rejects() {
    let mut core = Vec::new();
    core.extend_from_slice(&12u32.to_le_bytes());
    core.extend_from_slice(&2u16.to_le_bytes());
    core.extend_from_slice(&1u16.to_le_bytes());
    core.extend_from_slice(&1u16.to_le_bytes());
    core.extend_from_slice(&1u16.to_le_bytes());
    core.extend_from_slice(&[0, 0, 0, 0, 0, 0xFF]); // RGBTRIPLEs: black, red
    let info = parse_bitmapinfo(&core, DIB_RGB_COLORS, &[]).unwrap();
    assert_eq!(info.fmt.palette[1], 0x0000FF);
    assert_eq!(info.info_len, 18);
    let mut pal = bih(1, 1, 1, BI_RGB, 2);
    pal.extend_from_slice(&[1, 0, 0, 0]);
    let info = parse_bitmapinfo(&pal, DIB_PAL_COLORS, &[0x111111, 0x222222]).unwrap();
    assert_eq!(info.fmt.palette[..2], [0x222222, 0x111111]);
    assert!(parse_bitmapinfo(&bih(1, 1, 8, BI_RLE8, 0), DIB_RGB_COLORS, &[]).is_none());
    assert!(parse_bitmapinfo(&bih(0, 1, 8, BI_RGB, 0), DIB_RGB_COLORS, &[]).is_none());
    assert!(parse_bmp_file(b"XX").is_none());
}

#[test]
fn icon_decoding_with_mask() {
    // 2x2 32bpp icon without alpha: XOR then 1bpp AND mask (bottom-up).
    let mut d = bih(2, 4, 32, BI_RGB, 0);
    d.extend_from_slice(&[0, 0, 0xFF, 0, 0, 0xFF, 0, 0]); // bottom row: red, green
    d.extend_from_slice(&[0xFF, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0]); // top row: blue, white
    d.extend_from_slice(&[0x40, 0, 0, 0]); // bottom row: second pixel transparent
    d.extend_from_slice(&[0x00, 0, 0, 0]);
    let icon = decode_icon(&d, false).unwrap();
    assert_eq!((icon.w, icon.h), (2, 2));
    assert_eq!(icon.px, vec![0xFF0000, 0xFFFFFF, 0x0000FF, 0x00FF00]);
    assert_eq!(icon.opaque, vec![true, true, true, false]);
    let mut cur = vec![3, 0, 4, 0];
    cur.extend_from_slice(&d);
    assert_eq!(decode_icon(&cur, true).unwrap().hotspot, (3, 4));
}

#[test]
fn group_icon_picks_closest_size() {
    let mut dir = vec![0, 0, 1, 0, 2, 0];
    dir.extend_from_slice(&[16, 16, 0, 0, 1, 0, 8, 0, 0, 0, 0, 0, 7, 0]);
    dir.extend_from_slice(&[32, 32, 0, 0, 1, 0, 32, 0, 0, 0, 0, 0, 9, 0]);
    assert_eq!(pick_group_entry(&dir, 32, 32, false), Some(9));
    assert_eq!(pick_group_entry(&dir, 16, 16, false), Some(7));
}
