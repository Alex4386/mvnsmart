//! Loader constants. PE values are from winnt.h of the Windows CE 5.0 SDK (IMAGE_FILE_MACHINE_ARMNT is from later
//! SDKs); error codes from winerror.h; DLL_* and LOAD_LIBRARY_* from winbase.h/winnt.h; SW_SHOW from winuser.h.
#![allow(dead_code)]

// ── PE headers (winnt.h) ──
/// The GPS Intermediate Driver API DLL, provided only when Config::gps.api is set.
pub const GPSAPI_DLL: &str = "gpsapi.dll";

pub const IMAGE_DOS_SIGNATURE: u16 = 0x5A4D;
pub const IMAGE_NT_SIGNATURE: u32 = 0x0000_4550;
pub const IMAGE_NT_OPTIONAL_HDR32_MAGIC: u16 = 0x10B;
pub const IMAGE_FILE_MACHINE_ARM: u16 = 0x01C0;
pub const IMAGE_FILE_MACHINE_THUMB: u16 = 0x01C2;
pub const IMAGE_FILE_MACHINE_ARMNT: u16 = 0x01C4;
pub const IMAGE_FILE_RELOCS_STRIPPED: u16 = 0x0001;
pub const IMAGE_FILE_DLL: u16 = 0x2000;
pub const IMAGE_SIZEOF_FILE_HEADER: usize = 20;
pub const IMAGE_SIZEOF_SECTION_HEADER: usize = 40;
pub const IMAGE_NUMBEROF_DIRECTORY_ENTRIES: usize = 16;

pub const IMAGE_DIRECTORY_ENTRY_EXPORT: usize = 0;
pub const IMAGE_DIRECTORY_ENTRY_IMPORT: usize = 1;
pub const IMAGE_DIRECTORY_ENTRY_RESOURCE: usize = 2;
pub const IMAGE_DIRECTORY_ENTRY_BASERELOC: usize = 5;

pub const IMAGE_SCN_CNT_CODE: u32 = 0x0000_0020;
pub const IMAGE_SCN_CNT_INITIALIZED_DATA: u32 = 0x0000_0040;
pub const IMAGE_SCN_CNT_UNINITIALIZED_DATA: u32 = 0x0000_0080;
pub const IMAGE_SCN_MEM_DISCARDABLE: u32 = 0x0200_0000;
pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const IMAGE_SCN_MEM_READ: u32 = 0x4000_0000;
pub const IMAGE_SCN_MEM_WRITE: u32 = 0x8000_0000;

pub const IMAGE_REL_BASED_ABSOLUTE: u16 = 0;
pub const IMAGE_REL_BASED_HIGH: u16 = 1;
pub const IMAGE_REL_BASED_LOW: u16 = 2;
pub const IMAGE_REL_BASED_HIGHLOW: u16 = 3;
pub const IMAGE_REL_BASED_HIGHADJ: u16 = 4;
pub const IMAGE_SIZEOF_BASE_RELOCATION: u32 = 8;

pub const IMAGE_ORDINAL_FLAG32: u32 = 0x8000_0000;
pub const IMAGE_SIZEOF_IMPORT_DESCRIPTOR: u32 = 20;
pub const IMAGE_SIZEOF_EXPORT_DIRECTORY: u32 = 40;

pub const IMAGE_RESOURCE_NAME_IS_STRING: u32 = 0x8000_0000;
pub const IMAGE_RESOURCE_DATA_IS_DIRECTORY: u32 = 0x8000_0000;
pub const IMAGE_SIZEOF_RESOURCE_DIRECTORY: u32 = 16;
pub const IMAGE_SIZEOF_RESOURCE_DIRECTORY_ENTRY: u32 = 8;

// ── DllMain reasons (winnt.h) ──
pub const DLL_PROCESS_DETACH: u32 = 0;
pub const DLL_PROCESS_ATTACH: u32 = 1;
pub const DLL_THREAD_ATTACH: u32 = 2;
pub const DLL_THREAD_DETACH: u32 = 3;

// ── LoadLibraryExW flags (winbase.h) ──
pub const DONT_RESOLVE_DLL_REFERENCES: u32 = 0x0000_0001;
pub const LOAD_LIBRARY_AS_DATAFILE: u32 = 0x0000_0002;

/// ShowWindow command passed to WinMain (winuser.h).
pub const SW_SHOW: u32 = 5;

// ── Error codes (winerror.h) ──
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_MOD_NOT_FOUND: u32 = 126;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;
pub const ERROR_BAD_EXE_FORMAT: u32 = 193;
pub const ERROR_DLL_INIT_FAILED: u32 = 1114;
pub const ERROR_RESOURCE_DATA_NOT_FOUND: u32 = 1812;
pub const ERROR_RESOURCE_TYPE_NOT_FOUND: u32 = 1813;
pub const ERROR_RESOURCE_NAME_NOT_FOUND: u32 = 1814;

// ── Guest address space (wince/ARCHITECTURE.md) ──
/// Lowest address an image may occupy (below is the null guard).
pub const IMAGE_MIN_ADDR: u32 = 0x0001_0000;
pub const DLL_REGION_START: u32 = 0x1000_0000;
pub const DLL_REGION_END: u32 = 0x4000_0000;
/// DLL bases are aligned to the allocation granularity.
pub const DLL_ALIGN: u32 = 0x0001_0000;
pub const THUNK_BASE: u32 = 0xF000_0000;
/// Thunks live in [THUNK_BASE, THUNK_LIMIT); the last 64 KiB of the thunk range holds fake HLE module handles.
pub const THUNK_LIMIT: u32 = 0xF00F_0000;
pub const THUNK_STRIDE: u32 = 4;
/// Fake HMODULEs of HLE DLLs: HLE_HANDLE_BASE + index * HLE_HANDLE_STRIDE (never mapped).
pub const HLE_HANDLE_BASE: u32 = 0xF00F_0000;
pub const HLE_HANDLE_STRIDE: u32 = 0x1000;

/// Main thread stack size.
pub const MAIN_STACK_SIZE: u32 = 1 << 20;
/// Directory searched for DLLs after the exe's and the importer's.
pub const WINDOWS_DIR: &str = "\\Windows";
/// Longest forwarder chain followed before giving up.
pub const MAX_FORWARD_DEPTH: u32 = 8;
pub const LOG_SRC: &str = "loader";
