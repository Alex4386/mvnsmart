//! DrawTextW: prefix processing, tab expansion, word wrapping, ellipsis, alignment.

use super::constants::*;
use super::text::{advances, dc_font, text_out, FontInfo, Run};
use crate::emu::Emu;
use crate::gwes::Rect;

/// One laid-out line.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub chars: Vec<char>,
    pub adv: Vec<i32>,
    pub underline_at: Option<usize>,
}

impl Line {
    pub fn width(&self) -> i32 {
        self.adv.iter().sum()
    }
}

/// Removes '&' prefixes: returns the characters and the index of the underlined one ("&&" is a literal '&').
pub fn strip_prefix(chars: &[char]) -> (Vec<char>, Option<usize>) {
    let mut out = Vec::with_capacity(chars.len());
    let mut ul = None;
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '&' {
            if i + 1 < chars.len() {
                if chars[i + 1] != '&' {
                    ul = Some(out.len());
                }
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, ul)
}

/// Lays out `text` for DrawText. `measure` gives per-character advances; `tab` is the tab width in pixels.
pub fn layout(text: &[char], format: u32, width: i32, tab: i32, measure: &mut dyn FnMut(&[char]) -> Vec<i32>) -> Vec<Line> {
    let single = format & DT_SINGLELINE != 0;
    let wrap = format & DT_WORDBREAK != 0 && !single;
    let mut raw_lines: Vec<Vec<char>> = Vec::new();
    if single {
        raw_lines.push(text.iter().map(|&c| if c == '\r' || c == '\n' { ' ' } else { c }).collect());
    } else {
        let mut cur = Vec::new();
        let mut i = 0;
        while i < text.len() {
            match text[i] {
                '\r' => {
                    raw_lines.push(std::mem::take(&mut cur));
                    if text.get(i + 1) == Some(&'\n') {
                        i += 1;
                    }
                }
                '\n' => raw_lines.push(std::mem::take(&mut cur)),
                c => cur.push(c),
            }
            i += 1;
        }
        raw_lines.push(cur);
    }
    let mut out = Vec::new();
    for raw in raw_lines {
        let (chars, ul) = if format & DT_NOPREFIX != 0 { (raw, None) } else { strip_prefix(&raw) };
        let ul = if format & DT_HIDEPREFIX != 0 { None } else { ul };
        let mut adv = measure(&chars);
        // Tabs: expand to the next tab stop.
        if format & DT_EXPANDTABS != 0 && tab > 0 {
            let mut x = 0;
            for (i, c) in chars.iter().enumerate() {
                if *c == '\t' {
                    adv[i] = tab - (x % tab);
                }
                x += adv[i];
            }
        }
        if !wrap {
            out.push(Line { chars, adv, underline_at: ul });
            continue;
        }
        // Word wrap: break after the last space that fits; words longer than the line are broken.
        let mut start = 0;
        loop {
            let n = chars.len();
            let mut x = 0;
            let mut end = start;
            let mut last_space = None;
            while end < n {
                if x + adv[end] > width && end > start {
                    break;
                }
                if chars[end] == ' ' || chars[end] == '\t' {
                    last_space = Some(end);
                }
                x += adv[end];
                end += 1;
            }
            let (line_end, next) = if end >= n {
                (n, n)
            } else if chars[end] == ' ' || chars[end] == '\t' {
                // The line is full exactly at a word boundary.
                (end, end + 1)
            } else if let Some(sp) = last_space {
                (sp, sp + 1)
            } else {
                (end, end)
            };
            let mut le = line_end;
            while le > start && chars[le - 1] == ' ' {
                le -= 1;
            }
            let ul_here = ul.filter(|&u| u >= start && u < le).map(|u| u - start);
            out.push(Line { chars: chars[start..le].to_vec(), adv: adv[start..le].to_vec(), underline_at: ul_here });
            let mut nx = next;
            while nx < n && chars[nx] == ' ' {
                nx += 1;
            }
            if nx >= n {
                break;
            }
            start = nx;
        }
    }
    out
}

/// Shortens a line to `width` with "..." at the end.
pub fn end_ellipsis(line: &mut Line, width: i32, dots: &[i32]) {
    if line.width() <= width {
        return;
    }
    let dw: i32 = dots.iter().sum();
    let mut w = 0;
    let mut n = 0;
    while n < line.chars.len() && w + line.adv[n] + dw <= width {
        w += line.adv[n];
        n += 1;
    }
    line.chars.truncate(n);
    line.adv.truncate(n);
    line.chars.extend(['.', '.', '.']);
    line.adv.extend_from_slice(dots);
    if line.underline_at.is_some_and(|u| u >= n) {
        line.underline_at = None;
    }
}

/// DrawTextW. Returns the text height (or, with DT_VCENTER/DT_BOTTOM, the offset of its bottom from r.top).
pub fn draw_text(emu: &mut Emu, hdc: u32, text: &str, r: &mut Rect, format: u32) -> i32 {
    if emu.gdi.dc(hdc).is_none() {
        return 0;
    }
    let f: FontInfo = dc_font(emu, hdc);
    let chars: Vec<char> = text.chars().collect();
    // With DT_TABSTOP, bits 8..15 are the tab width in characters, not DT_NOCLIP/DT_CALCRECT/DT_NOPREFIX/... flags.
    let (format, tab_chars) =
        if format & DT_TABSTOP != 0 { (format & !DT_TABSTOP_BITS, ((format & DT_TABSTOP_BITS) >> 8) as i32) } else { (format, DT_DEFAULT_TABSTOP) };
    let tab = tab_chars * f.m.avg_char_width;
    let width = r.width();
    let mut lines = layout(&chars, format, width, tab, &mut |c: &[char]| advances(emu, &f, c));
    if format & DT_END_ELLIPSIS != 0 && format & DT_CALCRECT == 0 {
        // Every line that does not fit is shortened (lines are laid out independently).
        let dots = advances(emu, &f, &['.', '.', '.']);
        for l in &mut lines {
            end_ellipsis(l, width, &dots);
        }
    }
    // DT_EXTERNALLEADING would add tmExternalLeading, which is 0 for every font we report.
    let lh = f.height();
    let total = lh * lines.len() as i32;
    let single = format & DT_SINGLELINE != 0;
    let top = if single && format & DT_VCENTER != 0 {
        r.top + (r.height() - lh) / 2
    } else if single && format & DT_BOTTOM != 0 {
        r.bottom - lh
    } else {
        r.top
    };
    if format & DT_CALCRECT != 0 {
        // The width becomes that of the widest line (shrinks or grows), the bottom bounds the last line.
        let maxw = lines.iter().map(|l| l.width()).max().unwrap_or(0);
        r.right = r.left + maxw;
        r.bottom = r.top + total;
        return total;
    }
    let clip = (format & DT_NOCLIP == 0).then_some(*r);
    let mut y = top;
    for l in &lines {
        let w = l.width();
        let x = if format & DT_CENTER != 0 {
            r.left + (width - w) / 2
        } else if format & DT_RIGHT != 0 {
            r.right - w
        } else {
            r.left
        };
        // Tabs are drawn as blank advances.
        let shown: Vec<char> = l.chars.iter().map(|&c| if c == '\t' { ' ' } else { c }).collect();
        let run = Run { chars: &shown, dx: Some(&l.adv), underline_at: l.underline_at };
        text_out(emu, hdc, x, y, &run, 0, None, clip);
        y += lh;
    }
    if format & (DT_VCENTER | DT_BOTTOM) != 0 && single { top - r.top + lh } else { total }
}
