//! Auditor's adversarial tests: semantics where a plausible implementation is subtly wrong.

use super::emu::{emu, screen_dc, screen_px};
use super::Buf;
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::gdi::blit::{stretch_blt, transparent_image, SRect};
use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::ctx::with_bitmap;
use crate::gwes::gdi::dib::parse_bitmapinfo;
use crate::gwes::gdi::images::create_owned;
use crate::gwes::gdi::lifecycle::*;
use crate::gwes::gdi::objects::{Bitmap, Brush, BrushKind, GdiObj};
use crate::gwes::gdi::pixfmt::PixFmt;
use crate::gwes::gdi::raster::Pat;
use crate::gwes::gdi::region::Region;
use crate::gwes::gdi::shapes::{fill_polygon, line, PenDraw};
use crate::gwes::gdi::surface::{Surf, SurfDesc};
use crate::gwes::gdi::text::{dc_font, text_out, Run};
use crate::gwes::gdi::{self as gdi};
use crate::gwes::{Point, Rect};

/// Calls a registered coredll API whose arguments all fit in R0..R3.
fn call(emu: &mut Emu, name: &'static str, args: [u32; 4]) -> u32 {
    let f = emu.api.get("coredll.dll", name).unwrap_or_else(|| panic!("{name} not registered")).func;
    let mut c = ApiCall { dll: "coredll.dll", name, tid: 1, retry: 0, timed_out: false, sp: 0, regs: args };
    match f(emu, &mut c) {
        ApiResult::Ret(v) => v,
        ApiResult::Void => 0,
        _ => panic!("{name}: unexpected result kind"),
    }
}

fn ddb(emu: &mut Emu, w: i32, h: i32, fmt: PixFmt) -> u32 {
    let stride = SurfDesc::ddb_stride(w, fmt.bpp);
    create_owned(emu, SurfDesc::new(w, h, fmt, stride, false), None)
}

fn set_pixels(emu: &mut Emu, bm: u32, px: &[(i32, i32, u32)]) {
    with_bitmap(emu, bm, |s: &mut Surf| px.iter().for_each(|&(x, y, v)| s.set(x, y, v)));
}

/// RGB -> RGB565 the way applications compute it (and the way Windows/GPE convert): keep the top bits.
fn app565(c: u32) -> u32 {
    let (r, g, b) = (c & 0xFF, (c >> 8) & 0xFF, (c >> 16) & 0xFF);
    ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3)
}

#[test]
fn colorref_to_565_truncates_like_windows() {
    let f = PixFmt::rgb565();
    for c in [0xC0C0C0, 0x808080, 0x7F7F7F, 0x0F0F0F, 0xFCFCFC, 0x123456, 0xFF00FF] {
        assert_eq!(f.from_rgb(c), app565(c), "{c:#08x}");
    }
    // 565 -> 888 replicates the top bits, so white and black survive a round trip.
    assert_eq!(f.to_rgb(f.from_rgb(0xFFFFFF)), 0xFFFFFF);
    assert_eq!(f.to_rgb(0xC618), 0xC6C3C6);
}

#[test]
fn transparent_image_key_matches_app_written_565_pixels() {
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    gdi::fill_rect(&mut emu, scr, Rect::new(0, 0, 4, 1), 0x00FF00);
    let bm = ddb(&mut emu, 2, 1, PixFmt::rgb565());
    // The app fills its own 565 buffer with a grey key it computed itself.
    set_pixels(&mut emu, bm, &[(0, 0, app565(0xC0C0C0)), (1, 0, 0x001F)]);
    assert!(transparent_image(&mut emu, scr, SRect { x: 0, y: 0, w: 2, h: 1 }, bm, SRect { x: 0, y: 0, w: 2, h: 1 }, 0xC0C0C0));
    assert_eq!(screen_px(&mut emu, 0, 0), 0x07E0, "key pixel must be transparent");
    assert_eq!(screen_px(&mut emu, 1, 0), 0x001F);
}

