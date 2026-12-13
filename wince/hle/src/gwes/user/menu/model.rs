//! Menu objects and MENU / MENUEX resource parsing. Pure; unit-tested.

use crate::gwes::user::constants::*;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuItem {
    /// MFT_* bits (string, separator, owner-draw, breaks, radio check).
    pub ftype: u32,
    /// MFS_* bits (grayed/disabled, checked, highlighted, default).
    pub state: u32,
    pub id: u32,
    pub submenu: u32,
    pub text: String,
    pub data: u32,
    pub bmp_checked: u32,
    pub bmp_unchecked: u32,
}

impl MenuItem {
    pub fn is_separator(&self) -> bool {
        self.ftype & MFT_SEPARATOR != 0
    }
    pub fn enabled(&self) -> bool {
        self.state & (MF_GRAYED | MF_DISABLED) == 0
    }
}

#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub items: Vec<MenuItem>,
    /// Created by CreatePopupMenu / as a submenu (vs. a menu bar).
    #[allow(dead_code)]
    pub popup: bool,
}

const HMENU_BASE: u32 = 0x0004_0000;

#[derive(Default)]
pub struct MenuTable {
    pub menus: HashMap<u32, Menu>,
    pub next: u32,
}

impl MenuTable {
    pub fn create(&mut self, popup: bool) -> u32 {
        if self.next == 0 {
            self.next = HMENU_BASE;
        }
        self.next += 4;
        self.menus.insert(self.next, Menu { items: Vec::new(), popup });
        self.next
    }
    pub fn get(&self, h: u32) -> Option<&Menu> {
        self.menus.get(&h)
    }
    pub fn get_mut(&mut self, h: u32) -> Option<&mut Menu> {
        self.menus.get_mut(&h)
    }
    /// DestroyMenu: the menu and its submenus.
    pub fn destroy(&mut self, h: u32) -> bool {
        let Some(m) = self.menus.remove(&h) else { return false };
        for it in m.items {
            if it.submenu != 0 {
                self.destroy(it.submenu);
            }
        }
        true
    }
    /// Locates an item by position or by command id (searching submenus too). Returns (menu, index).
    pub fn find(&self, h: u32, item: u32, by_pos: bool) -> Option<(u32, usize)> {
        let m = self.menus.get(&h)?;
        if by_pos {
            return ((item as usize) < m.items.len()).then_some((h, item as usize));
        }
        for (i, it) in m.items.iter().enumerate() {
            if it.submenu == 0 && it.id == item {
                return Some((h, i));
            }
        }
        for it in &m.items {
            if it.submenu != 0 {
                if let Some(r) = self.find(it.submenu, item, false) {
                    return Some(r);
                }
            }
        }
        // A popup item can also be addressed by its submenu handle as the id.
        m.items.iter().position(|it| it.submenu != 0 && it.submenu == item).map(|i| (h, i))
    }
    /// Builds menus from a MENU or MENUEX resource. Returns the top-level menu handle.
    pub fn load(&mut self, data: &[u8]) -> Option<u32> {
        let items = parse(data)?;
        Some(self.build(&items, false))
    }
    fn build(&mut self, items: &[Parsed], popup: bool) -> u32 {
        let h = self.create(popup);
        for p in items {
            let submenu = p.children.as_ref().map_or(0, |c| self.build(c, true));
            let it = MenuItem { ftype: p.ftype, state: p.state, id: p.id, submenu, text: p.text.clone(), ..Default::default() };
            self.menus.get_mut(&h).unwrap().items.push(it);
        }
        h
    }
}

/// A parsed resource item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub ftype: u32,
    pub state: u32,
    pub id: u32,
    pub text: String,
    pub children: Option<Vec<Parsed>>,
}

struct R<'a> {
    d: &'a [u8],
    p: usize,
}

impl R<'_> {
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
    fn sz(&mut self) -> Option<String> {
        let mut v = Vec::new();
        loop {
            match self.u16()? {
                0 => break,
                u => v.push(u),
            }
        }
        Some(String::from_utf16_lossy(&v))
    }
}

pub fn parse(d: &[u8]) -> Option<Vec<Parsed>> {
    let mut r = R { d, p: 0 };
    let version = r.u16()?;
    let offset = r.u16()?;
    if version == 1 {
        r.p = 4 + offset as usize;
        return parse_ex(&mut r);
    }
    r.p = 4 + offset as usize;
    parse_std(&mut r)
}

