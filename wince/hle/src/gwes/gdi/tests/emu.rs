use crate::emu::{Config, Emu};
use crate::gwes::gdi::blit::{stretch_blt, transparent_image, SRect};
use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::ctx::with_bitmap;
use crate::gwes::gdi::images::create_owned;
use crate::gwes::gdi::lifecycle::*;
use crate::gwes::gdi::objects::{Brush, BrushKind, GdiObj};
use crate::gwes::gdi::pixfmt::PixFmt;
use crate::gwes::gdi::region::Region;
use crate::gwes::gdi::surface::{Surf, SurfDesc};
use crate::gwes::gdi::{self as gdi};
use crate::gwes::{Point, Rect};
use crate::testing::fake_emu;

pub fn emu() -> (Emu, std::rc::Rc<std::cell::RefCell<crate::testing::FakeLog>>) {
    // A fixed screen (not the default) so the expectations below don't depend on Config::default().
    fake_emu(Config { screen_width: 480, screen_height: 272, ..Config::default() })
}

pub fn screen_px(emu: &mut Emu, x: i32, y: i32) -> u32 {
    let h = emu.gdi.screen;
    with_bitmap(emu, h, |s: &mut Surf| s.get(x, y)).unwrap()
}

pub fn screen_dc(emu: &mut Emu) -> u32 {
    gdi::create_screen_dc(emu, 1, Point::default(), Rect::new(0, 0, 480, 272))
}

fn bitmap(emu: &mut Emu, w: i32, h: i32, fmt: PixFmt) -> u32 {
    let stride = SurfDesc::ddb_stride(w, fmt.bpp);
    create_owned(emu, SurfDesc::new(w, h, fmt, stride, false), None)
}

#[test]
fn present_sends_dirty_frames_only() {
    let (mut emu, log) = emu();
    assert_eq!(gdi::screen_size(&emu), (480, 272));
    gdi::present(&mut emu);
    assert_eq!(log.borrow().presents, 1);
    gdi::present(&mut emu);
    assert_eq!(log.borrow().presents, 1);
    let dc = screen_dc(&mut emu);
    gdi::fill_rect(&mut emu, dc, Rect::new(10, 10, 20, 20), 0x0000FF);
    gdi::present(&mut emu);
    let l = log.borrow();
    assert_eq!(l.presents, 2);
    let o = (15 * 480 + 15) * 4;
    assert_eq!(&l.last_frame[o..o + 4], &[255, 0, 0, 255]);
    assert_eq!(&l.last_frame[0..4], &[0, 0, 0, 255]);
}

#[test]
fn screen_dc_origin_clip_and_viewport() {
    let (mut emu, _) = emu();
    let dc = gdi::create_screen_dc(&mut emu, 1, Point { x: 100, y: 50 }, Rect::new(100, 50, 110, 60));
    gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 50, 50), 0xFFFFFF);
    assert_eq!(screen_px(&mut emu, 100, 50), 0xFFFF);
    assert_eq!(screen_px(&mut emu, 109, 59), 0xFFFF);
    assert_eq!(screen_px(&mut emu, 110, 50), 0);
    gdi::update_screen_dc(&mut emu, dc, Point { x: 0, y: 0 }, Rect::new(0, 0, 480, 272));
    emu.gdi.dc_mut(dc).unwrap().st.vp_org = Point { x: 5, y: 5 };
    gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 1, 1), 0x00FF00);
    assert_eq!(screen_px(&mut emu, 5, 5), 0x07E0);
    gdi::delete_dc(&mut emu, dc);
    assert!(emu.gdi.dc(dc).is_none());
}

#[test]
fn clip_region_limits_drawing() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    let rgn = Region::from_rects(&[Rect::new(0, 0, 5, 5), Rect::new(10, 0, 15, 5)]);
    assert_eq!(select_clip(&mut emu, dc, Some(&rgn)), COMPLEXREGION);
    gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 20, 5), 0xFFFFFF);
    assert_eq!(screen_px(&mut emu, 2, 2), 0xFFFF);
    assert_eq!(screen_px(&mut emu, 7, 2), 0);
    assert_eq!(screen_px(&mut emu, 12, 2), 0xFFFF);
    select_clip(&mut emu, dc, None);
    gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 20, 5), 0xFFFFFF);
    assert_eq!(screen_px(&mut emu, 7, 2), 0xFFFF);
}

