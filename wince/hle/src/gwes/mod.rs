//! GWES: USER (windows, messages, input, dialogs, controls, menus) and GDI (drawing). Types shared by both live here.

pub mod gdi;
pub mod user;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect { left, top, right, bottom }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn is_empty(&self) -> bool {
        self.right <= self.left || self.bottom <= self.top
    }
    pub fn intersect(&self, o: &Rect) -> Rect {
        let r = Rect::new(self.left.max(o.left), self.top.max(o.top), self.right.min(o.right), self.bottom.min(o.bottom));
        if r.is_empty() { Rect::default() } else { r }
    }
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        Rect::new(self.left.min(o.left), self.top.min(o.top), self.right.max(o.right), self.bottom.max(o.bottom))
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Rect {
        Rect::new(self.left + dx, self.top + dy, self.right + dx, self.bottom + dy)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    /// Reads a RECT (4 x i32) from guest memory.
    pub fn read(emu: &mut crate::emu::Emu, addr: u32) -> Rect {
        let m = crate::mem::r32;
        Rect::new(m(emu, addr) as i32, m(emu, addr + 4) as i32, m(emu, addr + 8) as i32, m(emu, addr + 12) as i32)
    }
    pub fn write(&self, emu: &mut crate::emu::Emu, addr: u32) {
        crate::mem::w32(emu, addr, self.left as u32);
        crate::mem::w32(emu, addr + 4, self.top as u32);
        crate::mem::w32(emu, addr + 8, self.right as u32);
        crate::mem::w32(emu, addr + 12, self.bottom as u32);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
