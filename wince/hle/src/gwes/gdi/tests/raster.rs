use super::Buf;
use crate::gwes::gdi::convert::{convert, DstFmt, SrcFmt};
use crate::gwes::gdi::pixfmt::PixFmt;
use crate::gwes::gdi::raster::{blit, draw_alpha, fill_rect, gradient_rect, xor_dotted_frame, Color16, Img, Pat};
use crate::gwes::gdi::shapes::{fill_polygon, line, PenDraw};
use crate::gwes::Rect;

fn full(b: &Buf) -> Vec<Rect> {
    vec![Rect::new(0, 0, b.d.width, b.d.height)]
}

#[test]
fn pixel_packing_and_bottom_up_addressing() {
    let mut b = Buf::new(10, 3, PixFmt::indexed(4, vec![0; 16]), true);
    b.surf().set(0, 0, 0xA);
    b.surf().set(1, 0, 0x5);
    // Top row of a bottom-up DIB is the last row in memory, high nibble first.
    let last = b.d.stride * 2;
    assert_eq!(b.bits[last], 0xA5);
    assert_eq!(b.bits[0], 0);
    let mut m = Buf::new(9, 2, PixFmt::mono(), false);
    m.surf().set(0, 1, 1);
    m.surf().set(8, 1, 1);
    assert_eq!(m.bits[m.d.stride], 0x80);
    assert_eq!(m.bits[m.d.stride + 1], 0x80);
    assert_eq!(m.get(8, 1), 1);
    let mut t = Buf::new(3, 2, PixFmt::rgb888(24), false);
    t.surf().set(2, 1, 0x123456);
    assert_eq!(t.get(2, 1), 0x123456);
    assert_eq!(&t.bits[t.d.stride + 6..t.d.stride + 9], &[0x56, 0x34, 0x12]);
}

#[test]
fn colour_formats_round_trip() {
    let f565 = PixFmt::rgb565();
    assert_eq!(f565.from_rgb(0x0000FF), 0xF800); // COLORREF red
    assert_eq!(f565.from_rgb(0x00FF00), 0x07E0);
    assert_eq!(f565.from_rgb(0xFF0000), 0x001F);
    assert_eq!(f565.to_rgb(0xFFFF), 0xFFFFFF);
    assert_eq!(PixFmt::rgb555().from_rgb(0x0000FF), 0x7C00);
    let f888 = PixFmt::rgb888(32);
    assert_eq!(f888.from_rgb(0x112233), 0x332211);
    assert_eq!(f888.to_rgb(0x332211), 0x112233);
}

#[test]
fn convert_565_888_and_mono() {
    let src = SrcFmt { fmt: PixFmt::rgb565(), mono_ddb: false, bk_color: 0xFFFFFF };
    let f888 = PixFmt::rgb888(32);
    let d = DstFmt { fmt: &f888, mono_ddb: false, text_color: 0, bk_color: 0xFFFFFF };
    assert_eq!(convert(&[0xF800, 0x07E0, 0x001F, 0xFFFF], &src, &d), vec![0xFF0000, 0x00FF00, 0x0000FF, 0xFFFFFF]);
    let back = SrcFmt { fmt: f888.clone(), mono_ddb: false, bk_color: 0 };
    let f565 = PixFmt::rgb565();
    let d565 = DstFmt { fmt: &f565, mono_ddb: false, text_color: 0, bk_color: 0 };
    assert_eq!(convert(&[0xFF0000, 0x0000FF], &back, &d565), vec![0xF800, 0x001F]);
    // Mono DDB -> colour: 0 = text colour, 1 = background colour of the destination DC.
    let mono = SrcFmt { fmt: PixFmt::mono(), mono_ddb: true, bk_color: 0 };
    let dm = DstFmt { fmt: &f565, mono_ddb: false, text_color: 0x0000FF, bk_color: 0x00FF00 };
    assert_eq!(convert(&[0, 1], &mono, &dm), vec![0xF800, 0x07E0]);
    // Colour -> mono DDB: the source DC's background colour becomes 1 (white), everything else 0.
    let col = SrcFmt { fmt: PixFmt::rgb565(), mono_ddb: false, bk_color: 0x00FF00 };
    let mf = PixFmt::mono();
    let to_mono = DstFmt { fmt: &mf, mono_ddb: true, text_color: 0, bk_color: 0 };
    assert_eq!(convert(&[0x07E0, 0xF800, 0x0000], &col, &to_mono), vec![1, 0, 0]);
    // 1bpp DIB sections are not mono DDBs: they use their colour table.
    let dib1 = SrcFmt { fmt: PixFmt::indexed(1, vec![0x0000FF, 0xFF0000]), mono_ddb: false, bk_color: 0 };
    assert_eq!(convert(&[0, 1], &dib1, &dm), vec![0xF800, 0x001F]);
}

