//! DLGTEMPLATE / DLGTEMPLATEEX parsing. Pure; unit-tested.
//!
//! Layout (winuser.h): DLGTEMPLATE {style, dwExtendedStyle, cdit, x, y, cx, cy} then menu, class (sz_Or_Ord) and
//! title; with DS_SETFONT a point size and face name. Items start on DWORD boundaries: DLGITEMTEMPLATE {style,
//! dwExtendedStyle, x, y, cx, cy, id(WORD)} then class and title (sz_Or_Ord) and a WORD count of creation data.
//! DLGTEMPLATEEX (dlgVer 1, signature 0xFFFF) adds helpID and, in the font block, weight, italic and charset;
//! its items carry helpID first and a DWORD id.

use crate::gwes::user::constants::DS_SETFONT;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SzOrOrd {
    None,
    Ord(u16),
    Str(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlgFont {
    pub point: u16,
    pub weight: u16,
    pub italic: bool,
    pub charset: u8,
    pub face: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlgItem {
    pub help_id: u32,
    pub ex_style: u32,
    pub style: u32,
    pub x: i16,
    pub y: i16,
    pub cx: i16,
    pub cy: i16,
    pub id: u32,
    pub class: SzOrOrd,
    pub title: SzOrOrd,
    /// Byte offsets (from the template start) of the title and class strings, if they are strings.
    pub title_off: Option<usize>,
    pub class_off: Option<usize>,
    /// Offset of the creation-data size word, if there is creation data.
    pub data_off: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DlgTemplate {
    pub extended: bool,
    pub help_id: u32,
    pub style: u32,
    pub ex_style: u32,
    pub x: i16,
    pub y: i16,
    pub cx: i16,
    pub cy: i16,
    pub menu: SzOrOrd,
    pub class: SzOrOrd,
    pub title: String,
    pub title_off: usize,
    pub class_off: Option<usize>,
    pub font: Option<DlgFont>,
    pub items: Vec<DlgItem>,
}

struct Reader<'a> {
    d: &'a [u8],
    p: usize,
}

impl Reader<'_> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.d.get(self.p)?;
        self.p += 1;
        Some(v)
    }
    fn u16(&mut self) -> Option<u16> {
        let b = self.d.get(self.p..self.p + 2)?;
        self.p += 2;
        Some(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        let b = self.d.get(self.p..self.p + 4)?;
        self.p += 4;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i16(&mut self) -> Option<i16> {
        self.u16().map(|v| v as i16)
    }
    fn sz(&mut self) -> Option<String> {
        let mut units = Vec::new();
        loop {
            let u = self.u16()?;
            if u == 0 {
                break;
            }
            units.push(u);
        }
        Some(String::from_utf16_lossy(&units))
    }
    /// sz_Or_Ord; also returns the string's offset.
    fn sz_or_ord(&mut self) -> Option<(SzOrOrd, Option<usize>)> {
        let at = self.p;
        match self.u16()? {
            0 => Some((SzOrOrd::None, None)),
            0xFFFF => Some((SzOrOrd::Ord(self.u16()?), None)),
            _ => {
                self.p = at;
                Some((SzOrOrd::Str(self.sz()?), Some(at)))
            }
        }
    }
    fn align4(&mut self) {
        self.p = (self.p + 3) & !3;
    }
}

pub fn parse(d: &[u8]) -> Option<DlgTemplate> {
    let mut r = Reader { d, p: 0 };
    let extended = d.len() >= 4 && u16::from_le_bytes([d[0], d[1]]) == 1 && u16::from_le_bytes([d[2], d[3]]) == 0xFFFF;
    let (help_id, ex_style, style) = if extended {
        r.p = 4;
        let h = r.u32()?;
        let ex = r.u32()?;
        (h, ex, r.u32()?)
    } else {
        let s = r.u32()?;
        (0, r.u32()?, s)
    };
    let count = r.u16()?;
    let (x, y, cx, cy) = (r.i16()?, r.i16()?, r.i16()?, r.i16()?);
    let (menu, _) = r.sz_or_ord()?;
    let (class, class_off) = r.sz_or_ord()?;
    let title_off = r.p;
    let title = r.sz()?;
    let font = if style & DS_SETFONT != 0 {
        let point = r.u16()?;
        let (weight, italic, charset) = if extended { (r.u16()?, r.u8()? != 0, r.u8()?) } else { (0, false, 0) };
        Some(DlgFont { point, weight, italic, charset, face: r.sz()? })
    } else {
        None
    };
    let mut items = Vec::with_capacity(count as usize);
    for _ in 0..count {
        r.align4();
        let (help_id, ex_style, style) = if extended {
            let h = r.u32()?;
            let ex = r.u32()?;
            (h, ex, r.u32()?)
        } else {
            let s = r.u32()?;
            (0, r.u32()?, s)
        };
        let (x, y, cx, cy) = (r.i16()?, r.i16()?, r.i16()?, r.i16()?);
        let id = if extended { r.u32()? } else { r.u16()? as u32 };
        let (class, class_off) = r.sz_or_ord()?;
        let (title, title_off) = r.sz_or_ord()?;
        let data_at = r.p;
        let n = r.u16()? as usize;
        let data_off = if n > 0 { Some(data_at) } else { None };
        // WORD cbData followed by cbData bytes of creation data.
        r.p += n;
        items.push(DlgItem { help_id, ex_style, style, x, y, cx, cy, id, class, title, title_off, class_off, data_off });
    }
    Some(DlgTemplate { extended, help_id, style, ex_style, x, y, cx, cy, menu, class, title, title_off, class_off, font, items })
}

/// Test helper and documentation of the layout: builds a DLGTEMPLATE (not EX).
#[cfg(test)]
pub fn build(style: u32, rect: (i16, i16, i16, i16), title: &str, font: Option<(u16, &str)>, items: &[(u32, (i16, i16, i16, i16), u16, u16, &str)]) -> Vec<u8> {
    let mut v: Vec<u8> = Vec::new();
    let w16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
    let wsz = |v: &mut Vec<u8>, s: &str| {
        for u in s.encode_utf16() {
            v.extend_from_slice(&u.to_le_bytes());
        }
        v.extend_from_slice(&[0, 0]);
    };
    let style = if font.is_some() { style | DS_SETFONT } else { style };
    v.extend_from_slice(&style.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    w16(&mut v, items.len() as u16);
    for c in [rect.0, rect.1, rect.2, rect.3] {
        w16(&mut v, c as u16);
    }
    w16(&mut v, 0);
    w16(&mut v, 0);
    wsz(&mut v, title);
    if let Some((pt, face)) = font {
        w16(&mut v, pt);
        wsz(&mut v, face);
    }
    for &(st, r, id, atom, text) in items {
        while v.len() % 4 != 0 {
            v.push(0);
        }
        v.extend_from_slice(&st.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        for c in [r.0, r.1, r.2, r.3] {
            w16(&mut v, c as u16);
        }
        w16(&mut v, id);
        w16(&mut v, 0xFFFF);
        w16(&mut v, atom);
        wsz(&mut v, text);
        w16(&mut v, 0);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_dlgtemplate_with_font_and_items() {
        let d = build(0x80C8_0000, (10, 20, 160, 90), "Settings", Some((9, "Tahoma")), &[
            (0x5001_0001, (100, 70, 50, 14), 1, 0x80, "OK"),
            (0x5081_0080, (7, 7, 80, 12), 1001, 0x81, ""),
        ]);
        let t = parse(&d).unwrap();
        assert!(!t.extended);
        assert_eq!(t.title, "Settings");
        assert_eq!((t.x, t.y, t.cx, t.cy), (10, 20, 160, 90));
        assert_eq!(t.font.as_ref().unwrap().face, "Tahoma");
        assert_eq!(t.font.as_ref().unwrap().point, 9);
        assert_eq!(t.items.len(), 2);
        assert_eq!(t.items[0].class, SzOrOrd::Ord(0x80));
        assert_eq!(t.items[0].title, SzOrOrd::Str("OK".into()));
        assert_eq!(t.items[0].id, 1);
        assert_eq!(t.items[1].id, 1001);
        assert_eq!(t.items[1].class, SzOrOrd::Ord(0x81));
        assert_eq!(t.items[1].title, SzOrOrd::None);
        assert_eq!(t.title_off, 18 + 4);
    }

    #[test]
    fn parses_dlgtemplateex() {
        let mut v: Vec<u8> = Vec::new();
        let w16 = |v: &mut Vec<u8>, x: u16| v.extend_from_slice(&x.to_le_bytes());
        let w32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
        w16(&mut v, 1);
        w16(&mut v, 0xFFFF);
        w32(&mut v, 7);
        w32(&mut v, 0);
        w32(&mut v, DS_SETFONT | 0x8000_0000);
        w16(&mut v, 1);
        for c in [0u16, 0, 100, 50] {
            w16(&mut v, c);
        }
        w16(&mut v, 0);
        for u in "MyClass".encode_utf16() {
            w16(&mut v, u);
        }
        w16(&mut v, 0);
        w16(&mut v, 0);
        w16(&mut v, 8);
        w16(&mut v, 700);
        v.push(1);
        v.push(129);
        for u in "Gulim".encode_utf16() {
            w16(&mut v, u);
        }
        w16(&mut v, 0);
        while v.len() % 4 != 0 {
            v.push(0);
        }
        w32(&mut v, 0);
        w32(&mut v, 0x200);
        w32(&mut v, 0x5000_0000);
        for c in [1u16, 2, 30, 10] {
            w16(&mut v, c);
        }
        w32(&mut v, 0x12345);
        for u in "Custom".encode_utf16() {
            w16(&mut v, u);
        }
        w16(&mut v, 0);
        w16(&mut v, 0xFFFF);
        w16(&mut v, 42);
        w16(&mut v, 2);
        v.extend_from_slice(&[9, 9]);
        let t = parse(&v).unwrap();
        assert!(t.extended);
        assert_eq!(t.help_id, 7);
        assert_eq!(t.class, SzOrOrd::Str("MyClass".into()));
        assert_eq!(t.title, "");
        let f = t.font.unwrap();
        assert_eq!((f.point, f.weight, f.italic, f.charset, f.face.as_str()), (8, 700, true, 129, "Gulim"));
        let it = &t.items[0];
        assert_eq!(it.id, 0x12345);
        assert_eq!(it.ex_style, 0x200);
        assert_eq!(it.class, SzOrOrd::Str("Custom".into()));
        assert_eq!(it.title, SzOrOrd::Ord(42));
        assert!(it.data_off.is_some());
    }

    #[test]
    fn truncated_template_fails() {
        let d = build(0, (0, 0, 10, 10), "T", None, &[(0, (0, 0, 1, 1), 5, 0x82, "x")]);
        assert!(parse(&d[..d.len() - 4]).is_none());
    }
}
