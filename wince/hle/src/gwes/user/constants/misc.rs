//! Menus, accelerators, resources, system metrics, commctrl, errors, struct sizes.
//! Values from the Windows CE 5.0 SDK winuser.h / commctrl.h (identical to the desktop headers unless marked "CE").
#![allow(dead_code)]

// ── Menus ──
pub const MF_INSERT: u32 = 0x0000;
pub const MF_CHANGE: u32 = 0x0080;
pub const MF_APPEND: u32 = 0x0100;
pub const MF_DELETE: u32 = 0x0200;
pub const MF_REMOVE: u32 = 0x1000;
pub const MF_BYCOMMAND: u32 = 0x0000;
pub const MF_BYPOSITION: u32 = 0x0400;
pub const MF_SEPARATOR: u32 = 0x0800;
pub const MF_ENABLED: u32 = 0x0000;
pub const MF_GRAYED: u32 = 0x0001;
pub const MF_DISABLED: u32 = 0x0002;
pub const MF_UNCHECKED: u32 = 0x0000;
pub const MF_CHECKED: u32 = 0x0008;
pub const MF_STRING: u32 = 0x0000;
pub const MF_BITMAP: u32 = 0x0004;
pub const MF_OWNERDRAW: u32 = 0x0100;
pub const MF_POPUP: u32 = 0x0010;
pub const MF_MENUBARBREAK: u32 = 0x0020;
pub const MF_MENUBREAK: u32 = 0x0040;
pub const MF_HILITE: u32 = 0x0080;
pub const MF_DEFAULT: u32 = 0x1000;
pub const MF_END: u32 = 0x0080;
pub const MFT_STRING: u32 = MF_STRING;
pub const MFT_BITMAP: u32 = MF_BITMAP;
pub const MFT_MENUBARBREAK: u32 = MF_MENUBARBREAK;
pub const MFT_MENUBREAK: u32 = MF_MENUBREAK;
pub const MFT_OWNERDRAW: u32 = MF_OWNERDRAW;
pub const MFT_RADIOCHECK: u32 = 0x0200;
pub const MFT_SEPARATOR: u32 = MF_SEPARATOR;
pub const MFT_RIGHTJUSTIFY: u32 = 0x4000;
pub const MFS_GRAYED: u32 = 0x0003;
pub const MFS_CHECKED: u32 = MF_CHECKED;
pub const MFS_HILITE: u32 = MF_HILITE;
pub const MFS_DEFAULT: u32 = MF_DEFAULT;
pub const MIIM_STATE: u32 = 0x0001;
pub const MIIM_ID: u32 = 0x0002;
pub const MIIM_SUBMENU: u32 = 0x0004;
pub const MIIM_CHECKMARKS: u32 = 0x0008;
pub const MIIM_TYPE: u32 = 0x0010;
pub const MIIM_DATA: u32 = 0x0020;
/// CE MENUITEMINFOW (no hbmpItem): cbSize, fMask, fType, fState, wID, hSubMenu, hbmpChecked, hbmpUnchecked,
/// dwItemData, dwTypeData, cch.
pub const MENUITEMINFOW_SIZE: u32 = 44;
pub const TPM_LEFTALIGN: u32 = 0x0000;
pub const TPM_CENTERALIGN: u32 = 0x0004;
pub const TPM_RIGHTALIGN: u32 = 0x0008;
pub const TPM_TOPALIGN: u32 = 0x0000;
pub const TPM_VCENTERALIGN: u32 = 0x0010;
pub const TPM_BOTTOMALIGN: u32 = 0x0020;
pub const TPM_NONOTIFY: u32 = 0x0080;
pub const TPM_RETURNCMD: u32 = 0x0100;
/// Resource extended menu item flags (MENUEX_TEMPLATE_ITEM.wFlags).
pub const MENUEX_POPUP: u16 = 0x01;
pub const MENUEX_END: u16 = 0x80;

// ── Accelerators ──
pub const FVIRTKEY: u16 = 0x01;
pub const FNOINVERT: u16 = 0x02;
pub const FSHIFT: u16 = 0x04;
pub const FCONTROL: u16 = 0x08;
pub const FALT: u16 = 0x10;
/// Last entry of an ACCELTABLEENTRY resource array.
pub const ACCEL_LAST: u16 = 0x80;

// ── Resources ──
pub const RT_CURSOR: u16 = 1;
pub const RT_BITMAP: u16 = 2;
pub const RT_ICON: u16 = 3;
pub const RT_MENU: u16 = 4;
pub const RT_DIALOG: u16 = 5;
pub const RT_STRING: u16 = 6;
pub const RT_ACCELERATOR: u16 = 9;

// ── SystemParametersInfo (winuser.h) ──
pub const SPI_SETWORKAREA: u32 = 47;
pub const SPI_GETWORKAREA: u32 = 48;
pub const SPI_GETPLATFORMTYPE: u32 = 257;
pub const SPI_GETOEMINFO: u32 = 258;
/// SPI_GETPLATFORMTYPE of a CE device that is not a Pocket PC or Smartphone.
pub const PLATFORM_TYPE_GENERIC: &str = "Platform";