#[test]
fn blit_copy_stretch_and_mirror() {
    let mut b = Buf::new(4, 4, PixFmt::rgb565(), false);
    let img = Img { w: 2, h: 2, px: vec![1, 2, 3, 4], opaque: None };
    let clip = full(&b);
    blit(&mut b.surf(), &clip, &Rect::new(0, 0, 4, 4), &img, false, false, &Pat::None, 0xCC);
    let got: Vec<u32> = (0..16).map(|i| b.get(i % 4, i / 4)).collect();
    assert_eq!(got, vec![1, 1, 2, 2, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 4, 4]);
    blit(&mut b.surf(), &clip, &Rect::new(0, 0, 2, 2), &img, true, false, &Pat::None, 0xCC);
    assert_eq!((b.get(0, 0), b.get(1, 0), b.get(0, 1)), (2, 1, 4));
    // Shrink 4 -> 2 keeps every other pixel, starting at the first.
    let big = Img { w: 4, h: 1, px: vec![10, 11, 12, 13], opaque: None };
    blit(&mut b.surf(), &clip, &Rect::new(0, 3, 2, 4), &big, false, false, &Pat::None, 0xCC);
    assert_eq!((b.get(0, 3), b.get(1, 3)), (10, 12));
}

#[test]
fn blit_rops_and_keyed_pixels() {
    let mut b = Buf::new(2, 1, PixFmt::rgb565(), false);
    b.surf().set(0, 0, 0x00FF);
    b.surf().set(1, 0, 0x00FF);
    let img = Img { w: 2, h: 1, px: vec![0x0F0F, 0x0F0F], opaque: Some(vec![true, false]) };
    let clip = full(&b);
    blit(&mut b.surf(), &clip, &Rect::new(0, 0, 2, 1), &img, false, false, &Pat::None, 0x88);
    assert_eq!(b.get(0, 0), 0x000F); // SRCAND
    assert_eq!(b.get(1, 0), 0x00FF); // transparent pixel untouched
    blit(&mut b.surf(), &clip, &Rect::new(0, 0, 1, 1), &img, false, false, &Pat::Solid(0xF000), 0xF0);
    assert_eq!(b.get(0, 0), 0xF000);
}

#[test]
fn clipping_with_region_rects() {
    let mut b = Buf::new(8, 8, PixFmt::rgb565(), false);
    let clip = vec![Rect::new(0, 0, 2, 8), Rect::new(6, 0, 8, 8)];
    fill_rect(&mut b.surf(), &clip, &Rect::new(0, 0, 8, 8), &Pat::Solid(0xFFFF), 0xF0);
    assert_eq!(b.get(1, 3), 0xFFFF);
    assert_eq!(b.get(3, 3), 0);
    assert_eq!(b.get(7, 7), 0xFFFF);
    let img = Img { w: 8, h: 8, px: vec![0x1234; 64], opaque: None };
    blit(&mut b.surf(), &clip[1..], &Rect::new(0, 0, 8, 8), &img, false, false, &Pat::None, 0xCC);
    assert_eq!(b.get(6, 0), 0x1234);
    assert_eq!(b.get(1, 0), 0xFFFF);
}

#[test]
fn pattern_tiles_from_origin_and_invert() {
    let mut b = Buf::new(4, 2, PixFmt::rgb565(), false);
    let pat = Pat::Tiled { w: 2, h: 1, px: vec![0xAAAA, 0x5555], org_x: 1, org_y: 0 };
    let c = full(&b);
    fill_rect(&mut b.surf(), &c, &Rect::new(0, 0, 4, 1), &pat, 0xF0);
    assert_eq!((b.get(0, 0), b.get(1, 0), b.get(2, 0)), (0x5555, 0xAAAA, 0x5555));
    let c = full(&b);
    fill_rect(&mut b.surf(), &c, &Rect::new(0, 0, 4, 1), &Pat::None, 0x55); // DSTINVERT
    assert_eq!(b.get(0, 0), 0xAAAA);
    let c = full(&b);
    fill_rect(&mut b.surf(), &c, &Rect::new(0, 1, 4, 2), &Pat::None, 0xFF); // WHITENESS
    assert_eq!(b.get(3, 1), 0xFFFF);
}

