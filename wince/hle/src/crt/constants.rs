//! Named constants of the crt module. Values from the Windows CE 5.0 SDK headers (winerror.h, winnls.h, winbase.h,
//! ctype.h, stdio.h, stdlib.h, limits.h, setjmp.h).

// ── winerror.h ──
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_TOO_MANY_OPEN_FILES: u32 = 4;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_OUTOFMEMORY: u32 = 14;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_FILE_EXISTS: u32 = 80;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_MR_MID_NOT_FOUND: u32 = 317;
pub const ERROR_INVALID_FLAGS: u32 = 1004;
pub const ERROR_NO_UNICODE_TRANSLATION: u32 = 1113;

// ── winnls.h ──
pub const CP_ACP: u32 = 0;
pub const CP_OEMCP: u32 = 1;
pub const CP_MACCP: u32 = 2;
pub const CP_THREAD_ACP: u32 = 3;
pub const CP_KOREAN: u32 = 949;
pub const CP_LATIN1: u32 = 1252;
pub const CP_UTF8: u32 = 65001;
pub const MB_PRECOMPOSED: u32 = 0x0001;
pub const MB_COMPOSITE: u32 = 0x0002;
pub const MB_USEGLYPHCHARS: u32 = 0x0004;
pub const MB_ERR_INVALID_CHARS: u32 = 0x0008;
pub const WC_DISCARDNS: u32 = 0x0010;
pub const WC_SEPCHARS: u32 = 0x0020;
pub const WC_DEFAULTCHAR: u32 = 0x0040;
pub const WC_COMPOSITECHECK: u32 = 0x0200;
pub const WC_NO_BEST_FIT_CHARS: u32 = 0x0400;
/// MAKELCID(MAKELANGID(LANG_KOREAN, SUBLANG_KOREAN), SORT_DEFAULT)
pub const LCID_KOREAN: u32 = 0x0412;

// ── winbase.h: FormatMessage ──
pub const FORMAT_MESSAGE_ALLOCATE_BUFFER: u32 = 0x0000_0100;
pub const FORMAT_MESSAGE_IGNORE_INSERTS: u32 = 0x0000_0200;
pub const FORMAT_MESSAGE_FROM_STRING: u32 = 0x0000_0400;
pub const FORMAT_MESSAGE_FROM_HMODULE: u32 = 0x0000_0800;
pub const FORMAT_MESSAGE_FROM_SYSTEM: u32 = 0x0000_1000;
pub const FORMAT_MESSAGE_ARGUMENT_ARRAY: u32 = 0x0000_2000;
pub const FORMAT_MESSAGE_MAX_WIDTH_MASK: u32 = 0x0000_00FF;
/// winuser.h RT_MESSAGETABLE
pub const RT_MESSAGETABLE: u16 = 11;
/// MESSAGE_RESOURCE_ENTRY.Flags: the text is UTF-16.
pub const MESSAGE_RESOURCE_UNICODE: u16 = 0x0001;

// ── winbase.h / winnt.h: CreateFile ──
pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const FILE_SHARE_READ: u32 = 0x0000_0001;
pub const FILE_SHARE_WRITE: u32 = 0x0000_0002;
pub const CREATE_ALWAYS: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const OPEN_ALWAYS: u32 = 4;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
pub const INVALID_HANDLE_VALUE: u32 = 0xFFFF_FFFF;

// ── ctype.h ──
pub const CT_UPPER: u32 = 0x0001;
pub const CT_LOWER: u32 = 0x0002;
pub const CT_DIGIT: u32 = 0x0004;
pub const CT_SPACE: u32 = 0x0008;
pub const CT_PUNCT: u32 = 0x0010;
pub const CT_CONTROL: u32 = 0x0020;
pub const CT_BLANK: u32 = 0x0040;
pub const CT_HEX: u32 = 0x0080;
pub const CT_LEADBYTE: u32 = 0x8000;
pub const CT_ALPHA: u32 = 0x0100 | CT_UPPER | CT_LOWER;

// ── stdio.h / stdlib.h / limits.h ──
pub const EOF: i32 = -1;
pub const SEEK_SET: u32 = 0;
pub const SEEK_CUR: u32 = 1;
pub const SEEK_END: u32 = 2;
/// sizeof(FILE) (struct _iobuf: 8 words).
pub const FILE_STRUCT_SIZE: u32 = 32;
pub const RAND_MAX: u32 = 0x7FFF;
pub const RAND_MUL: u32 = 214_013;
pub const RAND_ADD: u32 = 2_531_011;
pub const LONG_MAX: i32 = i32::MAX;
pub const LONG_MIN: i32 = i32::MIN;
pub const ULONG_MAX: u32 = u32::MAX;

// ── setjmp.h (ARM): _JBLEN = 11 words. Our layout: r4..r11 at words 0..7, sp at 8, lr at 9, word 10 unused. ──
pub const JB_R4: u32 = 0;
pub const JB_SP: u32 = 8;
pub const JB_LR: u32 = 9;

/// wsprintfW never writes more than 1024 characters (winuser.h documentation).
pub const WSPRINTF_MAX: usize = 1024;
/// Upper bound for scanning NUL-terminated guest strings, so a missing terminator cannot hang the emulator.
pub const MAX_GUEST_STR: usize = 16 * 1024 * 1024;