#[test]
fn classic_mask_blit_through_a_mono_bitmap() {
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    gdi::fill_rect(&mut emu, scr, Rect::new(0, 0, 2, 1), 0x00FF00);
    let (img_dc, mask_dc) = (create_memory_dc(&mut emu), create_memory_dc(&mut emu));
    let img = ddb(&mut emu, 2, 1, PixFmt::rgb565());
    set_pixels(&mut emu, img, &[(0, 0, 0xF81F), (1, 0, 0x001F)]);
    select_object(&mut emu, img_dc, img);
    // CreateCompatibleBitmap on a fresh memory DC gives a monochrome bitmap.
    let mask = ddb(&mut emu, 2, 1, PixFmt::mono());
    select_object(&mut emu, mask_dc, mask);
    emu.gdi.dc_mut(img_dc).unwrap().st.bk_color = 0xFF00FF;
    let r = SRect { x: 0, y: 0, w: 2, h: 1 };
    assert!(stretch_blt(&mut emu, mask_dc, r, img_dc, r, SRCCOPY));
    assert_eq!(with_bitmap(&mut emu, mask, |s: &mut Surf| (s.get(0, 0), s.get(1, 0))), Some((1, 0)));
    // dst ^= img; dst &= mask (1 -> white, 0 -> black on a colour DC); dst ^= img.
    stretch_blt(&mut emu, scr, r, img_dc, r, SRCINVERT);
    stretch_blt(&mut emu, scr, r, mask_dc, r, SRCAND);
    stretch_blt(&mut emu, scr, r, img_dc, r, SRCINVERT);
    assert_eq!((screen_px(&mut emu, 0, 0), screen_px(&mut emu, 1, 0)), (0x07E0, 0x001F));
}

