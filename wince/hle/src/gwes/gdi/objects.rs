//! GDI objects and the GDI handle table.

use super::constants::*;
use super::dc::Dc;
use super::dib::DibInfo;
use super::imagelist::ImageList;
use super::region::Region;
use super::surface::SurfDesc;
use super::GdiState;

/// Where a bitmap's pixels live.
#[derive(Debug)]
pub enum Bits {
    /// Host memory owned by GDI (DDBs, the screen).
    Owned(Vec<u8>),
    /// Guest memory from kernel::alloc_pages (DIB sections), shared with the program.
    Guest { addr: u32, len: usize },
}

#[derive(Debug)]
pub struct Bitmap {
    pub desc: SurfDesc,
    pub bits: Bits,
    /// Set for DIB sections (CreateDIBSection, SHLoadDIBitmap, LR_CREATEDIBSECTION).
    pub dib: Option<DibInfo>,
    /// The memory DC this bitmap is selected into (0 = none). The screen is never "selected".
    pub selected_in: u32,
}

impl Bitmap {
    pub fn owned(desc: SurfDesc) -> Bitmap {
        let len = desc.byte_len();
        Bitmap { desc, bits: Bits::Owned(vec![0; len]), dib: None, selected_in: 0 }
    }
    /// A monochrome DDB: blits to colour use the DC's text/background colours.
    pub fn is_mono_ddb(&self) -> bool {
        self.dib.is_none() && self.desc.fmt.bpp == 1
    }
    pub fn guest_bits(&self) -> u32 {
        match self.bits {
            Bits::Guest { addr, .. } => addr,
            Bits::Owned(_) => 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BrushKind {
    Solid(u32),
    Null,
    /// Pattern pixels as COLORREFs, or as 0/1 for a monochrome pattern (0 = text colour, 1 = background colour).
    Pattern { w: i32, h: i32, px: Vec<u32>, mono: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Brush {
    pub kind: BrushKind,
    /// LOGBRUSH as reported by GetObject: (lbStyle, lbColor, lbHatch).
    pub log: (u32, u32, u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pen {
    pub style: u32,
    pub width: i32,
    pub color: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogFont {
    pub height: i32,
    pub width: i32,
    pub escapement: i32,
    pub orientation: i32,
    pub weight: i32,
    pub italic: u8,
    pub underline: u8,
    pub strikeout: u8,
    pub charset: u8,
    pub out_precision: u8,
    pub clip_precision: u8,
    pub quality: u8,
    pub pitch_family: u8,
    pub face: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    pub w: i32,
    pub h: i32,
    /// COLORREF pixels, row-major.
    pub px: Vec<u32>,
    /// AND mask: true = the image pixel is drawn.
    pub opaque: Vec<bool>,
    pub hotspot: (i32, i32),
    pub cursor: bool,
}

pub enum GdiObj {
    Bitmap(Bitmap),
    Brush(Brush),
    Pen(Pen),
    Font(LogFont),
    Region(Region),
    Palette(Vec<u32>),
    Dc(Box<Dc>),
    Icon(Icon),
    ImageList(ImageList),
}

pub struct Entry {
    pub obj: GdiObj,
    /// Stock objects and system colour brushes: DeleteObject leaves them alone.
    pub stock: bool,
    /// DeleteObject was called while the object was selected into a DC: freed once deselected.
    pub deleted: bool,
}

impl GdiState {
    pub(super) fn alloc(&mut self, obj: GdiObj) -> u32 {
        self.alloc_ex(obj, false)
    }
    pub(super) fn alloc_ex(&mut self, obj: GdiObj, stock: bool) -> u32 {
        if self.next_handle == 0 {
            self.next_handle = GDI_HANDLE_BASE;
        }
        let h = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(4);
        self.objs.insert(h, Entry { obj, stock, deleted: false });
        h
    }
    pub(super) fn obj(&self, h: u32) -> Option<&GdiObj> {
        self.objs.get(&h).filter(|e| !e.deleted).map(|e| &e.obj)
    }
    pub(super) fn obj_mut(&mut self, h: u32) -> Option<&mut GdiObj> {
        self.objs.get_mut(&h).filter(|e| !e.deleted).map(|e| &mut e.obj)
    }
    pub(super) fn bitmap(&self, h: u32) -> Option<&Bitmap> {
        // Selected bitmaps stay reachable even after a deferred DeleteObject.
        match self.objs.get(&h).map(|e| &e.obj) {
            Some(GdiObj::Bitmap(b)) => Some(b),
            _ => None,
        }
    }
    pub(super) fn bitmap_mut(&mut self, h: u32) -> Option<&mut Bitmap> {
        match self.objs.get_mut(&h).map(|e| &mut e.obj) {
            Some(GdiObj::Bitmap(b)) => Some(b),
            _ => None,
        }
    }
    pub(super) fn brush(&self, h: u32) -> Option<&Brush> {
        match self.objs.get(&h).map(|e| &e.obj) {
            Some(GdiObj::Brush(b)) => Some(b),
            _ => None,
        }
    }
    pub(super) fn pen(&self, h: u32) -> Option<&Pen> {
        match self.objs.get(&h).map(|e| &e.obj) {
            Some(GdiObj::Pen(p)) => Some(p),
            _ => None,
        }
    }
    pub(super) fn font(&self, h: u32) -> Option<&LogFont> {
        match self.objs.get(&h).map(|e| &e.obj) {
            Some(GdiObj::Font(f)) => Some(f),
            _ => None,
        }
    }
    pub(super) fn region(&self, h: u32) -> Option<&Region> {
        match self.obj(h) {
            Some(GdiObj::Region(r)) => Some(r),
            _ => None,
        }
    }
    pub(super) fn region_mut(&mut self, h: u32) -> Option<&mut Region> {
        match self.obj_mut(h) {
            Some(GdiObj::Region(r)) => Some(r),
            _ => None,
        }
    }
    pub(super) fn dc(&self, h: u32) -> Option<&Dc> {
        match self.obj(h) {
            Some(GdiObj::Dc(d)) => Some(d),
            _ => None,
        }
    }
    pub(super) fn dc_mut(&mut self, h: u32) -> Option<&mut Dc> {
        match self.obj_mut(h) {
            Some(GdiObj::Dc(d)) => Some(d),
            _ => None,
        }
    }
    pub(super) fn is_stock(&self, h: u32) -> bool {
        self.objs.get(&h).is_some_and(|e| e.stock)
    }
    /// True if any DC (current or saved state) has `h` selected.
    pub(super) fn is_selected(&self, h: u32) -> bool {
        self.objs.values().any(|e| match &e.obj {
            GdiObj::Dc(d) => d.references(h),
            _ => false,
        })
    }
    /// Removes an object whose deletion was deferred, once nothing selects it. Returns the removed entry.
    pub(super) fn reap(&mut self, h: u32) -> Option<Entry> {
        let pending = self.objs.get(&h).is_some_and(|e| e.deleted);
        if pending && !self.is_selected(h) { self.objs.remove(&h) } else { None }
    }
}
