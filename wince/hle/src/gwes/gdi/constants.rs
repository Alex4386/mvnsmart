//! GDI constants, values from the Windows CE 5.0 SDK headers (wingdi.h, winuser.h, commctrl.h, winbase.h).
#![allow(dead_code)]

// ── Region results (wingdi.h) ──
pub const ERROR: u32 = 0;
pub const NULLREGION: u32 = 1;
pub const SIMPLEREGION: u32 = 2;
pub const COMPLEXREGION: u32 = 3;

// ── CombineRgn modes ──
pub const RGN_AND: u32 = 1;
pub const RGN_OR: u32 = 2;
pub const RGN_XOR: u32 = 3;
pub const RGN_DIFF: u32 = 4;
pub const RGN_COPY: u32 = 5;

// ── Stock objects (GetStockObject) ──
pub const WHITE_BRUSH: u32 = 0;
pub const LTGRAY_BRUSH: u32 = 1;
pub const GRAY_BRUSH: u32 = 2;
pub const DKGRAY_BRUSH: u32 = 3;
pub const BLACK_BRUSH: u32 = 4;
pub const NULL_BRUSH: u32 = 5;
pub const WHITE_PEN: u32 = 6;
pub const BLACK_PEN: u32 = 7;
pub const NULL_PEN: u32 = 8;
pub const OEM_FIXED_FONT: u32 = 10;
pub const ANSI_FIXED_FONT: u32 = 11;
pub const ANSI_VAR_FONT: u32 = 12;
pub const SYSTEM_FONT: u32 = 13;
pub const DEVICE_DEFAULT_FONT: u32 = 14;
pub const DEFAULT_PALETTE: u32 = 15;
pub const SYSTEM_FIXED_FONT: u32 = 16;
pub const DEFAULT_GUI_FONT: u32 = 17;
pub const STOCK_LAST: u32 = 17;

// ── Background modes ──
pub const TRANSPARENT: u32 = 1;
pub const OPAQUE: u32 = 2;

// ── ROP2 ──
pub const R2_BLACK: u32 = 1;
pub const R2_NOT: u32 = 6;
pub const R2_XORPEN: u32 = 7;
pub const R2_NOP: u32 = 11;
pub const R2_COPYPEN: u32 = 13;
pub const R2_WHITE: u32 = 16;

// ── ROP3 ──
pub const SRCCOPY: u32 = 0x00CC_0020;
pub const SRCPAINT: u32 = 0x00EE_0086;
pub const SRCAND: u32 = 0x0088_00C6;
pub const SRCINVERT: u32 = 0x0066_0046;
pub const SRCERASE: u32 = 0x0044_0328;
pub const NOTSRCCOPY: u32 = 0x0033_0008;
pub const NOTSRCERASE: u32 = 0x0011_00A6;
pub const MERGECOPY: u32 = 0x00C0_00CA;
pub const MERGEPAINT: u32 = 0x00BB_0226;
pub const PATCOPY: u32 = 0x00F0_0021;
pub const PATPAINT: u32 = 0x00FB_0A09;
pub const PATINVERT: u32 = 0x005A_0049;
pub const DSTINVERT: u32 = 0x0055_0009;
pub const BLACKNESS: u32 = 0x0000_0042;
pub const WHITENESS: u32 = 0x00FF_0062;

// ── Brush styles ──
pub const BS_SOLID: u32 = 0;
pub const BS_NULL: u32 = 1;
pub const BS_HATCHED: u32 = 2;
pub const BS_PATTERN: u32 = 3;
pub const BS_DIBPATTERNPT: u32 = 6;

// ── Pen styles ──
pub const PS_SOLID: u32 = 0;
pub const PS_DASH: u32 = 1;
pub const PS_NULL: u32 = 5;
pub const PS_STYLE_MASK: u32 = 0x0000_000F;
/// Cosmetic dash pattern (pixels on, pixels off), as drawn by GDI for PS_DASH.
pub const DASH_ON: i32 = 18;
pub const DASH_OFF: i32 = 6;

// ── Object types (GetObjectType) ──
pub const OBJ_PEN: u32 = 1;
pub const OBJ_BRUSH: u32 = 2;
pub const OBJ_DC: u32 = 3;
pub const OBJ_PAL: u32 = 5;
pub const OBJ_FONT: u32 = 6;
pub const OBJ_BITMAP: u32 = 7;
pub const OBJ_REGION: u32 = 8;
pub const OBJ_MEMDC: u32 = 10;