#[test]
fn stretch_shrink_samples_and_double_mirror_cancels() {
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    let mem = create_memory_dc(&mut emu);
    let bm = ddb(&mut emu, 4, 1, PixFmt::rgb565());
    set_pixels(&mut emu, bm, &[(0, 0, 1), (1, 0, 2), (2, 0, 3), (3, 0, 4)]);
    select_object(&mut emu, mem, bm);
    stretch_blt(&mut emu, scr, SRect { x: 0, y: 0, w: 2, h: 1 }, mem, SRect { x: 0, y: 0, w: 4, h: 1 }, SRCCOPY);
    assert_eq!((screen_px(&mut emu, 0, 0), screen_px(&mut emu, 1, 0)), (1, 3));
    // Negative widths on both sides: no mirroring. Destination (4, w=-4) covers x = 0..4.
    stretch_blt(&mut emu, scr, SRect { x: 4, y: 1, w: -4, h: 1 }, mem, SRect { x: 4, y: 0, w: -4, h: 1 }, SRCCOPY);
    assert_eq!((0..4).map(|x| screen_px(&mut emu, x, 1)).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
    // One negative width mirrors.
    stretch_blt(&mut emu, scr, SRect { x: 0, y: 2, w: 4, h: 1 }, mem, SRect { x: 4, y: 0, w: -4, h: 1 }, SRCCOPY);
    assert_eq!((0..4).map(|x| screen_px(&mut emu, x, 2)).collect::<Vec<_>>(), vec![4, 3, 2, 1]);
}

#[test]
fn blit_into_mono_dib_section_uses_its_colour_table() {
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    gdi::fill_rect(&mut emu, scr, Rect::new(0, 0, 1, 1), 0x0000FF);
    gdi::fill_rect(&mut emu, scr, Rect::new(1, 0, 2, 1), 0xFF0000);
    // A 1bpp DIB section whose table is (blue, red): it is not a monochrome DDB.
    let mut bmi = super::dib::bih(2, 1, 1, BI_RGB, 2);
    bmi.extend_from_slice(&[0xFF, 0, 0, 0, 0, 0, 0xFF, 0]);
    let info = parse_bitmapinfo(&bmi, DIB_RGB_COLORS, &[]).unwrap();
    let mut b = Bitmap::owned(info.desc());
    b.dib = Some(info);
    let h = emu.gdi.alloc(GdiObj::Bitmap(b));
    let mem = create_memory_dc(&mut emu);
    select_object(&mut emu, mem, h);
    let r = SRect { x: 0, y: 0, w: 2, h: 1 };
    stretch_blt(&mut emu, mem, r, scr, r, SRCCOPY);
    assert_eq!(with_bitmap(&mut emu, h, |s: &mut Surf| (s.get(0, 0), s.get(1, 0))), Some((1, 0)));
}

#[test]
fn pattern_brush_aligns_to_the_window_origin() {
    let (mut emu, _) = emu();
    let dc = gdi::create_screen_dc(&mut emu, 1, Point { x: 101, y: 50 }, Rect::new(0, 0, 480, 272));
    let kind = BrushKind::Pattern { w: 2, h: 1, px: vec![0x0000FF, 0xFF0000], mono: false };
    let br = emu.gdi.alloc(GdiObj::Brush(Brush { kind, log: (BS_PATTERN, 0, 0) }));
    assert!(gdi::fill_rect_brush(&mut emu, dc, Rect::new(0, 0, 2, 1), br));
    assert_eq!((screen_px(&mut emu, 101, 50), screen_px(&mut emu, 102, 50)), (0xF800, 0x001F));
    // A monochrome pattern takes the text (0 bits) and background (1 bits) colours.
    let kind = BrushKind::Pattern { w: 2, h: 1, px: vec![0, 1], mono: true };
    let mono = emu.gdi.alloc(GdiObj::Brush(Brush { kind, log: (BS_PATTERN, 0, 0) }));
    {
        let st = &mut emu.gdi.dc_mut(dc).unwrap().st;
        st.text_color = 0x00FF00;
        st.bk_color = 0xFFFFFF;
    }
    gdi::fill_rect_brush(&mut emu, dc, Rect::new(0, 1, 2, 2), mono);
    assert_eq!((screen_px(&mut emu, 101, 51), screen_px(&mut emu, 102, 51)), (0x07E0, 0xFFFF));
}

/// Reference set membership for CombineRgn.
fn member(rs: &[Rect], x: i32, y: i32) -> bool {
    rs.iter().any(|r| r.contains(x, y))
}

#[test]
fn combine_rgn_matches_pixel_reference_on_random_inputs() {
    let mut seed = 0x1234_5678u32;
    let mut rnd = |n: i32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        ((seed >> 16) % n as u32) as i32
    };
    for _ in 0..300 {
        let mut mk = || {
            let n = rnd(4);
            (0..n)
                .map(|_| {
                    let (x, y) = (rnd(16), rnd(16));
                    Rect::new(x, y, x + rnd(8), y + rnd(8))
                })
                .collect::<Vec<_>>()
        };
        let (ra, rb) = (mk(), mk());
        let (a, b) = (Region::from_rects(&ra), Region::from_rects(&rb));
        for mode in [RGN_AND, RGN_OR, RGN_XOR, RGN_DIFF, RGN_COPY] {
            let res = Region::combine(&a, &b, mode).unwrap();
            for (i, p) in res.rects.iter().enumerate() {
                assert!(!p.is_empty(), "empty rect in result");
                for q in &res.rects[i + 1..] {
                    assert!(p.intersect(q).is_empty(), "overlapping rects {p:?} {q:?}");
                }
            }
            for y in -1..26 {
                for x in -1..26 {
                    let (ia, ib) = (member(&ra, x, y), member(&rb, x, y));
                    let want = match mode {
                        RGN_AND => ia && ib,
                        RGN_OR => ia || ib,
                        RGN_XOR => ia != ib,
                        RGN_DIFF => ia && !ib,
                        _ => ia,
                    };
                    assert_eq!(res.contains(x, y), want, "mode {mode} at ({x},{y}) a={ra:?} b={rb:?}");
                }
            }
            let expect = match res.rects.len() {
                0 => NULLREGION,
                1 => SIMPLEREGION,
                _ => COMPLEXREGION,
            };
            assert_eq!(res.complexity(), expect);
        }
    }
    assert!(Region::combine(&Region::empty(), &Region::empty(), 0).is_none());
    assert!(Region::combine(&Region::empty(), &Region::empty(), 6).is_none());
}

#[test]
fn polygon_even_odd_leaves_the_pentagram_centre_empty() {
    let mut b = Buf::new(40, 40, PixFmt::rgb565(), false);
    let clip = [Rect::new(0, 0, 40, 40)];
    let star = [(20, 1), (32, 37), (2, 14), (38, 14), (8, 37)];
    fill_polygon(&mut b.surf(), &clip, &star, &Pat::Solid(0xFFFF), R2_COPYPEN);
    assert_eq!(b.get(20, 22), 0, "centre is covered twice: outside under ALTERNATE");
    assert_eq!(b.get(20, 6), 0xFFFF, "top spike");
    assert_eq!(b.get(6, 15), 0xFFFF, "left spike");
    assert_eq!(b.get(0, 0), 0);
    // A degenerate (collinear) polygon fills nothing.
    let mut c = Buf::new(8, 8, PixFmt::rgb565(), false);
    fill_polygon(&mut c.surf(), &clip, &[(0, 0), (4, 4), (7, 7)], &Pat::Solid(0xFFFF), R2_COPYPEN);
    assert!(c.bits.iter().all(|&v| v == 0));
}

