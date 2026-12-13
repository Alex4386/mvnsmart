//! Text rasterisation for the runner's Platform: one TrueType font through fontdue (every face name maps to it),
//! or built-in box glyphs when no font is available. Bold and italic are synthesised.

use crate::constants::{DEFAULT_FONT, FONTS_DIR, FW_SEMIBOLD};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use wince_hle::platform::{FontMetrics, FontSpec, Glyph};

/// Horizontal shear of synthesised italics (pixels per pixel of height).
const ITALIC_SHEAR: f32 = 0.2;
/// Characters sampled for max_char_width.
const WIDE_SAMPLES: &[char] = &['W', 'M', '@', '\u{AC00}', '\u{D7A3}', '\u{4E00}'];

pub struct Fonts {
    font: Option<fontdue::Font>,
    pub source: String,
    glyphs: HashMap<(FontSpec, char), Option<Glyph>>,
    metrics: HashMap<FontSpec, FontMetrics>,
}

/// --font, else the default Korean font, else the first .ttf in the fonts directory.
pub fn find_font(explicit: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = explicit {
        return Some(p.to_path_buf());
    }
    let d = PathBuf::from(DEFAULT_FONT);
    if d.is_file() {
        return Some(d);
    }
    let mut ttfs: Vec<PathBuf> = std::fs::read_dir(FONTS_DIR)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("ttf")))
        .collect();
    ttfs.sort();
    ttfs.into_iter().next()
}

impl Fonts {
    pub fn load(explicit: Option<&Path>) -> Fonts {
        let mut f = Fonts::boxes();
        if let Some(path) = find_font(explicit) {
            match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| {
                fontdue::Font::from_bytes(b, fontdue::FontSettings::default()).map_err(|e| e.to_string())
            }) {
                Ok(font) => {
                    f.font = Some(font);
                    f.source = path.display().to_string();
                }
                Err(e) => eprintln!("[warn] fonts: cannot load {}: {e}; using box glyphs", path.display()),
            }
        }
        f
    }

    /// No font: every character is a hollow box.
    pub fn boxes() -> Fonts {
        Fonts { font: None, source: "built-in boxes".into(), glyphs: HashMap::new(), metrics: HashMap::new() }
    }

    /// (em size in px, ascent in px) for a cell height.
    fn scale(font: &fontdue::Font, height: i32) -> (f32, i32) {
        let h = height.max(1) as f32;
        match font.horizontal_line_metrics(1.0) {
            Some(lm) if lm.ascent - lm.descent > 0.0 => {
                let px = h / (lm.ascent - lm.descent);
                (px, (lm.ascent * px).round() as i32)
            }
            _ => (h, (h * 0.8).round() as i32),
        }
    }

    pub fn metrics(&mut self, spec: &FontSpec) -> FontMetrics {
        if let Some(m) = self.metrics.get(spec) {
            return *m;
        }
        let h = spec.height.max(1);
        let bold = (spec.weight >= FW_SEMIBOLD) as i32;
        let m = match &self.font {
            None => FontMetrics {
                ascent: h * 4 / 5,
                descent: h - h * 4 / 5,
                internal_leading: 0,
                avg_char_width: (h / 2).max(1) + bold,
                max_char_width: h.max(1) + bold,
            },
            Some(font) => {
                let (px, ascent) = Self::scale(font, h);
                let adv = |c: char| font.metrics(c, px).advance_width.round() as i32;
                let max = WIDE_SAMPLES
                    .iter()
                    .filter(|c| font.lookup_glyph_index(**c) != 0)
                    .map(|c| adv(*c))
                    .max()
                    .unwrap_or(h);
                FontMetrics {
                    ascent,
                    descent: h - ascent,
                    internal_leading: (h - px.round() as i32).max(0),
                    avg_char_width: adv('x').max(1) + bold,
                    max_char_width: max.max(1) + bold,
                }
            }
        };
        self.metrics.insert(spec.clone(), m);
        m
    }

    pub fn glyph(&mut self, spec: &FontSpec, ch: char) -> Option<Glyph> {
        let key = (spec.clone(), ch);
        if let Some(g) = self.glyphs.get(&key) {
            return g.clone();
        }
        let m = self.metrics(spec);
        let g = match &self.font {
            // Without a font, whitespace still advances the pen but draws nothing.
            None if ch.is_whitespace() => Some(Glyph { advance: m.avg_char_width, ..Glyph::default() }),
            None => Some(box_glyph(spec.height.max(1), m.ascent)),
            Some(font) if font.lookup_glyph_index(ch) == 0 && !ch.is_whitespace() => None,
            Some(font) => {
                let (px, ascent) = Self::scale(font, spec.height);
                let (fm, alpha) = font.rasterize(ch, px);
                let mut g = Glyph {
                    width: fm.width as u32,
                    height: fm.height as u32,
                    alpha,
                    left: fm.xmin,
                    top: ascent - (fm.ymin + fm.height as i32),
                    advance: fm.advance_width.round() as i32,
                };
                if spec.weight >= FW_SEMIBOLD {
                    embolden(&mut g);
                }
                if spec.italic {
                    italicize(&mut g);
                }
                Some(g)
            }
        };
        self.glyphs.insert(key, g.clone());
        g
    }
}