// ── DIBs ──
pub const BI_RGB: u32 = 0;
pub const BI_RLE8: u32 = 1;
pub const BI_RLE4: u32 = 2;
pub const BI_BITFIELDS: u32 = 3;
/// CE-specific: four masks (R, G, B, A) follow the header.
pub const BI_ALPHABITFIELDS: u32 = 6;
pub const DIB_RGB_COLORS: u32 = 0;
pub const DIB_PAL_COLORS: u32 = 1;
pub const BITMAPCOREHEADER_SIZE: u32 = 12;
pub const BITMAPINFOHEADER_SIZE: u32 = 40;
pub const BITMAPFILEHEADER_SIZE: usize = 14;
/// "BM"
pub const BMP_SIGNATURE: u16 = 0x4D42;

// ── Struct sizes (CE layouts) ──
pub const SIZEOF_BITMAP: u32 = 24;
pub const SIZEOF_DIBSECTION: u32 = 84;
pub const SIZEOF_LOGPEN: u32 = 16;
pub const SIZEOF_LOGBRUSH: u32 = 12;
pub const SIZEOF_LOGFONTW: u32 = 92;
pub const LF_FACESIZE: usize = 32;
pub const LF_FULLFACESIZE: usize = 64;
pub const SIZEOF_TEXTMETRICW: u32 = 60;
pub const SIZEOF_NEWTEXTMETRICW: u32 = 76;
pub const SIZEOF_ENUMLOGFONTW: u32 = SIZEOF_LOGFONTW + 2 * LF_FULLFACESIZE as u32 + 2 * LF_FACESIZE as u32;
pub const SIZEOF_TRIVERTEX: u32 = 16;
pub const SIZEOF_GRADIENT_RECT: u32 = 8;

// ── Fonts ──
pub const FW_NORMAL: i32 = 400;
pub const FW_BOLD: i32 = 700;
pub const ANSI_CHARSET: u8 = 0;
pub const DEFAULT_CHARSET: u8 = 1;
pub const HANGEUL_CHARSET: u8 = 129;
pub const TRUETYPE_FONTTYPE: u32 = 0x004;
pub const FF_SWISS: u8 = 0x20;
pub const FF_MODERN: u8 = 0x30;
pub const FF_ROMAN: u8 = 0x10;
pub const VARIABLE_PITCH: u8 = 2;
pub const FIXED_PITCH: u8 = 1;
/// TEXTMETRIC tmPitchAndFamily bits.
pub const TMPF_FIXED_PITCH: u8 = 0x01;
pub const TMPF_VECTOR: u8 = 0x02;
pub const TMPF_TRUETYPE: u8 = 0x04;
/// Cell height of the system font when LOGFONT.lfHeight is 0 (assumption: CE default UI font, ~9pt at 96 dpi).
pub const DEFAULT_FONT_HEIGHT: i32 = 16;
/// Cell heights tried on each side of the proportional estimate when matching a negative lfHeight (implementation
/// tuning, not an SDK value).
pub const FONT_SIZE_SEARCH: i32 = 3;

// ── Text ──
pub const ETO_OPAQUE: u32 = 0x0002;
pub const ETO_CLIPPED: u32 = 0x0004;
pub const TA_UPDATECP: u32 = 1;
pub const TA_RIGHT: u32 = 2;
pub const TA_CENTER: u32 = 6;
pub const TA_BOTTOM: u32 = 8;
pub const TA_BASELINE: u32 = 24;
pub const TA_HALIGN_MASK: u32 = 6;
pub const TA_VALIGN_MASK: u32 = 24;

pub const DT_CENTER: u32 = 0x0000_0001;
pub const DT_RIGHT: u32 = 0x0000_0002;
pub const DT_VCENTER: u32 = 0x0000_0004;
pub const DT_BOTTOM: u32 = 0x0000_0008;
pub const DT_WORDBREAK: u32 = 0x0000_0010;
pub const DT_SINGLELINE: u32 = 0x0000_0020;
pub const DT_EXPANDTABS: u32 = 0x0000_0040;
pub const DT_TABSTOP: u32 = 0x0000_0080;
pub const DT_NOCLIP: u32 = 0x0000_0100;
pub const DT_EXTERNALLEADING: u32 = 0x0000_0200;
pub const DT_CALCRECT: u32 = 0x0000_0400;
pub const DT_NOPREFIX: u32 = 0x0000_0800;
pub const DT_END_ELLIPSIS: u32 = 0x0000_8000;
pub const DT_HIDEPREFIX: u32 = 0x0010_0000;
/// With DT_TABSTOP: the tab width in characters lives in bits 8..15 of the format (winuser.h).
pub const DT_TABSTOP_BITS: u32 = 0x0000_FF00;
/// Default tab width in average characters.
pub const DT_DEFAULT_TABSTOP: i32 = 8;

