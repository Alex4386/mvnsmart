//! Fonts (LOGFONT -> host FontSpec), the glyph cache, text measurement and ExtTextOut-style rendering.

use super::constants::*;
use super::ctx::{draw, target, Target};
use super::objects::LogFont;
use super::raster::{draw_alpha, fill_rect, in_clip, Pat};
use crate::emu::Emu;
use crate::gwes::Rect;
use crate::platform::{FontMetrics, FontSpec, Glyph};
use std::rc::Rc;

/// Maps a CE face name to the face string the host understands. The host does the actual font fallback.
pub fn map_face(face: &str) -> String {
    let f = face.trim();
    let lower = f.to_lowercase();
    match lower.as_str() {
        "" | "system" | "ms sans serif" | "ms shell dlg" | "tahoma" => "Tahoma".into(),
        "굴림" | "gulim" | "굴림체" | "gulimche" => "Gulim".into(),
        "돋움" | "dotum" | "돋움체" | "dotumche" => "Dotum".into(),
        "바탕" | "batang" | "바탕체" | "batangche" => "Batang".into(),
        "궁서" | "gungsuh" => "Gungsuh".into(),
        "courier" | "courier new" => "Courier New".into(),
        _ => f.to_string(),
    }
}

/// A resolved font: host spec, metrics and the LOGFONT extras GDI draws itself.
#[derive(Clone, Debug, PartialEq)]
pub struct FontInfo {
    pub spec: FontSpec,
    pub m: FontMetrics,
    pub underline: bool,
    pub strikeout: bool,
    pub lf: LogFont,
}

impl FontInfo {
    pub fn height(&self) -> i32 {
        self.m.ascent + self.m.descent
    }
}

pub fn metrics(emu: &mut Emu, spec: &FontSpec) -> FontMetrics {
    if let Some(m) = emu.gdi.metrics.get(spec) {
        return *m;
    }
    let mut m = emu.plat.font_metrics(spec);
    if m.ascent + m.descent <= 0 {
        m.ascent = spec.height * 4 / 5;
        m.descent = spec.height - m.ascent;
    }
    if m.avg_char_width <= 0 {
        m.avg_char_width = (spec.height / 2).max(1);
    }
    if m.max_char_width < m.avg_char_width {
        m.max_char_width = m.avg_char_width;
    }
    emu.gdi.metrics.insert(spec.clone(), m);
    m
}

/// LOGFONT -> FontInfo. lfHeight < 0 is the character height (cell minus internal leading), > 0 the cell height.
pub fn resolve_font(emu: &mut Emu, lf: &LogFont) -> FontInfo {
    let face = map_face(&lf.face);
    let weight = if lf.weight == 0 { FW_NORMAL } else { lf.weight };
    let italic = lf.italic != 0;
    let mk = |h: i32| FontSpec { face: face.clone(), height: h.max(1), weight, italic };
    let spec = if lf.height == 0 {
        mk(DEFAULT_FONT_HEIGHT)
    } else if lf.height > 0 {
        mk(lf.height)
    } else {
        // Character height = cell - internal leading. Estimate the cell proportionally, then pick the neighbouring
        // cell height whose character height is closest to |lfHeight| (host leading is rounded per size).
        let ch = lf.height.saturating_neg();
        let probe = metrics(emu, &mk(ch));
        let cell = probe.ascent + probe.descent;
        let char_h = cell - probe.internal_leading;
        if probe.internal_leading > 0 && char_h > 0 {
            let est = ((ch as i64 * cell as i64 + char_h as i64 / 2) / char_h as i64) as i32;
            let mut best = (i32::MAX, est);
            for h in (est - FONT_SIZE_SEARCH).max(ch)..=est + FONT_SIZE_SEARCH {
                let m = metrics(emu, &mk(h));
                let err = (m.ascent + m.descent - m.internal_leading - ch).abs();
                if err < best.0 {
                    best = (err, h);
                }
            }
            mk(best.1)
        } else {
            mk(ch)
        }
    };
    let m = metrics(emu, &spec);
    FontInfo { spec, m, underline: lf.underline != 0, strikeout: lf.strikeout != 0, lf: lf.clone() }
}

/// The DC's selected font, resolved.
pub fn dc_font(emu: &mut Emu, hdc: u32) -> FontInfo {
    let lf = emu
        .gdi
        .dc(hdc)
        .and_then(|d| emu.gdi.font(d.st.font))
        .or_else(|| emu.gdi.font(emu.gdi.stock[SYSTEM_FONT as usize]))
        .cloned()
        .unwrap_or_default();
    resolve_font(emu, &lf)
}

pub fn glyph(emu: &mut Emu, spec: &FontSpec, ch: char) -> Option<Rc<Glyph>> {
    let key = (spec.clone(), ch);
    if let Some(g) = emu.gdi.glyphs.get(&key) {
        return g.clone();
    }
    let g = emu.plat.font_glyph(spec, ch).filter(|g| g.alpha.len() >= (g.width * g.height) as usize).map(Rc::new);
    emu.gdi.glyphs.insert(key, g.clone());
    g
}

/// Advance of each character.
pub fn advances(emu: &mut Emu, f: &FontInfo, text: &[char]) -> Vec<i32> {
    text.iter()
        .map(|&c| match c {
            '\0' => 0,
            _ => glyph(emu, &f.spec, c).map_or(f.m.avg_char_width, |g| g.advance),
        })
        .collect()
}

#[cfg(test)]
pub fn text_width(emu: &mut Emu, f: &FontInfo, text: &[char]) -> i32 {
    advances(emu, f, text).iter().sum()
}