/// A hollow rectangle half the cell wide, from the ascent line to the baseline.
pub fn box_glyph(height: i32, ascent: i32) -> Glyph {
    let w = (height / 2).max(3) as u32;
    let h = (ascent * 3 / 4).max(3) as u32;
    let mut alpha = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                alpha[(y * w + x) as usize] = 255;
            }
        }
    }
    Glyph { width: w, height: h, alpha, left: 1, top: ascent - h as i32, advance: w as i32 + 2 }
}

/// Synthetic bold: smear one pixel to the right.
pub fn embolden(g: &mut Glyph) {
    if g.width == 0 || g.height == 0 {
        g.advance += 1;
        return;
    }
    let (w, h) = (g.width as usize, g.height as usize);
    let nw = w + 1;
    let mut out = vec![0u8; nw * h];
    for y in 0..h {
        for x in 0..nw {
            let a = if x < w { g.alpha[y * w + x] } else { 0 };
            let b = if x > 0 { g.alpha[y * w + x - 1] } else { 0 };
            out[y * nw + x] = a.max(b);
        }
    }
    g.alpha = out;
    g.width = nw as u32;
    g.advance += 1;
}

/// Synthetic italic: shear rows to the right in proportion to their height above the bitmap bottom.
pub fn italicize(g: &mut Glyph) {
    if g.width == 0 || g.height == 0 {
        return;
    }
    let (w, h) = (g.width as usize, g.height as usize);
    let shift = |y: usize| ((h - 1 - y) as f32 * ITALIC_SHEAR).round() as usize;
    let nw = w + shift(0);
    let mut out = vec![0u8; nw * h];
    for y in 0..h {
        let s = shift(y);
        out[y * nw + s..y * nw + s + w].copy_from_slice(&g.alpha[y * w..y * w + w]);
    }
    g.alpha = out;
    g.width = nw as u32;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(h: i32, weight: i32, italic: bool) -> FontSpec {
        FontSpec { face: "Tahoma".into(), height: h, weight, italic }
    }

    #[test]
    fn boxes_without_font() {
        let mut f = Fonts::boxes();
        let m = f.metrics(&spec(16, 400, false));
        assert_eq!(m.ascent + m.descent, 16);
        let g = f.glyph(&spec(16, 400, false), 'A').unwrap();
        assert_eq!(g.alpha.len(), (g.width * g.height) as usize);
        assert_eq!(g.alpha[0], 255);
        assert!(g.top >= 0);
        let sp = f.glyph(&spec(16, 400, false), ' ').unwrap();
        assert_eq!((sp.width, sp.height, sp.advance), (0, 0, m.avg_char_width), "a space is blank, not a box");
    }

    #[test]
    fn synth_styles() {
        let mut g = Glyph { width: 2, height: 3, alpha: vec![255, 0, 255, 0, 255, 0], left: 0, top: 0, advance: 3 };
        embolden(&mut g);
        assert_eq!((g.width, g.advance), (3, 4));
        assert_eq!(&g.alpha[0..3], &[255, 255, 0]);
        let mut tall = Glyph { width: 2, height: 10, alpha: vec![255; 20], left: 0, top: 0, advance: 3 };
        italicize(&mut tall);
        assert_eq!(tall.width, 4, "top row shifted by round(9 * 0.2)");
        assert_eq!(tall.alpha.len(), 40);
        assert_eq!(&tall.alpha[0..4], &[0, 0, 255, 255]);
        assert_eq!(&tall.alpha[36..40], &[255, 255, 0, 0]);
    }

    #[test]
    fn system_font_if_present() {
        let Some(path) = find_font(None) else { return };
        let mut f = Fonts::load(Some(&path));
        let s = spec(20, 400, false);
        let m = f.metrics(&s);
        assert_eq!(m.ascent + m.descent, 20);
        assert!(m.avg_char_width > 0 && m.max_char_width >= m.avg_char_width);
        let g = f.glyph(&s, 'H').unwrap();
        assert!(g.width > 0 && g.height > 0 && g.advance > 0);
        assert!(g.top >= 0 && g.top + g.height as i32 <= m.ascent + 1, "H sits on the baseline: {g:?} {m:?}");
        let sp = f.glyph(&s, ' ').unwrap();
        assert!(sp.advance > 0);
    }
}
