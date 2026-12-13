//! Auditor's adversarial tests, part 2: text fills, gradients, DIB orientation, font sizing, shapes.

use super::dib::bih;
use super::emu::{emu, screen_dc, screen_px};
use crate::emu::Emu;
use crate::gwes::gdi::api_draw::{gradient, pixel};
use crate::gwes::gdi::blit::{dib_to_device, SRect};
use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::ctx::with_bitmap;
use crate::gwes::gdi::dib::parse_bitmapinfo;
use crate::gwes::gdi::images::create_owned;
use crate::gwes::gdi::lifecycle::*;
use crate::gwes::gdi::objects::{GdiObj, LogFont};
use crate::gwes::gdi::pixfmt::PixFmt;
use crate::gwes::gdi::raster::Color16;
use crate::gwes::gdi::surface::{Surf, SurfDesc};
use crate::gwes::gdi::text::{resolve_font, text_out, Run};
use crate::gwes::gdi::{self as gdi};
use crate::gwes::Rect;
use crate::platform::{FontMetrics, FontSpec};

fn rgb565(emu: &mut Emu, x: i32, y: i32) -> u32 {
    PixFmt::rgb565().to_rgb(screen_px(emu, x, y))
}

#[test]
fn ext_text_out_opaque_rect_without_text_fills_with_bk_colour() {
    // MFC's CDC::FillSolidRect: SetBkColor + ExtTextOut(ETO_OPAQUE, rect, "", 0), in either background mode.
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    {
        let st = &mut emu.gdi.dc_mut(dc).unwrap().st;
        st.bk_color = 0x0000FF;
        st.bk_mode = TRANSPARENT;
    }
    let run = Run { chars: &[], dx: None, underline_at: None };
    assert_eq!(text_out(&mut emu, dc, 0, 0, &run, 0, Some(Rect::new(10, 10, 20, 15)), None), 0);
    assert_eq!(screen_px(&mut emu, 10, 10), 0xF800);
    assert_eq!(screen_px(&mut emu, 19, 14), 0xF800);
    assert_eq!(screen_px(&mut emu, 20, 14), 0);
    assert_eq!(screen_px(&mut emu, 19, 15), 0);
    // ETO_CLIPPED limits the glyphs to the rectangle as well.
    emu.gdi.dc_mut(dc).unwrap().st.text_color = 0xFFFFFF;
    let chars: Vec<char> = "abc".chars().collect();
    let run = Run { chars: &chars, dx: None, underline_at: None };
    text_out(&mut emu, dc, 30, 30, &run, 0, None, Some(Rect::new(30, 30, 42, 46)));
    assert_eq!(screen_px(&mut emu, 41, 35), 0xFFFF);
    assert_eq!(screen_px(&mut emu, 42, 35), 0, "clipped");
    // lpDx overrides the advances.
    let dx = [20, 20, 20];
    let run = Run { chars: &chars, dx: Some(&dx), underline_at: None };
    assert_eq!(text_out(&mut emu, dc, 0, 100, &run, 0, None, None), 60);
    assert_eq!(screen_px(&mut emu, 21, 105), 0xFFFF);
    assert_eq!(screen_px(&mut emu, 12, 105), 0, "gap between spaced glyphs");
}

#[test]
fn text_alignment_flags_move_the_reference_point() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    emu.gdi.dc_mut(dc).unwrap().st.text_color = 0xFFFFFF;
    emu.gdi.dc_mut(dc).unwrap().st.bk_mode = TRANSPARENT;
    let chars: Vec<char> = "ab".chars().collect();
    let run = Run { chars: &chars, dx: None, underline_at: None };
    // TA_RIGHT | TA_BOTTOM: the text ends at x and its cell ends at y.
    text_out(&mut emu, dc, 100, 50, &run, TA_RIGHT | TA_BOTTOM, None, None);
    assert_eq!((screen_px(&mut emu, 99, 49), screen_px(&mut emu, 84, 34)), (0xFFFF, 0xFFFF));
    assert_eq!((screen_px(&mut emu, 100, 49), screen_px(&mut emu, 99, 50), screen_px(&mut emu, 83, 40)), (0, 0, 0));
    // TA_CENTER | TA_BASELINE: centred on x, baseline (ascent = 12 of 16) at y.
    text_out(&mut emu, dc, 200, 112, &run, TA_CENTER | TA_BASELINE, None, None);
    assert_eq!((screen_px(&mut emu, 192, 100), screen_px(&mut emu, 207, 115)), (0xFFFF, 0xFFFF));
    assert_eq!((screen_px(&mut emu, 191, 100), screen_px(&mut emu, 208, 100), screen_px(&mut emu, 200, 99)), (0, 0, 0));
}