#[test]
fn gradient_endpoints() {
    let mut b = Buf::new(256, 2, PixFmt::rgb888(32), false);
    let c0 = Color16 { r: 0, g: 0xFF00, b: 0 };
    let c1 = Color16 { r: 0xFF00, g: 0, b: 0 };
    let c = full(&b);
    gradient_rect(&mut b.surf(), &c, &Rect::new(0, 0, 256, 2), c0, c1, false);
    assert_eq!(b.rgb(0, 0), 0x00FF00);
    let last = b.rgb(255, 1);
    assert!(last & 0xFF >= 0xFD && (last >> 8) & 0xFF <= 2, "{last:#x}");
    let mut v = Buf::new(1, 4, PixFmt::rgb888(32), false);
    let c = full(&v);
    gradient_rect(&mut v.surf(), &c, &Rect::new(0, 0, 1, 4), c1, c0, true);
    assert_eq!(v.rgb(0, 0), 0x0000FF);
    assert!(v.rgb(0, 3) & 0xFF < 0x50);
}

#[test]
fn polygon_fill_covers_exactly_the_interior() {
    let mut b = Buf::new(8, 8, PixFmt::rgb565(), false);
    let sq = [(1, 1), (5, 1), (5, 5), (1, 5)];
    let c = full(&b);
    fill_polygon(&mut b.surf(), &c, &sq, &Pat::Solid(1), 13);
    let count = (0..64).filter(|&i| b.get(i % 8, i / 8) == 1).count();
    assert_eq!(count, 16);
    assert_eq!(b.get(1, 1), 1);
    assert_eq!(b.get(5, 5), 0);
    // A triangle with ALTERNATE: a point inside is filled, outside is not.
    let mut t = Buf::new(10, 10, PixFmt::rgb565(), false);
    let c = full(&t);
    fill_polygon(&mut t.surf(), &c, &[(0, 0), (9, 0), (0, 9)], &Pat::Solid(2), 13);
    assert_eq!(t.get(1, 1), 2);
    assert_eq!(t.get(8, 8), 0);
}

#[test]
fn lines_exclude_last_pixel_and_dash() {
    let mut b = Buf::new(40, 3, PixFmt::rgb565(), false);
    let pen = PenDraw { color: 7, width: 1, dash: false, gap: None, rop2: 13 };
    let mut ph = 0;
    let c = full(&b);
    line(&mut b.surf(), &c, 0, 0, 3, 0, &pen, false, &mut ph);
    assert_eq!((b.get(0, 0), b.get(2, 0), b.get(3, 0)), (7, 7, 0));
    let dash = PenDraw { dash: true, gap: Some(9), ..pen.clone() };
    let mut ph = 0;
    let c = full(&b);
    line(&mut b.surf(), &c, 0, 1, 39, 1, &dash, true, &mut ph);
    assert_eq!(b.get(17, 1), 7);
    assert_eq!(b.get(18, 1), 9);
    assert_eq!(b.get(24, 1), 7);
    let xor = PenDraw { rop2: 7, ..pen };
    let mut ph = 0;
    let c = full(&b);
    line(&mut b.surf(), &c, 0, 0, 1, 0, &xor, true, &mut ph);
    assert_eq!((b.get(0, 0), b.get(1, 0)), (0, 7 ^ 7));
}

#[test]
fn alpha_glyph_blend_and_focus_rect() {
    let mut b = Buf::new(4, 4, PixFmt::rgb888(32), false);
    let c = full(&b);
    fill_rect(&mut b.surf(), &c, &Rect::new(0, 0, 4, 4), &Pat::Solid(0xFFFFFF), 0xF0);
    let c = full(&b);
    draw_alpha(&mut b.surf(), &c, 1, 1, 2, 1, &[255, 128], 0x000000);
    assert_eq!(b.rgb(1, 1), 0x000000);
    let mid = b.rgb(2, 1) & 0xFF;
    assert!((0x7D..=0x81).contains(&mid), "{mid:#x}");
    let c = full(&b);
    xor_dotted_frame(&mut b.surf(), &c, &Rect::new(0, 0, 4, 4));
    assert_eq!(b.rgb(0, 0), 0x000000);
    assert_eq!(b.rgb(1, 0), 0xFFFFFF);
    let c = full(&b);
    xor_dotted_frame(&mut b.surf(), &c, &Rect::new(0, 0, 4, 4));
    assert_eq!(b.rgb(0, 0), 0xFFFFFF);
}
