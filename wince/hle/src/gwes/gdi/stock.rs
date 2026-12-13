//! The screen, stock objects and the system colour scheme.

use super::constants::*;
use super::objects::{Bitmap, Brush, BrushKind, GdiObj, LogFont, Pen};
use super::pixfmt::{default_palette, PixFmt};
use super::surface::SurfDesc;
use crate::emu::Emu;
use crate::gwes::Rect;

/// The CE 5.0 default ("Windows Standard") colour scheme, COLORREF by COLOR_xxx index.
const SYS_COLORS: [u32; NUM_SYS_COLORS as usize] = [
    0xC0C0C0, // COLOR_SCROLLBAR
    0x808000, // COLOR_BACKGROUND (teal desktop)
    0x800000, // COLOR_ACTIVECAPTION (navy)
    0x808080, // COLOR_INACTIVECAPTION
    0xC0C0C0, // COLOR_MENU
    0xFFFFFF, // COLOR_WINDOW
    0x000000, // COLOR_WINDOWFRAME
    0x000000, // COLOR_MENUTEXT
    0x000000, // COLOR_WINDOWTEXT
    0xFFFFFF, // COLOR_CAPTIONTEXT
    0xC0C0C0, // COLOR_ACTIVEBORDER
    0xC0C0C0, // COLOR_INACTIVEBORDER
    0x808080, // COLOR_APPWORKSPACE
    0x800000, // COLOR_HIGHLIGHT
    0xFFFFFF, // COLOR_HIGHLIGHTTEXT
    0xC0C0C0, // COLOR_BTNFACE
    0x808080, // COLOR_BTNSHADOW
    0x808080, // COLOR_GRAYTEXT
    0x000000, // COLOR_BTNTEXT
    0xC0C0C0, // COLOR_INACTIVECAPTIONTEXT
    0xFFFFFF, // COLOR_BTNHIGHLIGHT
    0x000000, // COLOR_3DDKSHADOW
    0xC0C0C0, // COLOR_3DLIGHT
    0x000000, // COLOR_INFOTEXT
    0xE1FFFF, // COLOR_INFOBK
    0xC0C0C0, // COLOR_STATIC
    0x000000, // COLOR_STATICTEXT
    0x800000, // COLOR_GRADIENTACTIVECAPTION
    0x808080, // COLOR_GRADIENTINACTIVECAPTION
];

/// GetSysColor: accepts the index with or without CE's SYS_COLOR_INDEX_FLAG. Unknown indices give 0.
pub fn sys_color(index: u32) -> u32 {
    SYS_COLORS.get((index & !SYS_COLOR_INDEX_FLAG) as usize).copied().unwrap_or(0)
}

fn solid(c: u32) -> GdiObj {
    GdiObj::Brush(Brush { kind: BrushKind::Solid(c), log: (BS_SOLID, c, 0) })
}

fn font(face: &str, pitch_family: u8) -> GdiObj {
    GdiObj::Font(LogFont {
        height: 0,
        weight: FW_NORMAL,
        charset: DEFAULT_CHARSET,
        pitch_family,
        face: face.into(),
        ..Default::default()
    })
}

/// Creates the screen bitmap, the stock objects and the system colour brushes.
pub fn create(emu: &mut Emu) {
    let (w, h) = (emu.cfg.screen_width as i32, emu.cfg.screen_height as i32);
    let g = &mut emu.gdi;
    let desc = SurfDesc::new(w, h, PixFmt::rgb565(), SurfDesc::dib_stride(w, 16), false);
    g.screen = g.alloc_ex(GdiObj::Bitmap(Bitmap::owned(desc)), true);
    g.dirty = Rect::new(0, 0, w, h);
    let mono = SurfDesc::new(1, 1, PixFmt::mono(), SurfDesc::ddb_stride(1, 1), false);
    g.default_bitmap = g.alloc_ex(GdiObj::Bitmap(Bitmap::owned(mono)), true);

    let mut put = |idx: u32, obj: GdiObj| {
        let h = g.alloc_ex(obj, true);
        g.stock[idx as usize] = h;
    };
    put(WHITE_BRUSH, solid(0xFFFFFF));
    put(LTGRAY_BRUSH, solid(0xC0C0C0));
    put(GRAY_BRUSH, solid(0x808080));
    put(DKGRAY_BRUSH, solid(0x404040));
    put(BLACK_BRUSH, solid(0x000000));
    put(NULL_BRUSH, GdiObj::Brush(Brush { kind: BrushKind::Null, log: (BS_NULL, 0, 0) }));
    put(WHITE_PEN, GdiObj::Pen(Pen { style: PS_SOLID, width: 1, color: 0xFFFFFF }));
    put(BLACK_PEN, GdiObj::Pen(Pen { style: PS_SOLID, width: 1, color: 0x000000 }));
    put(NULL_PEN, GdiObj::Pen(Pen { style: PS_NULL, width: 1, color: 0x000000 }));
    let fixed = FIXED_PITCH | FF_MODERN;
    let var = VARIABLE_PITCH | FF_SWISS;
    put(OEM_FIXED_FONT, font("Courier New", fixed));
    put(ANSI_FIXED_FONT, font("Courier New", fixed));
    put(ANSI_VAR_FONT, font("Tahoma", var));
    put(SYSTEM_FONT, font("Tahoma", var));
    put(DEVICE_DEFAULT_FONT, font("Tahoma", var));
    put(DEFAULT_PALETTE, GdiObj::Palette(default_palette()));
    put(SYSTEM_FIXED_FONT, font("Courier New", fixed));
    put(DEFAULT_GUI_FONT, font("Tahoma", var));

    g.sys_brushes = (0..NUM_SYS_COLORS).map(|i| g.alloc_ex(solid(sys_color(i)), true)).collect();
}