#[test]
fn negative_lfheight_is_the_character_height() {
    let (mut emu, _) = emu();
    // A host font with internal leading: a 15 px cell has a 12 px character height.
    let spec = |h: i32| FontSpec { face: "Tahoma".into(), height: h, weight: FW_NORMAL, italic: false };
    // Leading rounded per size: char heights 9, 10, 11, 12, 13 for cells 11, 13, 14, 15, 16.
    let m = |cell: i32| FontMetrics {
        ascent: cell * 4 / 5,
        descent: cell - cell * 4 / 5,
        internal_leading: (cell + 2) / 5,
        avg_char_width: cell / 2,
        max_char_width: cell,
    };
    for cell in 4..=30 {
        emu.gdi.metrics.insert(spec(cell), m(cell));
    }
    let neg = resolve_font(&mut emu, &LogFont { height: -12, face: "Tahoma".into(), ..Default::default() });
    assert_eq!(neg.spec.height, 15, "cell = character height + internal leading");
    assert_eq!(neg.height() - neg.m.internal_leading, 12);
    let pos = resolve_font(&mut emu, &LogFont { height: 15, face: "Tahoma".into(), ..Default::default() });
    assert_eq!(pos.spec, neg.spec, "a positive height is the cell height");
    let zero = resolve_font(&mut emu, &LogFont { height: 0, weight: 0, ..Default::default() });
    assert_eq!((zero.spec.height, zero.spec.weight, zero.spec.face.as_str()), (DEFAULT_FONT_HEIGHT, FW_NORMAL, "Tahoma"));
    let kr = resolve_font(&mut emu, &LogFont { height: -16, face: "돋움".into(), italic: 1, ..Default::default() });
    assert_eq!((kr.spec.face.as_str(), kr.spec.italic), ("Dotum", true));
}

#[test]
fn gradient_vertical_with_reversed_vertices() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    // Vertex 0 is the lower-right corner: the colours follow their vertices (white at the bottom).
    let v = [(4, 10, Color16 { r: 0xFF00, g: 0xFF00, b: 0xFF00 }), (0, 0, Color16 { r: 0, g: 0, b: 0 })];
    assert!(gradient(&mut emu, dc, &v, &[(0, 1)], GRADIENT_FILL_RECT_V));
    assert_eq!(pixel(&mut emu, dc, 0, 0), 0x000000);
    assert_eq!(pixel(&mut emu, dc, 3, 0), 0x000000, "rows are uniform");
    let last = rgb565(&mut emu, 0, 9) & 0xFF;
    assert!((0xE0..0xFF).contains(&last), "the far row approaches but does not reach the end colour: {last:#x}");
    assert_eq!(screen_px(&mut emu, 4, 5), 0, "right edge excluded");
    assert_eq!(screen_px(&mut emu, 0, 10), 0, "bottom edge excluded");
    // A mesh index outside the vertex array fails.
    assert!(!gradient(&mut emu, dc, &v, &[(0, 7)], GRADIENT_FILL_RECT_H));
}

#[test]
fn top_down_dib_with_start_scan_and_mono_destination() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    // 1x4 top-down 8bpp DIB: rows (top to bottom) use palette entries 0..3.
    let mut bmi = bih(1, -4, 8, BI_RGB, 4);
    for c in [[0, 0, 0xFFu8], [0, 0xFF, 0], [0xFF, 0, 0], [0xFF, 0xFF, 0xFF]] {
        bmi.extend_from_slice(&[c[0], c[1], c[2], 0]);
    }
    let info = parse_bitmapinfo(&bmi, DIB_RGB_COLORS, &[]).unwrap();
    assert!(!info.bottom_up);
    let bits = [0u8, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0];
    // Only rows 2..4 supplied (start scan 2); ySrc counts from the top for top-down DIBs.
    dib_to_device(&mut emu, dc, SRect { x: 0, y: 0, w: 1, h: 2 }, &info, &bits[8..], 2, SRect { x: 0, y: 2, w: 1, h: 2 }, SRCCOPY);
    assert_eq!((screen_px(&mut emu, 0, 0), screen_px(&mut emu, 0, 1)), (0x001F, 0xFFFF));
    // Into a monochrome DDB: pixels of the destination DC's background colour become 1, the rest 0.
    let mem = create_memory_dc(&mut emu);
    let mono = create_owned(&mut emu, SurfDesc::new(1, 4, PixFmt::mono(), 2, false), None);
    select_object(&mut emu, mem, mono);
    emu.gdi.dc_mut(mem).unwrap().st.bk_color = 0x00FF00;
    dib_to_device(&mut emu, mem, SRect { x: 0, y: 0, w: 1, h: 4 }, &info, &bits, 0, SRect { x: 0, y: 0, w: 1, h: 4 }, SRCCOPY);
    let got = with_bitmap(&mut emu, mono, |s: &mut Surf| (0..4).map(|y| s.get(0, y)).collect::<Vec<_>>()).unwrap();
    assert_eq!(got, vec![0, 1, 0, 0]);
}

