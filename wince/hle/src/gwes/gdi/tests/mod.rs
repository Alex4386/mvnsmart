//! GDI unit tests. The rasteriser tests use plain surfaces; the DC-level tests use `testing::fake_emu` and only
//! GDI-owned (host) bitmaps, so they do not depend on guest memory.

mod api;
mod audit;
mod audit2;
mod dib;
mod emu;
mod emu2;
mod raster;
mod region;
mod rop;
mod text;

use super::pixfmt::PixFmt;
use super::surface::{Surf, SurfDesc};

/// An owned test surface.
pub struct Buf {
    pub d: SurfDesc,
    pub bits: Vec<u8>,
}

impl Buf {
    pub fn new(w: i32, h: i32, fmt: PixFmt, bottom_up: bool) -> Buf {
        let stride = SurfDesc::dib_stride(w, fmt.bpp);
        let d = SurfDesc::new(w, h, fmt, stride, bottom_up);
        let bits = vec![0; d.byte_len()];
        Buf { d, bits }
    }
    pub fn surf(&mut self) -> Surf<'_> {
        Surf::new(&self.d, &mut self.bits)
    }
    pub fn get(&mut self, x: i32, y: i32) -> u32 {
        self.surf().get(x, y)
    }
    pub fn rgb(&mut self, x: i32, y: i32) -> u32 {
        let v = self.get(x, y);
        self.d.fmt.to_rgb(v)
    }
}