#[test]
fn memory_dc_blit_to_screen_565_and_mono() {
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    let mem = create_memory_dc(&mut emu);
    let bm = bitmap(&mut emu, 4, 4, PixFmt::rgb888(32));
    let def = select_object(&mut emu, mem, bm);
    assert_eq!(def, emu.gdi.default_bitmap);
    gdi::fill_rect(&mut emu, mem, Rect::new(0, 0, 4, 4), 0x0000FF);
    assert!(stretch_blt(&mut emu, scr, SRect { x: 20, y: 20, w: 8, h: 8 }, mem, SRect { x: 0, y: 0, w: 4, h: 4 }, SRCCOPY));
    assert_eq!(screen_px(&mut emu, 27, 27), 0xF800);
    assert_eq!(screen_px(&mut emu, 28, 28), 0);
    // A bitmap can be selected into one DC only.
    let mem2 = create_memory_dc(&mut emu);
    assert_eq!(select_object(&mut emu, mem2, bm), 0);
    // Mono DDB -> colour uses the destination's text (0) and background (1) colours.
    let mono = bitmap(&mut emu, 2, 1, PixFmt::mono());
    select_object(&mut emu, mem2, mono);
    with_bitmap(&mut emu, mono, |s: &mut Surf| s.set(1, 0, 1));
    {
        let st = &mut emu.gdi.dc_mut(scr).unwrap().st;
        st.text_color = 0x00FF00;
        st.bk_color = 0xFF0000;
    }
    stretch_blt(&mut emu, scr, SRect { x: 0, y: 0, w: 2, h: 1 }, mem2, SRect { x: 0, y: 0, w: 2, h: 1 }, SRCCOPY);
    assert_eq!((screen_px(&mut emu, 0, 0), screen_px(&mut emu, 1, 0)), (0x07E0, 0x001F));
    // Screen -> mono: pixels equal to the source DC's background colour become 1.
    emu.gdi.dc_mut(scr).unwrap().st.bk_color = 0x00FF00;
    stretch_blt(&mut emu, mem2, SRect { x: 0, y: 0, w: 2, h: 1 }, scr, SRect { x: 0, y: 0, w: 2, h: 1 }, SRCCOPY);
    assert_eq!(with_bitmap(&mut emu, mono, |s: &mut Surf| (s.get(0, 0), s.get(1, 0))), Some((1, 0)));
}

#[test]
fn transparent_image_keys_colour_from_bitmap_or_dc() {
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    gdi::fill_rect(&mut emu, scr, Rect::new(0, 0, 10, 10), 0x00FF00);
    let bm = bitmap(&mut emu, 2, 1, PixFmt::rgb565());
    with_bitmap(&mut emu, bm, |s: &mut Surf| {
        s.set(0, 0, 0xF81F); // magenta key
        s.set(1, 0, 0x001F); // blue
    });
    assert!(transparent_image(&mut emu, scr, SRect { x: 0, y: 0, w: 4, h: 2 }, bm, SRect { x: 0, y: 0, w: 2, h: 1 }, 0xFF00FF));
    assert_eq!(screen_px(&mut emu, 0, 0), 0x07E0);
    assert_eq!(screen_px(&mut emu, 1, 1), 0x07E0);
    assert_eq!(screen_px(&mut emu, 2, 0), 0x001F);
    assert_eq!(screen_px(&mut emu, 3, 1), 0x001F);
    let mem = create_memory_dc(&mut emu);
    select_object(&mut emu, mem, bm);
    assert!(transparent_image(&mut emu, scr, SRect { x: 5, y: 5, w: 2, h: 1 }, mem, SRect { x: 0, y: 0, w: 2, h: 1 }, 0xFF00FF));
    assert_eq!((screen_px(&mut emu, 5, 5), screen_px(&mut emu, 6, 5)), (0x07E0, 0x001F));
}

#[test]
fn transparent_image_with_a_huge_rectangle_fails_instead_of_aborting() {
    // Seen from a program drawing an off-screen marker: millions of pixels each way (w * h overflows i32).
    let (mut emu, _) = emu();
    let scr = screen_dc(&mut emu);
    gdi::fill_rect(&mut emu, scr, Rect::new(0, 0, 10, 10), 0x00FF00);
    let bm = bitmap(&mut emu, 2, 1, PixFmt::rgb565());
    let (w, h) = (8_399_016, 8_553_440);
    let dst = SRect { x: -4_199_278, y: -4_276_680, w, h };
    assert!(!transparent_image(&mut emu, scr, dst, bm, SRect { x: 0, y: 0, w, h }, 0xFF00FF));
    assert_eq!(screen_px(&mut emu, 0, 0), 0x07E0); // nothing drawn
    // Extreme origins and sizes do not overflow either.
    let edge = SRect { x: i32::MAX - 1, y: i32::MIN + 1, w: -i32::MAX, h: i32::MAX };
    assert!(!transparent_image(&mut emu, scr, edge, bm, edge, 0xFF00FF));
    // An ordinary call still works afterwards.
    assert!(transparent_image(&mut emu, scr, SRect { x: 0, y: 0, w: 2, h: 1 }, bm, SRect { x: 0, y: 0, w: 2, h: 1 }, 0xFF00FF));
}