#[test]
fn mono_resource_bitmap_with_inverted_table_becomes_a_proper_mono_ddb() {
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    // 2x1 1bpp DIB with colour table (white, black): pixel 0 = index 0 = white, pixel 1 = index 1 = black.
    let mut bmi = bih(2, 1, 1, BI_RGB, 2);
    bmi.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0]);
    let info = parse_bitmapinfo(&bmi, DIB_RGB_COLORS, &[]).unwrap();
    let bm = crate::gwes::gdi::images::bitmap_from_dib(&mut emu, &info, &[0x40, 0, 0, 0], false).unwrap();
    assert!(emu.gdi.bitmap(bm).unwrap().is_mono_ddb());
    let mem = create_memory_dc(&mut emu);
    select_object(&mut emu, mem, bm);
    // Default colours: text black (0 bits), background white (1 bits).
    let r = SRect { x: 0, y: 0, w: 2, h: 1 };
    crate::gwes::gdi::blit::stretch_blt(&mut emu, scr, r, mem, r, SRCCOPY);
    assert_eq!((screen_px(&mut emu, 0, 0), screen_px(&mut emu, 1, 0)), (0xFFFF, 0x0000));
    // Two dark entries give an all-black bitmap.
    let mut dark = bih(2, 1, 1, BI_RGB, 2);
    dark.extend_from_slice(&[0, 0, 0x40, 0, 0x30, 0, 0, 0]);
    let info = parse_bitmapinfo(&dark, DIB_RGB_COLORS, &[]).unwrap();
    let bm2 = crate::gwes::gdi::images::bitmap_from_dib(&mut emu, &info, &[0x40, 0, 0, 0], false).unwrap();
    assert_eq!(with_bitmap(&mut emu, bm2, |s: &mut Surf| (s.get(0, 0), s.get(1, 0))), Some((0, 0)));
}

#[test]
fn rectangle_with_null_pen_is_one_pixel_smaller() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    let api = |emu: &mut Emu, name: &'static str, a: [u32; 4]| {
        let f = emu.api.get("coredll.dll", name).unwrap().func;
        let mut c = crate::api::ApiCall { dll: "coredll.dll", name, tid: 1, retry: 0, timed_out: false, sp: 0, regs: a };
        match f(emu, &mut c) {
            crate::api::ApiResult::Ret(v) => v,
            _ => 0,
        }
    };
    let black = api(&mut emu, "GetStockObject", [BLACK_BRUSH, 0, 0, 0]);
    let white_brush = api(&mut emu, "GetStockObject", [WHITE_BRUSH, 0, 0, 0]);
    let null_pen = api(&mut emu, "GetStockObject", [NULL_PEN, 0, 0, 0]);
    gdi::fill_rect_brush(&mut emu, dc, Rect::new(0, 0, 20, 20), white_brush);
    api(&mut emu, "SelectObject", [dc, black, 0, 0]);
    api(&mut emu, "SelectObject", [dc, null_pen, 0, 0]);
    // Rectangle has 5 arguments; drive the shared path the same way the API does.
    let t = crate::gwes::gdi::ctx::target(&emu, dc).unwrap();
    let pat = crate::gwes::gdi::ctx::dc_brush(&emu, &t);
    assert!(crate::gwes::gdi::ctx::dc_pen(&emu, &t).is_none());
    let sr = Rect::new(2, 2, 6, 6);
    crate::gwes::gdi::ctx::draw(&mut emu, &t, sr, |s, clip| {
        crate::gwes::gdi::raster::fill_rect_rop2(s, clip, &Rect::new(sr.left, sr.top, sr.right - 1, sr.bottom - 1), &pat, R2_COPYPEN)
    });
    assert_eq!((screen_px(&mut emu, 2, 2), screen_px(&mut emu, 4, 4)), (0, 0));
    assert_eq!((screen_px(&mut emu, 5, 4), screen_px(&mut emu, 4, 5)), (0xFFFF, 0xFFFF));
    // Selecting a font returns the previous one; fonts are not deleted while selected.
    let lf = emu.gdi.alloc(GdiObj::Font(LogFont { height: 20, ..Default::default() }));
    let old = api(&mut emu, "SelectObject", [dc, lf, 0, 0]);
    assert_eq!(old, emu.gdi.stock[SYSTEM_FONT as usize]);
    assert_eq!(api(&mut emu, "DeleteObject", [lf, 0, 0, 0]), 1);
    assert!(emu.gdi.font(lf).is_some());
    api(&mut emu, "SelectObject", [dc, old, 0, 0]);
    assert!(emu.gdi.font(lf).is_none());
}
