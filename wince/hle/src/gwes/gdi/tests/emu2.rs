//! DC-level tests of DIB transfers, image lists, gradients and shapes (no guest memory involved).

use super::dib::bih;
use super::emu::{emu, screen_dc, screen_px};
use crate::gwes::gdi::api_draw::{draw_polygon, draw_polyline, gradient, pixel};
use crate::gwes::gdi::blit::{dib_to_device, SRect};
use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::ctx::with_bitmap;
use crate::gwes::gdi::dib::parse_bitmapinfo;
use crate::gwes::gdi::imagelist::{self, ImageList};
use crate::gwes::gdi::images::create_owned;
use crate::gwes::gdi::lifecycle::select_object;
use crate::gwes::gdi::objects::{Brush, BrushKind, GdiObj, Pen};
use crate::gwes::gdi::pixfmt::PixFmt;
use crate::gwes::gdi::raster::Color16;
use crate::gwes::gdi::surface::{Surf, SurfDesc};
use crate::gwes::Rect;

/// A 2x4 24bpp bottom-up DIB whose storage rows are (bottom to top) red, green, blue, white.
fn four_rows() -> (crate::gwes::gdi::dib::DibInfo, Vec<u8>) {
    let info = parse_bitmapinfo(&bih(2, 4, 24, BI_RGB, 0), DIB_RGB_COLORS, &[]).unwrap();
    let mut bits = Vec::new();
    for bgr in [[0, 0, 0xFF], [0, 0xFF, 0], [0xFF, 0, 0], [0xFF, 0xFF, 0xFF]] {
        bits.extend_from_slice(&bgr);
        bits.extend_from_slice(&bgr);
        bits.extend_from_slice(&[0, 0]);
    }
    (info, bits)
}

#[test]
fn stretch_dibits_bottom_up_source_origin() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    let (info, bits) = four_rows();
    // Whole image: top of the screen gets the last stored row (white), bottom the first (red).
    assert!(dib_to_device(&mut emu, dc, SRect { x: 0, y: 0, w: 2, h: 4 }, &info, &bits, 0, SRect { x: 0, y: 0, w: 2, h: 4 }, SRCCOPY));
    assert_eq!(screen_px(&mut emu, 0, 0), 0xFFFF);
    assert_eq!(screen_px(&mut emu, 1, 3), 0xF800);
    // ySrc counts from the bottom for bottom-up DIBs: rows 1..3 = green, blue.
    dib_to_device(&mut emu, dc, SRect { x: 10, y: 0, w: 2, h: 2 }, &info, &bits, 0, SRect { x: 0, y: 1, w: 2, h: 2 }, SRCCOPY);
    assert_eq!(screen_px(&mut emu, 10, 0), 0x001F);
    assert_eq!(screen_px(&mut emu, 10, 1), 0x07E0);
    // Stretch x2 and mirror vertically with a negative destination height.
    dib_to_device(&mut emu, dc, SRect { x: 20, y: 8, w: 4, h: -8 }, &info, &bits, 0, SRect { x: 0, y: 0, w: 2, h: 4 }, SRCCOPY);
    assert_eq!(screen_px(&mut emu, 20, 0), 0xF800);
    assert_eq!(screen_px(&mut emu, 23, 7), 0xFFFF);
}

#[test]
fn set_dibits_partial_scanlines() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    crate::gwes::gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 10, 10), 0x808080);
    let (info, bits) = four_rows();
    // Only storage rows 2..4 (blue, white) are supplied.
    let part = &bits[2 * info.stride()..];
    dib_to_device(&mut emu, dc, SRect { x: 0, y: 0, w: 2, h: 4 }, &info, part, 2, SRect { x: 0, y: 0, w: 2, h: 4 }, SRCCOPY);
    assert_eq!(screen_px(&mut emu, 0, 0), 0xFFFF);
    assert_eq!(screen_px(&mut emu, 0, 1), 0x001F);
    let grey = PixFmt::rgb565().from_rgb(0x808080);
    assert_eq!(screen_px(&mut emu, 0, 2), grey, "rows not supplied are left alone");
}