/// One text run to draw: characters with their x offsets.
pub struct Run<'a> {
    pub chars: &'a [char],
    /// Per-character advance (lpDx); None = font advances.
    pub dx: Option<&'a [i32]>,
    /// Index of a character to underline ('&' prefix), if any.
    pub underline_at: Option<usize>,
}

/// ExtTextOut core. (x, y) is the reference point (logical) interpreted with `align` (TA_*).
/// `opaque_rect`/`clip_rect` are logical. Returns the advance width drawn.
#[allow(clippy::too_many_arguments)]
pub fn text_out(emu: &mut Emu, hdc: u32, x: i32, y: i32, run: &Run, align: u32, opaque_rect: Option<Rect>, clip_rect: Option<Rect>) -> i32 {
    let Some(t) = target(emu, hdc) else { return 0 };
    let f = dc_font(emu, hdc);
    let adv: Vec<i32> = match run.dx {
        Some(d) => (0..run.chars.len()).map(|i| d.get(i).copied().unwrap_or(0)).collect(),
        None => advances(emu, &f, run.chars),
    };
    let width: i32 = adv.iter().sum();
    let height = f.height();
    let left = match align & TA_HALIGN_MASK {
        TA_CENTER => x - width / 2,
        TA_RIGHT => x - width,
        _ => x,
    };
    let top = match align & TA_VALIGN_MASK {
        TA_BASELINE => y - f.m.ascent,
        TA_BOTTOM => y - height,
        _ => y,
    };
    // Blanks and control characters without a host glyph leave their advance empty instead of drawing a box.
    let blank = Rc::new(Glyph::default());
    let glyphs: Vec<Option<Rc<Glyph>>> = run
        .chars
        .iter()
        .map(|&c| glyph(emu, &f.spec, c).or_else(|| (c.is_whitespace() || c.is_control()).then(|| blank.clone())))
        .collect();
    render(emu, &t, &f, left, top, &adv, &glyphs, run.underline_at, opaque_rect, clip_rect);
    width
}

#[allow(clippy::too_many_arguments)]
fn render(
    emu: &mut Emu,
    t: &Target,
    f: &FontInfo,
    left: i32,
    top: i32,
    adv: &[i32],
    glyphs: &[Option<Rc<Glyph>>],
    underline_at: Option<usize>,
    opaque_rect: Option<Rect>,
    clip_rect: Option<Rect>,
) {
    let width: i32 = adv.iter().sum();
    let height = f.height();
    let mut t2 = Target { clip: t.clip.clone(), fmt: t.fmt.clone(), ..*t };
    if let Some(c) = clip_rect {
        let c = t.rect(&c);
        t2.clip = t.clip.iter().map(|r| r.intersect(&c)).filter(|r| !r.is_empty()).collect();
    }
    let bk = Pat::Solid(t.native(t.bk_color));
    if let Some(o) = opaque_rect {
        let o = t.rect(&o);
        let clip = if clip_rect.is_some() { &t2 } else { t };
        draw(emu, clip, o, |s, cl| fill_rect(s, cl, &o, &bk, 0xF0));
    }
    let (sx, sy) = (left + t.off.x, top + t.off.y);
    let cell = Rect::new(sx, sy, sx + width, sy + height);
    let color = t.text_color;
    let ul_y = sy + f.m.ascent + 1;
    let st_y = sy + f.m.ascent - f.m.ascent / 3;
    let box_h = f.m.ascent - f.m.internal_leading;
    let opaque_bk = t.bk_mode == OPAQUE;
    let (underline, strike) = (f.underline, f.strikeout);
    let native_fg = t.native(color);
    // Dirty area: the cell, the underline and any glyph ink outside the cell (italics, tall glyphs).
    let mut bounds = cell.union(&Rect::new(sx, sy, sx + width, ul_y + 1));
    let mut gx = sx;
    for (g, a) in glyphs.iter().zip(adv) {
        if let Some(g) = g {
            let gr = Rect::new(gx + g.left, sy + g.top, gx + g.left + g.width as i32, sy + g.top + g.height as i32);
            bounds = bounds.union(&gr);
        }
        gx += a;
    }
    draw(emu, &t2, bounds, |s, clip| {
        if opaque_bk {
            fill_rect(s, clip, &cell, &bk, 0xF0);
        }
        let mut pen_x = sx;
        for (i, g) in glyphs.iter().enumerate() {
            match g {
                Some(g) => draw_alpha(s, clip, pen_x + g.left, sy + g.top, g.width as i32, g.height as i32, &g.alpha, color),
                None if adv[i] > 2 => {
                    // Missing glyph: an outlined box.
                    let r = Rect::new(pen_x + 1, sy + f.m.internal_leading, pen_x + adv[i] - 1, sy + f.m.internal_leading + box_h.max(2));
                    for xx in r.left..r.right {
                        for yy in [r.top, r.bottom - 1] {
                            if in_clip(clip, xx, yy) {
                                s.set(xx, yy, native_fg);
                            }
                        }
                    }
                    for yy in r.top..r.bottom {
                        for xx in [r.left, r.right - 1] {
                            if in_clip(clip, xx, yy) {
                                s.set(xx, yy, native_fg);
                            }
                        }
                    }
                }
                None => {}
            }
            if underline_at == Some(i) {
                fill_rect(s, clip, &Rect::new(pen_x, ul_y, pen_x + adv[i], ul_y + 1), &Pat::Solid(native_fg), 0xF0);
            }
            pen_x += adv[i];
        }
        if underline {
            fill_rect(s, clip, &Rect::new(sx, ul_y, sx + width, ul_y + 1), &Pat::Solid(native_fg), 0xF0);
        }
        if strike {
            fill_rect(s, clip, &Rect::new(sx, st_y, sx + width, st_y + 1), &Pat::Solid(native_fg), 0xF0);
        }
    });
}