fn parse_std(r: &mut R) -> Option<Vec<Parsed>> {
    let mut out = Vec::new();
    loop {
        let flags = r.u16()? as u32;
        let popup = flags & MF_POPUP != 0;
        let id = if popup { 0 } else { r.u16()? as u32 };
        let text = r.sz()?;
        let children = if popup { Some(parse_std(r)?) } else { None };
        let mut ftype = flags & (MF_MENUBARBREAK | MF_MENUBREAK | MF_OWNERDRAW | MF_BITMAP);
        if !popup && id == 0 && text.is_empty() || flags & MF_SEPARATOR != 0 {
            ftype |= MFT_SEPARATOR;
        }
        // MF_END has the value of MF_HILITE: in a resource it only ends the list, it is not an item state.
        let state = flags & (MF_GRAYED | MF_DISABLED | MF_CHECKED);
        out.push(Parsed { ftype, state, id, text, children });
        if flags & MF_END != 0 {
            return Some(out);
        }
    }
}

fn parse_ex(r: &mut R) -> Option<Vec<Parsed>> {
    let mut out = Vec::new();
    loop {
        let ftype = r.u32()?;
        let state = r.u32()?;
        let id = r.u32()?;
        let flags = r.u16()?;
        let text = r.sz()?;
        r.p = (r.p + 3) & !3;
        let children = if flags & MENUEX_POPUP != 0 {
            let _help = r.u32()?;
            Some(parse_ex(r)?)
        } else {
            None
        };
        out.push(Parsed { ftype, state, id, text, children });
        if flags & MENUEX_END != 0 {
            return Some(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sz(v: &mut Vec<u8>, s: &str) {
        for u in s.encode_utf16() {
            v.extend_from_slice(&u.to_le_bytes());
        }
        v.extend_from_slice(&[0, 0]);
    }
    fn w16(v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&(x as u16).to_le_bytes());
    }

    #[test]
    fn standard_menu_resource() {
        let mut v = Vec::new();
        w16(&mut v, 0);
        w16(&mut v, 0);
        w16(&mut v, MF_POPUP);
        sz(&mut v, "&File");
        w16(&mut v, 0);
        w16(&mut v, 100);
        sz(&mut v, "&Open");
        w16(&mut v, 0);
        w16(&mut v, 0);
        sz(&mut v, "");
        w16(&mut v, MF_END | MF_GRAYED);
        w16(&mut v, 101);
        sz(&mut v, "E&xit");
        w16(&mut v, MF_END);
        w16(&mut v, 200);
        sz(&mut v, "&Help");
        let mut t = MenuTable::default();
        let h = t.load(&v).unwrap();
        let top = t.get(h).unwrap().clone();
        assert_eq!(top.items.len(), 2);
        assert_eq!(top.items[0].text, "&File");
        assert_eq!(top.items[1].id, 200);
        let sub = t.get(top.items[0].submenu).unwrap();
        assert!(sub.popup);
        assert_eq!(sub.items.len(), 3);
        assert!(sub.items[1].is_separator());
        assert!(!sub.items[2].enabled());
        assert_eq!(t.find(h, 101, false), Some((top.items[0].submenu, 2)));
        assert_eq!(t.find(h, 1, true), Some((h, 1)));
        assert!(t.destroy(h));
        assert!(t.menus.is_empty());
    }

    #[test]
    fn menuex_resource() {
        let mut v = Vec::new();
        w16(&mut v, 1);
        w16(&mut v, 4);
        v.extend_from_slice(&0u32.to_le_bytes());
        // Popup "Edit" with one checked item.
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        w16(&mut v, (MENUEX_POPUP | MENUEX_END) as u32);
        sz(&mut v, "Edit");
        while v.len() % 4 != 0 {
            v.push(0);
        }
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(&MFS_CHECKED.to_le_bytes());
        v.extend_from_slice(&300u32.to_le_bytes());
        w16(&mut v, MENUEX_END as u32);
        sz(&mut v, "Copy");
        let p = parse(&v).unwrap();
        assert_eq!(p.len(), 1);
        let c = p[0].children.as_ref().unwrap();
        assert_eq!(c[0].id, 300);
        assert_eq!(c[0].state, MFS_CHECKED);
        assert_eq!(c[0].text, "Copy");
    }
}