#[test]
fn lines_in_every_octant_exclude_the_last_pixel() {
    let pen = PenDraw { color: 1, width: 1, dash: false, gap: None, rop2: R2_COPYPEN };
    for (dx, dy) in [(7, 2), (2, 7), (-2, 7), (-7, 2), (-7, -2), (-2, -7), (2, -7), (7, -2), (5, 5), (-5, 5), (6, 0), (0, -6)] {
        let mut b = Buf::new(32, 32, PixFmt::rgb565(), false);
        let mut ph = 0;
        line(&mut b.surf(), &[Rect::new(0, 0, 32, 32)], 16, 16, 16 + dx, 16 + dy, &pen, false, &mut ph);
        let n = (0..32).flat_map(|y| (0..32).map(move |x| (x, y))).filter(|&(x, y)| b.get(x, y) == 1).count() as i32;
        assert_eq!(n, dx.abs().max(dy.abs()), "({dx},{dy})");
        assert_eq!(b.get(16, 16), 1, "first pixel drawn ({dx},{dy})");
        assert_eq!(b.get(16 + dx, 16 + dy), 0, "last pixel excluded ({dx},{dy})");
    }
    // XOR twice restores the destination (R2_XORPEN rubber bands).
    let xor = PenDraw { rop2: R2_XORPEN, ..pen };
    let mut b = Buf::new(16, 16, PixFmt::rgb565(), false);
    for _ in 0..2 {
        let mut ph = 0;
        line(&mut b.surf(), &[Rect::new(0, 0, 16, 16)], 1, 1, 12, 9, &xor, false, &mut ph);
    }
    assert!(b.bits.iter().all(|&v| v == 0));
}

#[test]
fn draw_text_tabstop_high_byte_is_not_read_as_flags() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    emu.gdi.dc_mut(dc).unwrap().st.text_color = 0x0000FF;
    // 4 << 8 overlaps DT_CALCRECT: with DT_TABSTOP it is the tab width (4 chars = 32 px).
    let fmt = DT_TABSTOP | DT_EXPANDTABS | DT_SINGLELINE | (4 << 8);
    let mut r = Rect::new(0, 0, 200, 20);
    let h = gdi::draw_text(&mut emu, dc, "a\tb", &mut r, fmt);
    assert_eq!(h, 16);
    assert_eq!(r, Rect::new(0, 0, 200, 20), "not a DT_CALCRECT call");
    assert_eq!(screen_px(&mut emu, 3, 5), 0xF800, "'a' drawn");
    assert_eq!(screen_px(&mut emu, 20, 5), 0xFFFF, "tab gap: opaque background");
    assert_eq!(screen_px(&mut emu, 33, 5), 0xF800, "'b' at the 32 px tab stop");
}

#[test]
fn end_ellipsis_applies_to_every_line() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    emu.gdi.dc_mut(dc).unwrap().st.bk_mode = TRANSPARENT;
    emu.gdi.dc_mut(dc).unwrap().st.text_color = 0xFFFFFF;
    let mut r = Rect::new(0, 0, 40, 100);
    gdi::draw_text(&mut emu, dc, "abcdefgh\nabcdefgh", &mut r, DT_END_ELLIPSIS | DT_NOCLIP);
    for y in [5, 21] {
        assert_eq!(screen_px(&mut emu, 39, y), 0xFFFF, "line at {y} drawn up to the width");
        assert_eq!(screen_px(&mut emu, 45, y), 0, "line at {y} shortened with an ellipsis");
    }
}

#[test]
fn blank_without_host_glyph_draws_no_box() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    emu.gdi.dc_mut(dc).unwrap().st.bk_mode = TRANSPARENT;
    emu.gdi.dc_mut(dc).unwrap().st.text_color = 0xFFFFFF;
    let spec = dc_font(&mut emu, dc).spec;
    // The host has no glyph for ' ' or 'X' (cached misses).
    emu.gdi.glyphs.insert((spec.clone(), ' '), None);
    emu.gdi.glyphs.insert((spec, 'X'), None);
    let chars: Vec<char> = "a X".chars().collect();
    let w = text_out(&mut emu, dc, 0, 0, &Run { chars: &chars, dx: None, underline_at: None }, 0, None, None);
    assert_eq!(w, 8 + 8 + 8, "missing glyphs advance by the average width");
    assert_eq!(screen_px(&mut emu, 4, 8), 0xFFFF);
    assert!((8..16).all(|x| (0..16).all(|y| screen_px(&mut emu, x, y) == 0)), "no box for a blank");
    assert_eq!(screen_px(&mut emu, 17, 8), 0xFFFF, "box outline for a missing printable glyph");
}