// ── DrawEdge ──
pub const BDR_RAISEDOUTER: u32 = 0x0001;
pub const BDR_SUNKENOUTER: u32 = 0x0002;
pub const BDR_RAISEDINNER: u32 = 0x0004;
pub const BDR_SUNKENINNER: u32 = 0x0008;
pub const BF_LEFT: u32 = 0x0001;
pub const BF_TOP: u32 = 0x0002;
pub const BF_RIGHT: u32 = 0x0004;
pub const BF_BOTTOM: u32 = 0x0008;
pub const BF_DIAGONAL: u32 = 0x0010;
pub const BF_MIDDLE: u32 = 0x0800;
pub const BF_SOFT: u32 = 0x1000;
pub const BF_ADJUST: u32 = 0x2000;
pub const BF_FLAT: u32 = 0x4000;
pub const BF_MONO: u32 = 0x8000;

// ── System colours (winuser.h; CE ORs SYS_COLOR_INDEX_FLAG into COLOR_xxx) ──
pub const SYS_COLOR_INDEX_FLAG: u32 = 0x4000_0000;
pub const COLOR_SCROLLBAR: u32 = 0;
pub const COLOR_BACKGROUND: u32 = 1;
pub const COLOR_ACTIVECAPTION: u32 = 2;
pub const COLOR_INACTIVECAPTION: u32 = 3;
pub const COLOR_MENU: u32 = 4;
pub const COLOR_WINDOW: u32 = 5;
pub const COLOR_WINDOWFRAME: u32 = 6;
pub const COLOR_MENUTEXT: u32 = 7;
pub const COLOR_WINDOWTEXT: u32 = 8;
pub const COLOR_CAPTIONTEXT: u32 = 9;
pub const COLOR_ACTIVEBORDER: u32 = 10;
pub const COLOR_INACTIVEBORDER: u32 = 11;
pub const COLOR_APPWORKSPACE: u32 = 12;
pub const COLOR_HIGHLIGHT: u32 = 13;
pub const COLOR_HIGHLIGHTTEXT: u32 = 14;
pub const COLOR_BTNFACE: u32 = 15;
pub const COLOR_BTNSHADOW: u32 = 16;
pub const COLOR_GRAYTEXT: u32 = 17;
pub const COLOR_BTNTEXT: u32 = 18;
pub const COLOR_INACTIVECAPTIONTEXT: u32 = 19;
pub const COLOR_BTNHIGHLIGHT: u32 = 20;
pub const COLOR_3DDKSHADOW: u32 = 21;
pub const COLOR_3DLIGHT: u32 = 22;
pub const COLOR_INFOTEXT: u32 = 23;
pub const COLOR_INFOBK: u32 = 24;
pub const COLOR_STATIC: u32 = 25;
pub const COLOR_STATICTEXT: u32 = 26;
pub const COLOR_GRADIENTACTIVECAPTION: u32 = 27;
pub const COLOR_GRADIENTINACTIVECAPTION: u32 = 28;
pub const NUM_SYS_COLORS: u32 = 29;

// ── GetDeviceCaps ──
pub const DRIVERVERSION: u32 = 0;
pub const TECHNOLOGY: u32 = 2;
pub const HORZSIZE: u32 = 4;
pub const VERTSIZE: u32 = 6;
pub const HORZRES: u32 = 8;
pub const VERTRES: u32 = 10;
pub const BITSPIXEL: u32 = 12;
pub const PLANES: u32 = 14;
pub const NUMBRUSHES: u32 = 16;
pub const NUMPENS: u32 = 18;
pub const NUMMARKERS: u32 = 20;
pub const NUMFONTS: u32 = 22;
pub const NUMCOLORS: u32 = 24;
pub const PDEVICESIZE: u32 = 26;
pub const CURVECAPS: u32 = 28;
pub const LINECAPS: u32 = 30;
pub const POLYGONALCAPS: u32 = 32;
pub const TEXTCAPS: u32 = 34;
pub const CLIPCAPS: u32 = 36;
pub const RASTERCAPS: u32 = 38;
pub const ASPECTX: u32 = 40;
pub const ASPECTY: u32 = 42;
pub const ASPECTXY: u32 = 44;
pub const LOGPIXELSX: u32 = 88;
pub const LOGPIXELSY: u32 = 90;
pub const SIZEPALETTE: u32 = 104;
pub const NUMRESERVED: u32 = 106;
pub const COLORRES: u32 = 108;
pub const PHYSICALWIDTH: u32 = 110;
pub const PHYSICALHEIGHT: u32 = 111;
pub const PHYSICALOFFSETX: u32 = 112;
pub const PHYSICALOFFSETY: u32 = 113;
pub const SHADEBLENDCAPS: u32 = 120;
pub const DT_RASDISPLAY: u32 = 1;
pub const CP_RECTANGLE: u32 = 1;
pub const RC_BITBLT: u32 = 1;
pub const RC_BITMAP64: u32 = 8;
pub const RC_DI_BITMAP: u32 = 0x0080;
pub const RC_DIBTODEV: u32 = 0x0200;
pub const RC_STRETCHBLT: u32 = 0x0800;
pub const RC_STRETCHDIB: u32 = 0x2000;
/// Documented display resolution reported by CE display drivers.
pub const SCREEN_DPI: i32 = 96;
pub const DRIVER_VERSION_VALUE: i32 = 0x0400;

