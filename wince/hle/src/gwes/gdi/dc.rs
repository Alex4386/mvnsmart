//! Device contexts: state, save/restore, coordinate mapping and the effective clip.

use super::constants::*;
use super::region::Region;
use super::GdiState;
use crate::gwes::{Point, Rect};

#[derive(Clone, Debug, PartialEq)]
pub enum DcKind {
    /// GetDC/BeginPaint: draws on the screen at `origin`, limited to `vis` (screen coordinates).
    Screen { hwnd: u32, origin: Point, vis: Rect },
    /// CreateDCW("DISPLAY"): the whole screen.
    Display,
    /// CreateCompatibleDC: draws into the selected bitmap.
    Memory,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DcState {
    pub bitmap: u32,
    pub brush: u32,
    pub pen: u32,
    pub font: u32,
    pub palette: u32,
    /// SelectClipRgn region, device coordinates.
    pub clip: Option<Region>,
    pub text_color: u32,
    pub bk_color: u32,
    pub bk_mode: u32,
    pub rop2: u32,
    pub brush_org: Point,
    pub vp_org: Point,
    pub cur_pos: Point,
    pub text_align: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dc {
    pub kind: DcKind,
    pub st: DcState,
    pub saved: Vec<DcState>,
}

impl Dc {
    /// Device origin on the surface (screen DCs: the window origin).
    pub fn origin(&self) -> Point {
        match self.kind {
            DcKind::Screen { origin, .. } => origin,
            _ => Point::default(),
        }
    }
    /// Offset from logical to surface coordinates.
    pub fn log_to_surf(&self) -> Point {
        let o = self.origin();
        Point { x: o.x + self.st.vp_org.x, y: o.y + self.st.vp_org.y }
    }
    pub fn references(&self, h: u32) -> bool {
        let r = |s: &DcState| s.bitmap == h || s.brush == h || s.pen == h || s.font == h || s.palette == h;
        r(&self.st) || self.saved.iter().any(r)
    }
    pub fn save(&mut self) -> u32 {
        self.saved.push(self.st.clone());
        self.saved.len() as u32
    }
    /// RestoreDC: `n` > 0 = absolute level, < 0 = relative to the newest. Returns the restored state.
    pub fn restore(&mut self, n: i32) -> Option<DcState> {
        let depth = self.saved.len() as i32;
        let level = if n < 0 { depth + 1 + n } else { n };
        if level < 1 || level > depth || n == 0 {
            return None;
        }
        let st = self.saved[level as usize - 1].clone();
        self.saved.truncate(level as usize - 1);
        Some(st)
    }
}

impl GdiState {
    pub(super) fn default_dc_state(&self, bitmap: u32) -> DcState {
        DcState {
            bitmap,
            brush: self.stock[WHITE_BRUSH as usize],
            pen: self.stock[BLACK_PEN as usize],
            font: self.stock[SYSTEM_FONT as usize],
            palette: self.stock[DEFAULT_PALETTE as usize],
            clip: None,
            text_color: 0x000000,
            bk_color: 0xFFFFFF,
            bk_mode: OPAQUE,
            rop2: R2_COPYPEN,
            brush_org: Point::default(),
            vp_org: Point::default(),
            cur_pos: Point::default(),
            text_align: 0,
        }
    }

    /// Size of the surface a DC draws on.
    pub(super) fn dc_surface_rect(&self, dc: &Dc) -> Rect {
        self.bitmap(dc.st.bitmap).map_or(Rect::default(), |b| Rect::new(0, 0, b.desc.width, b.desc.height))
    }

    /// The area a DC may draw on, in surface coordinates, ignoring the clip region (visible region ∩ surface).
    pub(super) fn dc_vis(&self, dc: &Dc) -> Rect {
        let bounds = self.dc_surface_rect(dc);
        match dc.kind {
            DcKind::Screen { vis, .. } => vis.intersect(&bounds),
            _ => bounds,
        }
    }

    /// The effective clip of a DC as a rectangle list in surface coordinates.
    pub(super) fn dc_clip(&self, dc: &Dc) -> Vec<Rect> {
        let vis = self.dc_vis(dc);
        if vis.is_empty() {
            return Vec::new();
        }
        match &dc.st.clip {
            None => vec![vis],
            Some(r) => {
                let o = dc.origin();
                r.rects.iter().map(|q| q.offset(o.x, o.y).intersect(&vis)).filter(|q| !q.is_empty()).collect()
            }
        }
    }

    /// The device-coordinate area a new clip region starts from (Exclude/IntersectClipRect without a clip region).
    pub(super) fn dc_device_rect(&self, dc: &Dc) -> Rect {
        let o = dc.origin();
        match dc.kind {
            DcKind::Screen { vis, .. } => vis.offset(-o.x, -o.y),
            _ => self.dc_surface_rect(dc),
        }
    }
}
