//! DrawText layout and text rendering with FakePlatform glyphs (solid boxes half the cell wide; the stock font has a
//! 16-pixel cell, so every character is 8 pixels wide).

use super::emu::{emu, screen_dc, screen_px};
use crate::gwes::gdi::api_text::{extent_ex, textmetric_bytes};
use crate::gwes::gdi::constants::*;
use crate::gwes::gdi::drawtext::{end_ellipsis, layout, strip_prefix, Line};
use crate::gwes::gdi::objects::{GdiObj, LogFont};
use crate::gwes::gdi::text::{dc_font, map_face, resolve_font, text_width};
use crate::gwes::gdi::{self as gdi, lifecycle};
use crate::gwes::Rect;

fn chars(s: &str) -> Vec<char> {
    s.chars().collect()
}

fn eight(c: &[char]) -> Vec<i32> {
    c.iter().map(|_| 8).collect()
}

fn text(l: &Line) -> String {
    l.chars.iter().collect()
}

#[test]
fn prefix_and_layout() {
    assert_eq!(strip_prefix(&chars("&File")), (chars("File"), Some(0)));
    assert_eq!(strip_prefix(&chars("a&&b&c")), (chars("a&bc"), Some(3)));
    let lines = layout(&chars("aa bb cc"), DT_WORDBREAK, 40, 64, &mut |c| eight(c));
    assert_eq!(lines.iter().map(text).collect::<Vec<_>>(), vec!["aa bb", "cc"]);
    let lines = layout(&chars("one\r\ntwo\nthree"), 0, 1000, 64, &mut |c| eight(c));
    assert_eq!(lines.len(), 3);
    let single = layout(&chars("a\nb"), DT_SINGLELINE, 1000, 64, &mut |c| eight(c));
    assert_eq!(single.len(), 1);
    let long = layout(&chars("abcdefghij"), DT_WORDBREAK, 40, 64, &mut |c| eight(c));
    assert_eq!(long.iter().map(text).collect::<Vec<_>>(), vec!["abcde", "fghij"]);
    let tabs = layout(&chars("a\tb"), DT_EXPANDTABS, 1000, 64, &mut |c| eight(c));
    assert_eq!(tabs[0].adv, vec![8, 56, 8]);
    let p = layout(&chars("&Open"), 0, 100, 64, &mut |c| eight(c));
    assert_eq!(p[0].underline_at, Some(0));
    let np = layout(&chars("&Open"), DT_NOPREFIX, 100, 64, &mut |c| eight(c));
    assert_eq!(text(&np[0]), "&Open");
}

#[test]
fn ellipsis_truncates_to_width() {
    let mut l = Line { chars: chars("abcdefgh"), adv: vec![8; 8], underline_at: None };
    end_ellipsis(&mut l, 40, &[8, 8, 8]);
    assert_eq!(text(&l), "ab...");
    assert_eq!(l.width(), 40);
}

#[test]
fn draw_text_calcrect_and_alignment() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    let mut r = Rect::new(10, 10, 200, 100);
    let h = gdi::draw_text(&mut emu, dc, "abc", &mut r, DT_CALCRECT | DT_SINGLELINE);
    assert_eq!(h, 16);
    assert_eq!(r, Rect::new(10, 10, 34, 26));
    let mut r = Rect::new(0, 0, 40, 100);
    let h = gdi::draw_text(&mut emu, dc, "aa bb cc", &mut r, DT_CALCRECT | DT_WORDBREAK);
    assert_eq!((h, r.right, r.bottom), (32, 40, 32));
    // Centred, vertically centred single line drawn in red on an opaque white background.
    {
        let st = &mut emu.gdi.dc_mut(dc).unwrap().st;
        st.text_color = 0x0000FF;
        st.bk_color = 0xFFFFFF;
    }
    let mut r = Rect::new(0, 0, 100, 40);
    let off = gdi::draw_text(&mut emu, dc, "ab", &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    assert_eq!(off, 12 + 16);
    assert_eq!(screen_px(&mut emu, 42, 12), 0xF800);
    assert_eq!(screen_px(&mut emu, 57, 27), 0xF800);
    assert_eq!(screen_px(&mut emu, 41, 12), 0);
    assert_eq!(screen_px(&mut emu, 58, 12), 0);
    // Right-aligned, clipped to the rectangle.
    let mut r = Rect::new(0, 50, 20, 66);
    gdi::draw_text(&mut emu, dc, "abcd", &mut r, DT_RIGHT | DT_SINGLELINE);
    assert_eq!(screen_px(&mut emu, 19, 55), 0xF800);
    assert_eq!(screen_px(&mut emu, 20, 55), 0);
}

#[test]
fn transparent_background_and_underline() {
    let (mut emu, _) = emu();
    let dc = screen_dc(&mut emu);
    gdi::fill_rect(&mut emu, dc, Rect::new(0, 0, 100, 40), 0x00FF00);
    let lf = LogFont { height: 20, underline: 1, face: "Tahoma".into(), ..Default::default() };
    let hf = emu.gdi.alloc(GdiObj::Font(lf));
    lifecycle::select_object(&mut emu, dc, hf);
    {
        let st = &mut emu.gdi.dc_mut(dc).unwrap().st;
        st.bk_mode = TRANSPARENT;
        st.text_color = 0xFF0000;
    }
    let f = dc_font(&mut emu, dc);
    assert_eq!((f.spec.height, f.m.ascent), (20, 16));
    assert_eq!(text_width(&mut emu, &f, &chars("ab")), 20);
    let mut r = Rect::new(0, 0, 100, 40);
    gdi::draw_text(&mut emu, dc, "ab", &mut r, DT_SINGLELINE | DT_NOCLIP);
    assert_eq!(screen_px(&mut emu, 5, 5), 0x001F);
    assert_eq!(screen_px(&mut emu, 25, 5), 0x07E0, "transparent mode keeps the background");
    assert_eq!(screen_px(&mut emu, 15, 21), 0x07E0);
}

#[test]
fn font_resolution_and_metrics() {
    let (mut emu, _) = emu();
    assert_eq!(map_face("굴림"), "Gulim");
    assert_eq!(map_face("DOTUM"), "Dotum");
    assert_eq!(map_face(""), "Tahoma");
    assert_eq!(map_face("Arial"), "Arial");
    let neg = resolve_font(&mut emu, &LogFont { height: -12, weight: FW_BOLD, ..Default::default() });
    assert_eq!((neg.spec.height, neg.spec.weight), (12, FW_BOLD));
    let dc = screen_dc(&mut emu);
    let f = dc_font(&mut emu, dc);
    let (ext, fit) = extent_ex(&mut emu, &f, &chars("abcd"), Some(20));
    assert_eq!((ext, fit), (vec![8, 16, 24, 32], 2));
    let tm = textmetric_bytes(&f, false);
    assert_eq!(tm.len() as u32, SIZEOF_TEXTMETRICW);
    assert_eq!(i32::from_le_bytes([tm[0], tm[1], tm[2], tm[3]]), 16);
    assert_eq!(textmetric_bytes(&f, true).len() as u32, SIZEOF_NEWTEXTMETRICW);
}