// ── Printing ──
pub const SP_ERROR: u32 = 0xFFFF_FFFF;

// ── GradientFill ──
pub const GRADIENT_FILL_RECT_H: u32 = 0;
pub const GRADIENT_FILL_RECT_V: u32 = 1;
pub const GRADIENT_FILL_TRIANGLE: u32 = 2;

// ── Images ──
pub const RT_CURSOR: u16 = 1;
pub const RT_BITMAP: u16 = 2;
pub const RT_ICON: u16 = 3;
pub const RT_GROUP_CURSOR: u16 = 12;
pub const RT_GROUP_ICON: u16 = 14;
pub const IMAGE_BITMAP: u32 = 0;
pub const IMAGE_ICON: u32 = 1;
pub const IMAGE_CURSOR: u32 = 2;
pub const LR_DEFAULTCOLOR: u32 = 0x0000;
pub const LR_MONOCHROME: u32 = 0x0001;
pub const LR_LOADFROMFILE: u32 = 0x0010;
pub const LR_DEFAULTSIZE: u32 = 0x0040;
pub const LR_CREATEDIBSECTION: u32 = 0x2000;
/// SM_CXICON / SM_CXSMICON defaults on CE.
pub const ICON_SIZE: i32 = 32;
pub const SMALL_ICON_SIZE: i32 = 16;
pub const IDI_APPLICATION: u32 = 32512;
pub const IDI_HAND: u32 = 32513;
pub const IDI_QUESTION: u32 = 32514;
pub const IDI_EXCLAMATION: u32 = 32515;
pub const IDI_ASTERISK: u32 = 32516;
pub const IDI_WINLOGO: u32 = 32517;
pub const SIZEOF_GRPICONDIR: usize = 6;
pub const SIZEOF_GRPICONDIRENTRY: usize = 14;
pub const SIZEOF_CURSOR_HOTSPOT: usize = 4;

// ── Image lists (commctrl.h) ──
pub const ILC_MASK: u32 = 0x0001;
pub const ILC_COLORDDB: u32 = 0x00FE;
pub const ILD_NORMAL: u32 = 0x0000;
pub const ILD_TRANSPARENT: u32 = 0x0001;
pub const ILD_MASK: u32 = 0x0010;
pub const ILD_IMAGE: u32 = 0x0020;
pub const CLR_NONE: u32 = 0xFFFF_FFFF;
pub const CLR_DEFAULT: u32 = 0xFF00_0000;
pub const CLR_INVALID: u32 = 0xFFFF_FFFF;

// ── COLORREF ──
pub const PALETTEINDEX_FLAG: u32 = 0x0100_0000;
pub const PALETTERGB_FLAG: u32 = 0x0200_0000;

// ── Errors (winerror.h) ──
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_RESOURCE_NAME_NOT_FOUND: u32 = 1814;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_NOT_SUPPORTED: u32 = 50;

/// First GDI handle value; GDI handles are a separate table from kernel handles, 4 apart.
pub const GDI_HANDLE_BASE: u32 = 0x0880_0000;

/// Largest blit source rectangle read in one piece, in pixels (256 MB of 32-bit pixels). A bigger one fails the
/// call, as on Windows, where the temporary bitmap for it cannot be allocated (Wine's GdiTransparentBlt likewise).
pub const MAX_BLIT_SOURCE_PIXELS: i64 = 1 << 26;