#[test]
fn save_restore_and_deferred_delete() {
    let (mut emu, _) = emu();
    let dc = create_memory_dc(&mut emu);
    let br = emu.gdi.alloc(GdiObj::Brush(Brush { kind: BrushKind::Solid(0x0000FF), log: (BS_SOLID, 0x0000FF, 0) }));
    assert_eq!(save_dc(&mut emu, dc), 1);
    let old = select_object(&mut emu, dc, br);
    assert_eq!(old, emu.gdi.stock[WHITE_BRUSH as usize]);
    assert_eq!(save_dc(&mut emu, dc), 2);
    emu.gdi.dc_mut(dc).unwrap().st.text_color = 0x123456;
    assert!(delete_object(&mut emu, br));
    assert!(emu.gdi.brush(br).is_some(), "still selected: deletion deferred");
    assert!(restore_dc(&mut emu, dc, -1));
    assert_eq!(emu.gdi.dc(dc).unwrap().st.text_color, 0);
    assert!(restore_dc(&mut emu, dc, 1));
    assert_eq!(emu.gdi.dc(dc).unwrap().st.brush, old);
    assert!(!emu.gdi.objs.contains_key(&br), "freed once deselected");
    assert!(!restore_dc(&mut emu, dc, 1));
    // Stock objects survive DeleteObject.
    let white = emu.gdi.stock[WHITE_BRUSH as usize];
    assert!(delete_object(&mut emu, white));
    assert!(emu.gdi.brush(white).is_some());
    assert!(delete_dc(&mut emu, dc));
    assert!(!delete_dc(&mut emu, dc));
}

#[test]
fn fill_rect_brush_with_sys_colour_index_and_edges() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    assert!(gdi::fill_rect_brush(&mut emu, dc, Rect::new(0, 0, 4, 4), COLOR_WINDOW + 1));
    assert_eq!(screen_px(&mut emu, 1, 1), 0xFFFF);
    assert!(gdi::fill_rect_brush(&mut emu, dc, Rect::new(0, 0, 4, 4), (COLOR_HIGHLIGHT | SYS_COLOR_INDEX_FLAG) + 1));
    assert_eq!(screen_px(&mut emu, 1, 1), PixFmt::rgb565().from_rgb(gdi::sys_color(COLOR_HIGHLIGHT)));
    assert!(!gdi::fill_rect_brush(&mut emu, dc, Rect::new(0, 0, 4, 4), 0x7777));
    let brush = emu.gdi.sys_brushes[COLOR_BTNFACE as usize];
    assert!(gdi::fill_rect_brush(&mut emu, dc, Rect::new(10, 10, 30, 30), brush));
    gdi::draw_edge(&mut emu, dc, Rect::new(10, 10, 30, 30), BDR_RAISEDOUTER | BDR_RAISEDINNER, BF_LEFT | BF_TOP | BF_RIGHT | BF_BOTTOM);
    let c = |i: u32| PixFmt::rgb565().from_rgb(gdi::sys_color(i));
    let (light, dk, hi, sh) = (c(COLOR_3DLIGHT), c(COLOR_3DDKSHADOW), c(COLOR_BTNHIGHLIGHT), c(COLOR_BTNSHADOW));
    assert_eq!(screen_px(&mut emu, 15, 10), light);
    assert_eq!(screen_px(&mut emu, 15, 29), dk);
    assert_eq!(screen_px(&mut emu, 15, 11), hi);
    assert_eq!(screen_px(&mut emu, 28, 15), sh);
    let adj = crate::gwes::gdi::edge::draw_edge(&mut emu, dc, Rect::new(10, 10, 30, 30), BDR_SUNKENOUTER, BF_LEFT | BF_TOP | BF_RIGHT | BF_BOTTOM | BF_ADJUST);
    assert_eq!(adj, Rect::new(11, 11, 29, 29));
}

#[test]
fn set_region_rects_and_invalidate() {
    let (mut emu, log) = emu();
    let h = emu.gdi.alloc(GdiObj::Region(Region::empty()));
    assert!(gdi::set_region_rects(&mut emu, h, &[Rect::new(0, 0, 2, 2), Rect::new(1, 1, 3, 3)]));
    assert_eq!(emu.gdi.region(h).unwrap().complexity(), COMPLEXREGION);
    let white = emu.gdi.stock[0];
    assert!(!gdi::set_region_rects(&mut emu, white, &[]));
    gdi::present(&mut emu);
    gdi::invalidate_screen(&mut emu, Rect::new(0, 0, 1, 1));
    gdi::present(&mut emu);
    assert_eq!(log.borrow().presents, 2);
}