#[test]
fn bitmap_kept_alive_by_a_saved_state_and_freed_after_restore() {
    let (mut emu, _) = emu();
    let (dc, dc2) = (create_memory_dc(&mut emu), create_memory_dc(&mut emu));
    let (bm, bm2) = (ddb(&mut emu, 2, 2, PixFmt::rgb565()), ddb(&mut emu, 2, 2, PixFmt::rgb565()));
    select_object(&mut emu, dc, bm);
    assert_eq!(save_dc(&mut emu, dc), 1);
    select_object(&mut emu, dc, bm2);
    assert!(delete_object(&mut emu, bm), "deferred: the saved state still selects it");
    assert!(emu.gdi.bitmap(bm).is_some());
    assert_eq!(select_object(&mut emu, dc2, bm), 0, "a deleted bitmap cannot be selected");
    assert!(restore_dc(&mut emu, dc, -1));
    gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 2, 2), 0x0000FF);
    assert_eq!(with_bitmap(&mut emu, bm, |s: &mut Surf| s.get(1, 1)), Some(0xF800));
    // bm2 is no longer selected anywhere after the restore.
    assert_ne!(select_object(&mut emu, dc2, bm2), 0);
    let one = emu.gdi.default_bitmap;
    let def = select_object(&mut emu, dc, one);
    assert_eq!(def, bm);
    assert!(!emu.gdi.objs.contains_key(&bm), "freed once nothing selects it");
}

#[test]
fn region_and_clip_apis() {
    let (mut emu, _) = emu();
    let r1 = emu.gdi.alloc(GdiObj::Region(Region::from_rect(Rect::new(0, 0, 10, 10))));
    let r2 = emu.gdi.alloc(GdiObj::Region(Region::from_rect(Rect::new(5, 0, 10, 10))));
    // Destination aliasing a source.
    assert_eq!(call(&mut emu, "CombineRgn", [r1, r1, r2, RGN_DIFF]), SIMPLEREGION);
    assert_eq!(emu.gdi.region(r1).unwrap().rects, vec![Rect::new(0, 0, 5, 10)]);
    assert_eq!(call(&mut emu, "CombineRgn", [r1, r1, 0, RGN_COPY]), SIMPLEREGION, "RGN_COPY ignores src2");
    assert_eq!(call(&mut emu, "CombineRgn", [r1, r1, 0x1234, RGN_OR]), ERROR);
    assert_eq!(call(&mut emu, "OffsetRgn", [r2, -5i32 as u32, 1, 0]), SIMPLEREGION);
    assert_eq!(emu.gdi.region(r2).unwrap().rects, vec![Rect::new(0, 1, 5, 11)]);

    let dc = gdi::create_screen_dc(&mut emu, 1, Point { x: 100, y: 100 }, Rect::new(100, 100, 200, 200));
    let out = emu.gdi.alloc(GdiObj::Region(Region::empty()));
    assert_eq!(call(&mut emu, "GetClipRgn", [dc, out, 0, 0]), 0, "no clip region yet");
    assert_eq!(call(&mut emu, "SelectClipRgn", [dc, r1, 0, 0]), SIMPLEREGION);
    // The DC keeps a copy: changing the region afterwards does not move the clip.
    call(&mut emu, "OffsetRgn", [r1, 50, 50, 0]);
    assert_eq!(call(&mut emu, "GetClipRgn", [dc, out, 0, 0]), 1);
    assert_eq!(emu.gdi.region(out).unwrap().rects, vec![Rect::new(0, 0, 5, 10)]);
    gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 20, 20), 0xFFFFFF);
    assert_eq!((screen_px(&mut emu, 104, 109), screen_px(&mut emu, 105, 105)), (0xFFFF, 0));
    // SelectObject with a region selects a copy as the clip region and returns its complexity.
    assert_eq!(call(&mut emu, "SelectObject", [dc, r2, 0, 0]), SIMPLEREGION);
    assert_eq!(call(&mut emu, "SelectClipRgn", [dc, 0, 0, 0]), SIMPLEREGION);
    assert_eq!(call(&mut emu, "GetClipRgn", [dc, out, 0, 0]), 0);
}