#[test]
fn image_list_add_draw_merge() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    crate::gwes::gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 20, 20), 0x00FF00);
    let desc = SurfDesc::new(4, 2, PixFmt::rgb565(), 8, false);
    let bm = create_owned(&mut emu, desc, None);
    with_bitmap(&mut emu, bm, |s: &mut Surf| {
        for y in 0..2 {
            for x in 0..4 {
                s.set(x, y, if x % 2 == 0 { 0xF800 } else { 0xF81F });
            }
        }
    });
    let himl = emu.gdi.alloc(GdiObj::ImageList(ImageList::new(2, 2, ILC_MASK, 2, 1)));
    assert_eq!(imagelist::add_keyed(&mut emu, himl, bm, 0xFF00FF), 0);
    assert_eq!(imagelist::imagelist_mut(&mut emu, himl).unwrap().images.len(), 2);
    assert!(imagelist::draw_image(&mut emu, himl, 1, dc, 4, 4, ILD_TRANSPARENT));
    assert_eq!(screen_px(&mut emu, 4, 4), 0xF800);
    assert_eq!(screen_px(&mut emu, 5, 4), 0x07E0, "keyed pixel is transparent");
    assert!(imagelist::draw_image(&mut emu, himl, 0, dc, 8, 8, ILD_MASK));
    assert_eq!((screen_px(&mut emu, 8, 8), screen_px(&mut emu, 9, 8)), (0x0000, 0xFFFF));
    assert!(!imagelist::draw_image(&mut emu, himl, 5, dc, 0, 0, ILD_NORMAL));
    let merged = imagelist::merge(&mut emu, himl, 0, himl, 1, 1, 0);
    let l = imagelist::imagelist_mut(&mut emu, merged).unwrap();
    assert_eq!((l.cx, l.cy, l.images.len()), (3, 2, 1));
    assert_eq!(l.images[0].opaque, vec![true, true, false, true, true, false]);
}

#[test]
fn gradient_rect_and_shapes() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    let v = [(0, 0, Color16 { r: 0xFF00, g: 0, b: 0 }), (10, 4, Color16 { r: 0, g: 0, b: 0xFF00 })];
    assert!(gradient(&mut emu, dc, &v, &[(0, 1)], GRADIENT_FILL_RECT_H));
    assert_eq!(pixel(&mut emu, dc, 0, 0), 0x0000FF);
    // 9/10 of the way to blue (0xE5), quantised through RGB565.
    let b = pixel(&mut emu, dc, 9, 3) >> 16;
    assert!((0xE0..=0xEA).contains(&b), "{b:#x}");
    assert!(!gradient(&mut emu, dc, &v, &[(0, 1)], GRADIENT_FILL_TRIANGLE));
    assert_eq!(pixel(&mut emu, dc, 600, 0), CLR_INVALID);

    // Polygon: brush interior plus pen outline; Polyline leaves the final point out.
    let br = emu.gdi.alloc(GdiObj::Brush(Brush { kind: BrushKind::Solid(0xFF0000), log: (BS_SOLID, 0xFF0000, 0) }));
    let pen = emu.gdi.alloc(GdiObj::Pen(Pen { style: PS_SOLID, width: 1, color: 0x0000FF }));
    select_object(&mut emu, dc, br);
    select_object(&mut emu, dc, pen);
    assert!(draw_polygon(&mut emu, dc, &[(20, 20), (30, 20), (30, 30), (20, 30)]));
    assert_eq!(screen_px(&mut emu, 20, 20), 0xF800);
    assert_eq!(screen_px(&mut emu, 25, 25), 0x001F);
    assert!(draw_polyline(&mut emu, dc, &[(40, 40), (45, 40)]));
    assert_eq!((screen_px(&mut emu, 44, 40), screen_px(&mut emu, 45, 40)), (0xF800, 0));
}