// ── System metrics ──
pub const SM_CXSCREEN: u32 = 0;
pub const SM_CYSCREEN: u32 = 1;
pub const SM_CXVSCROLL: u32 = 2;
pub const SM_CYHSCROLL: u32 = 3;
pub const SM_CYCAPTION: u32 = 4;
pub const SM_CXBORDER: u32 = 5;
pub const SM_CYBORDER: u32 = 6;
pub const SM_CXDLGFRAME: u32 = 7;
pub const SM_CYDLGFRAME: u32 = 8;
pub const SM_CXICON: u32 = 11;
pub const SM_CYICON: u32 = 12;
pub const SM_CXCURSOR: u32 = 13;
pub const SM_CYCURSOR: u32 = 14;
pub const SM_CYMENU: u32 = 15;
pub const SM_CXFULLSCREEN: u32 = 16;
pub const SM_CYFULLSCREEN: u32 = 17;
pub const SM_MOUSEPRESENT: u32 = 19;
pub const SM_CYVSCROLL: u32 = 20;
pub const SM_CXHSCROLL: u32 = 21;
pub const SM_DEBUG: u32 = 22;
pub const SM_CXDOUBLECLK: u32 = 36;
pub const SM_CYDOUBLECLK: u32 = 37;
pub const SM_CXICONSPACING: u32 = 38;
pub const SM_CYICONSPACING: u32 = 39;
pub const SM_CXEDGE: u32 = 45;
pub const SM_CYEDGE: u32 = 46;
pub const SM_CXSMICON: u32 = 49;
pub const SM_CYSMICON: u32 = 50;
pub const SM_XVIRTUALSCREEN: u32 = 76;
pub const SM_YVIRTUALSCREEN: u32 = 77;
pub const SM_CXVIRTUALSCREEN: u32 = 78;
pub const SM_CYVIRTUALSCREEN: u32 = 79;
pub const SM_CMONITORS: u32 = 80;
pub const SM_CXFIXEDFRAME: u32 = SM_CXDLGFRAME;
pub const SM_CYFIXEDFRAME: u32 = SM_CYDLGFRAME;

// ── commctrl (CE) ──
pub const ICC_LISTVIEW_CLASSES: u32 = 0x0001;
/// CE commctrl.h: command bar adornments.
pub const CMDBAR_HELP: u32 = 0x0001;
pub const CMDBAR_OK: u32 = 0x0002;
pub const TOOLBARCLASSNAME: &str = "ToolbarWindow32";
pub const CCS_TOP: u32 = 0x0001;
pub const CCS_NOPARENTALIGN: u32 = 0x0008;
pub const CCS_NORESIZE: u32 = 0x0004;
pub const CCS_NODIVIDER: u32 = 0x0040;

// ── Errors ──
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_INVALID_WINDOW_HANDLE: u32 = 1400;
pub const ERROR_INVALID_MENU_HANDLE: u32 = 1401;
pub const ERROR_CLASS_ALREADY_EXISTS: u32 = 1410;
pub const ERROR_CLASS_DOES_NOT_EXIST: u32 = 1411;
pub const ERROR_CLASS_HAS_WINDOWS: u32 = 1412;
pub const ERROR_INVALID_INDEX: u32 = 1413;
pub const ERROR_CANNOT_FIND_WND_CLASS: u32 = 1407;
pub const ERROR_RESOURCE_NAME_NOT_FOUND: u32 = 1814;
pub const ERROR_CALL_NOT_IMPLEMENTED: u32 = 120;

// ── Struct sizes ──
/// CE WNDCLASSW: style, lpfnWndProc, cbClsExtra, cbWndExtra, hInstance, hIcon, hCursor, hbrBackground,
/// lpszMenuName, lpszClassName (no cbSize, no hIconSm).
pub const WNDCLASSW_SIZE: u32 = 40;
/// CREATESTRUCTW: lpCreateParams, hInstance, hMenu, hwndParent, cy, cx, y, x, style, lpszName, lpszClass, dwExStyle.
pub const CREATESTRUCTW_SIZE: u32 = 48;
/// WINDOWPOS: hwnd, hwndInsertAfter, x, y, cx, cy, flags.
pub const WINDOWPOS_SIZE: u32 = 28;
/// PAINTSTRUCT: hdc, fErase, rcPaint, fRestore, fIncUpdate, rgbReserved[32].
pub const PAINTSTRUCT_SIZE: u32 = 64;
/// MSG: hwnd, message, wParam, lParam, time, pt.
pub const MSG_SIZE: u32 = 28;

// ── Predefined class atoms in dialog templates ──
pub const DLG_ATOM_BUTTON: u16 = 0x0080;
pub const DLG_ATOM_EDIT: u16 = 0x0081;
pub const DLG_ATOM_STATIC: u16 = 0x0082;
pub const DLG_ATOM_LISTBOX: u16 = 0x0083;
pub const DLG_ATOM_SCROLLBAR: u16 = 0x0084;
pub const DLG_ATOM_COMBOBOX: u16 = 0x0085;

// ── Cursors ──
pub const IDC_ARROW: u32 = 32512;
pub const IDC_WAIT: u32 = 32514;

/// First value returned by RegisterWindowMessageW / RegisterClipboardFormatW / RegisterClassW atoms.
pub const ATOM_FIRST: u32 = 0xC000;
pub const USER_TIMER_MINIMUM: u32 = 0x0000_000A;
/// Double-click timeout (GetDoubleClickTime default).
pub const DOUBLE_CLICK_MS: f64 = 500.0;

// ── System metric values (CE defaults; see knownGaps) ──
pub const METRIC_CAPTION: i32 = 20;
pub const METRIC_BORDER: i32 = 1;
pub const METRIC_DLGFRAME: i32 = 3;
pub const METRIC_EDGE: i32 = 2;
pub const METRIC_SCROLL: i32 = 13;
pub const METRIC_ICON: i32 = 32;
pub const METRIC_SMICON: i32 = 16;
pub const METRIC_MENU: i32 = 20;
pub const METRIC_DOUBLECLK: i32 = 4;
/// CE command bar height (CommandBar_Height on CE 5.0 with the standard shell).
pub const COMMANDBAR_HEIGHT: i32 = 26;