#[test]
fn dc_state_apis() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    assert_eq!(call(&mut emu, "SetBkColor", [dc, 0x123456, 0, 0]), 0xFFFFFF);
    assert_eq!(call(&mut emu, "GetBkColor", [dc, 0, 0, 0]), 0x123456);
    assert_eq!(call(&mut emu, "SetTextColor", [dc, 0x00FF00, 0, 0]), 0);
    assert_eq!(call(&mut emu, "GetTextColor", [dc, 0, 0, 0]), 0x00FF00);
    assert_eq!(call(&mut emu, "SetBkMode", [dc, TRANSPARENT, 0, 0]), OPAQUE);
    assert_eq!(call(&mut emu, "SetROP2", [dc, R2_XORPEN, 0, 0]), R2_COPYPEN);
    assert_eq!(call(&mut emu, "GetBkColor", [0xDEAD, 0, 0, 0]), CLR_INVALID);
    // XOR lines through the API: drawing twice restores the screen.
    let pen = call(&mut emu, "CreatePen", [PS_SOLID, 1, 0x0000FF, 0]);
    assert_ne!(call(&mut emu, "SelectObject", [dc, pen, 0, 0]), 0);
    for _ in 0..2 {
        assert_eq!(call(&mut emu, "MoveToEx", [dc, 2, 2, 0]), 1);
        assert_eq!(call(&mut emu, "LineTo", [dc, 9, 2, 0]), 1);
    }
    assert_eq!(screen_px(&mut emu, 5, 2), 0);
    call(&mut emu, "SetROP2", [dc, R2_COPYPEN, 0, 0]);
    call(&mut emu, "MoveToEx", [dc, 2, 2, 0]);
    call(&mut emu, "LineTo", [dc, 9, 2, 0]);
    assert_eq!(call(&mut emu, "GetPixel", [dc, 8, 2, 0]), 0x0000FF);
    assert_eq!(call(&mut emu, "GetPixel", [dc, 9, 2, 0]), 0, "LineTo excludes its end point");
    assert_eq!(call(&mut emu, "GetPixel", [dc, 9999, 2, 0]), CLR_INVALID);
    // Stock objects: DeleteObject is harmless; GetSysColorBrush accepts the CE index flag.
    let white = call(&mut emu, "GetStockObject", [WHITE_BRUSH, 0, 0, 0]);
    assert_eq!(call(&mut emu, "DeleteObject", [white, 0, 0, 0]), 1);
    assert!(emu.gdi.brush(white).is_some());
    let b1 = call(&mut emu, "GetSysColorBrush", [COLOR_BTNFACE, 0, 0, 0]);
    assert_eq!(call(&mut emu, "GetSysColorBrush", [COLOR_BTNFACE | SYS_COLOR_INDEX_FLAG, 0, 0, 0]), b1);
    assert_eq!(call(&mut emu, "GetSysColor", [COLOR_WINDOW, 0, 0, 0]), 0xFFFFFF);
    // SaveDC / RestoreDC through the API, including a relative index.
    assert_eq!(call(&mut emu, "SaveDC", [dc, 0, 0, 0]), 1);
    call(&mut emu, "SetBkColor", [dc, 0x000001, 0, 0]);
    assert_eq!(call(&mut emu, "SaveDC", [dc, 0, 0, 0]), 2);
    call(&mut emu, "SetBkColor", [dc, 0x000002, 0, 0]);
    assert_eq!(call(&mut emu, "RestoreDC", [dc, -2i32 as u32, 0, 0]), 1);
    assert_eq!(call(&mut emu, "GetBkColor", [dc, 0, 0, 0]), 0x123456);
    assert_eq!(call(&mut emu, "RestoreDC", [dc, -1i32 as u32, 0, 0]), 0, "nothing left to restore");
    // A memory DC starts with a 1x1 monochrome bitmap: compatible bitmaps of it are monochrome.
    let mem = call(&mut emu, "CreateCompatibleDC", [dc, 0, 0, 0]);
    let mono = call(&mut emu, "CreateCompatibleBitmap", [mem, 8, 8, 0]);
    assert_eq!(emu.gdi.bitmap(mono).unwrap().desc.fmt.bpp, 1);
    let col = call(&mut emu, "CreateCompatibleBitmap", [dc, 8, 8, 0]);
    assert_eq!(emu.gdi.bitmap(col).unwrap().desc.fmt, PixFmt::rgb565());
    assert_eq!(call(&mut emu, "SelectObject", [dc, col, 0, 0]), 0, "bitmaps go into memory DCs only");
    assert_eq!(call(&mut emu, "DeleteDC", [mem, 0, 0, 0]), 1);
}
