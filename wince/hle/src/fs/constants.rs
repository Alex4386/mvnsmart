//! Constants for the fs module. Values from the Windows CE 5.0 SDK headers (winbase.h, winnt.h, winerror.h,
//! winreg.h, mmsystem.h, winsock.h, projects.h).
#![allow(dead_code)]

// ── winnt.h: file attributes ──
pub const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
pub const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x0000_0020;
pub const FILE_ATTRIBUTE_INROM: u32 = 0x0000_0040;
pub const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;
/// On CE, mount points (storage cards) are reported as directories with this bit.
pub const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x0000_0100;
pub const FILE_ATTRIBUTE_COMPRESSED: u32 = 0x0000_0800;
/// Attributes SetFileAttributesW may change.
pub const SETTABLE_ATTRIBUTES: u32 = FILE_ATTRIBUTE_READONLY
    | FILE_ATTRIBUTE_HIDDEN
    | FILE_ATTRIBUTE_SYSTEM
    | FILE_ATTRIBUTE_ARCHIVE
    | FILE_ATTRIBUTE_TEMPORARY;
pub const INVALID_FILE_ATTRIBUTES: u32 = 0xFFFF_FFFF;

// ── winnt.h / winbase.h: access, dispositions, seeking ──
pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const CREATE_NEW: u32 = 1;
pub const CREATE_ALWAYS: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const OPEN_ALWAYS: u32 = 4;
pub const TRUNCATE_EXISTING: u32 = 5;
pub const FILE_BEGIN: u32 = 0;
pub const FILE_CURRENT: u32 = 1;
pub const FILE_END: u32 = 2;
pub const INVALID_HANDLE_VALUE: u32 = 0xFFFF_FFFF;
pub const INVALID_SET_FILE_POINTER: u32 = 0xFFFF_FFFF;
pub const INVALID_FILE_SIZE: u32 = 0xFFFF_FFFF;
pub const MAX_PATH: usize = 260;
pub const MAXDWORD: u32 = 0xFFFF_FFFF;

// ── winerror.h ──
pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_PATH_NOT_FOUND: u32 = 3;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_SAME_DEVICE: u32 = 17;
pub const ERROR_NO_MORE_FILES: u32 = 18;
pub const ERROR_SHARING_VIOLATION: u32 = 32;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
pub const ERROR_FILE_EXISTS: u32 = 80;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_INVALID_FUNCTION: u32 = 1;
pub const ERROR_PROC_NOT_FOUND: u32 = 127;
pub const ERROR_DEVICE_IN_USE: u32 = 2404;
/// Stream device names: a three-letter prefix and an index 0..=9 ("COM1:").
pub const DEVICE_PREFIX_LEN: usize = 3;
pub const DEVICE_INDEX_MAX: u32 = 9;
pub const ERROR_DISK_FULL: u32 = 112;
pub const ERROR_INSUFFICIENT_BUFFER: u32 = 122;
pub const ERROR_INVALID_NAME: u32 = 123;
pub const ERROR_NEGATIVE_SEEK: u32 = 131;
pub const ERROR_DIR_NOT_EMPTY: u32 = 145;
pub const ERROR_DIRECTORY: u32 = 267;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_MORE_DATA: u32 = 234;
pub const ERROR_NO_MORE_ITEMS: u32 = 259;
pub const ERROR_KEY_DELETED: u32 = 1018;

// ── Struct sizes (CE layouts) ──
/// WIN32_FIND_DATAW on CE: attrs, 3 FILETIMEs, nFileSizeHigh, nFileSizeLow, dwOID, cFileName[MAX_PATH].
/// CE has no dwReserved0/1 and no cAlternateFileName.
pub const FIND_DATA_SIZE: usize = 4 + 3 * 8 + 4 + 4 + 4 + MAX_PATH * 2;
pub const FIND_DATA_NAME_OFFSET: usize = 40;
/// BY_HANDLE_FILE_INFORMATION on CE (ends with dwOID).
pub const BY_HANDLE_INFO_SIZE: usize = 4 + 3 * 8 + 6 * 4 + 4;
/// Reported as dwVolumeSerialNumber.
pub const VOLUME_SERIAL: u32 = 0x4345_3530;

// ── Object store sizes reported by GetStoreInformation / GetDiskFreeSpaceExW ──
pub const OBJECT_STORE_SIZE: u64 = 32 * 1024 * 1024;
/// Characters FAT and the CE object store reject in a file name (besides control characters).
pub const INVALID_NAME_CHARS: &[char] = &['*', '?', '<', '>', '|', '"', ':'];
/// The host does not report free space on mounts; this is what we claim.
pub const HOST_VOLUME_TOTAL: u64 = 8 * 1024 * 1024 * 1024;
pub const HOST_VOLUME_FREE: u64 = 4 * 1024 * 1024 * 1024;

/// FILETIME of the Unix epoch, in ms (100 ns units / 10_000).
pub const FILETIME_UNIX_EPOCH_MS: f64 = 11_644_473_600_000.0;

// ── winreg.h ──
pub const HKEY_CLASSES_ROOT: u32 = 0x8000_0000;
pub const HKEY_CURRENT_USER: u32 = 0x8000_0001;
pub const HKEY_LOCAL_MACHINE: u32 = 0x8000_0002;
pub const HKEY_USERS: u32 = 0x8000_0003;
pub const REG_NONE: u32 = 0;
pub const REG_SZ: u32 = 1;
pub const REG_EXPAND_SZ: u32 = 2;
pub const REG_BINARY: u32 = 3;
pub const REG_DWORD: u32 = 4;
pub const REG_DWORD_BIG_ENDIAN: u32 = 5;
pub const REG_LINK: u32 = 6;
pub const REG_MULTI_SZ: u32 = 7;
pub const REG_CREATED_NEW_KEY: u32 = 1;
pub const REG_OPENED_EXISTING_KEY: u32 = 2;
/// Our HKEY values for opened keys: REG_HANDLE_BASE + 4*n (never collide with the predefined 0x8000000x).
pub const REG_HANDLE_BASE: u32 = 0x00E0_0004;
/// Platform storage key of the persisted hive.
pub const REGISTRY_STORAGE_KEY: &str = "registry";
/// Minimum ms between two hive writes triggered from registry calls.
pub const REGISTRY_FLUSH_DEBOUNCE_MS: f64 = 1000.0;
/// Longest key name (chars) CE allows.
pub const MAX_KEY_NAME: usize = 255;

// ── winbase.h: serial ──
pub const EV_RXCHAR: u32 = 0x0001;
pub const EV_RXFLAG: u32 = 0x0002;
pub const EV_TXEMPTY: u32 = 0x0004;
/// ClearCommError: input buffer overflow (winbase.h CE_RXOVER).
pub const CE_RXOVER: u32 = 0x0001;
/// DCB byte offsets (CE DCB: DCBlength, BaudRate, bitfield DWORD, wReserved, XonLim, XoffLim, ByteSize, Parity,
/// StopBits, XonChar, XoffChar, ErrorChar, EofChar, EvtChar, wReserved1).
pub const DCB_OFF_BYTESIZE: usize = 18;
pub const DCB_OFF_PARITY: usize = 19;
pub const DCB_OFF_STOPBITS: usize = 20;
pub const DCB_OFF_XONCHAR: usize = 21;
pub const DCB_OFF_XOFFCHAR: usize = 22;
pub const DCB_OFF_EVTCHAR: usize = 25;
/// ASCII DC1/DC3, the default XON/XOFF characters.
pub const ASCII_XON: u8 = 0x11;
pub const ASCII_XOFF: u8 = 0x13;
pub const DEFAULT_BYTESIZE: u8 = 8;
pub const PURGE_TXABORT: u32 = 0x0001;
pub const PURGE_RXABORT: u32 = 0x0002;
pub const PURGE_TXCLEAR: u32 = 0x0004;
pub const PURGE_RXCLEAR: u32 = 0x0008;
pub const MS_CTS_ON: u32 = 0x0010;
pub const MS_DSR_ON: u32 = 0x0020;
pub const MS_RLSD_ON: u32 = 0x0080;
pub const CBR_4800: u32 = 4800;
pub const NOPARITY: u8 = 0;
pub const ONESTOPBIT: u8 = 0;
/// DCB bitfield: fBinary (bit 0).
pub const DCB_FBINARY: u32 = 0x0000_0001;
pub const DCB_SIZE: usize = 28;
pub const COMMTIMEOUTS_SIZE: usize = 20;
pub const COMSTAT_SIZE: usize = 12;
/// Bytes kept for the GPS stream; a reader that falls further behind loses the oldest data (overrun).
pub const GPS_RING_CAPACITY: usize = 64 * 1024;

// ── mmsystem.h: PlaySound ──
pub const SND_SYNC: u32 = 0x0000;
pub const SND_ASYNC: u32 = 0x0001;
pub const SND_NODEFAULT: u32 = 0x0002;
pub const SND_MEMORY: u32 = 0x0004;
pub const SND_LOOP: u32 = 0x0008;
pub const SND_NOSTOP: u32 = 0x0010;
pub const SND_PURGE: u32 = 0x0040;
pub const SND_FILENAME: u32 = 0x0002_0000;
/// SND_RESOURCE is 0x00040004 (includes SND_MEMORY); this is its distinguishing bit.
pub const SND_RESOURCE_BIT: u32 = 0x0004_0000;
pub const MMSYSERR_NOERROR: u32 = 0;
pub const MMSYSERR_ERROR: u32 = 1;
pub const MMSYSERR_BADDEVICEID: u32 = 2;
pub const MMSYSERR_INVALHANDLE: u32 = 5;
pub const MMSYSERR_NOMEM: u32 = 7;
pub const MMSYSERR_NOTSUPPORTED: u32 = 8;
pub const MMSYSERR_BADERRNUM: u32 = 9;
pub const MMSYSERR_INVALFLAG: u32 = 10;
pub const MMSYSERR_INVALPARAM: u32 = 11;
pub const WAVE_VOLUME_MAX: u32 = 0xFFFF_FFFF;
/// Largest SND_MEMORY image we accept from a RIFF header (guards against garbage sizes).
pub const MAX_SOUND_BYTES: usize = 64 * 1024 * 1024;

// ── mmsystem.h: waveOut ──
pub const WAVERR_BADFORMAT: u32 = 32;
pub const WAVERR_STILLPLAYING: u32 = 33;
pub const WAVERR_UNPREPARED: u32 = 34;
/// uDeviceID that picks the wave mapper (which converts compressed formats through ACM).
pub const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
pub const WAVE_FORMAT_QUERY: u32 = 0x0001;
pub const WAVE_MAPPED: u32 = 0x0004;
pub const CALLBACK_TYPEMASK: u32 = 0x0007_0000;
pub const CALLBACK_NULL: u32 = 0x0000_0000;
pub const CALLBACK_WINDOW: u32 = 0x0001_0000;
/// CALLBACK_THREAD (= CALLBACK_TASK): dwCallback is a thread id.
pub const CALLBACK_THREAD: u32 = 0x0002_0000;
pub const CALLBACK_FUNCTION: u32 = 0x0003_0000;
pub const CALLBACK_EVENT: u32 = 0x0005_0000;
/// MM_WOM_OPEN/CLOSE/DONE; WOM_* (the waveOutProc uMsg values) are the same numbers.
pub const MM_WOM_OPEN: u32 = 0x3BB;
pub const MM_WOM_CLOSE: u32 = 0x3BC;
pub const MM_WOM_DONE: u32 = 0x3BD;
/// WAVEHDR: lpData, dwBufferLength, dwBytesRecorded, dwUser, dwFlags, dwLoops, lpNext, reserved.
pub const WAVEHDR_SIZE: u32 = 32;
pub const WAVEHDR_DATA: u32 = 0;
pub const WAVEHDR_LENGTH: u32 = 4;
pub const WAVEHDR_FLAGS: u32 = 16;
pub const WAVEHDR_LOOPS: u32 = 20;
pub const WHDR_DONE: u32 = 0x01;
pub const WHDR_PREPARED: u32 = 0x02;
pub const WHDR_BEGINLOOP: u32 = 0x04;
pub const WHDR_ENDLOOP: u32 = 0x08;
pub const WHDR_INQUEUE: u32 = 0x10;
/// How far ahead of the emulator clock queued waveOut audio is sent to the host stream (ms).
pub const FEED_AHEAD_MS: f64 = 2000.0;
/// MMTIME: wType, then a union (DWORD for TIME_MS/SAMPLES/BYTES); 12 bytes in all.
pub const MMTIME_SIZE: u32 = 12;
pub const TIME_MS: u32 = 0x01;
pub const TIME_SAMPLES: u32 = 0x02;
pub const TIME_BYTES: u32 = 0x04;
/// WAVEOUTCAPSW: wMid, wPid, vDriverVersion, szPname[MAXPNAMELEN], dwFormats, wChannels, wReserved1, dwSupport.
pub const WAVEOUTCAPS_SIZE: usize = 84;
pub const MAXPNAMELEN: usize = 32;
pub const MM_MICROSOFT: u16 = 1;
/// WAVE_FORMAT_1M08 ... WAVE_FORMAT_4S16: every 11/22/44 kHz, mono/stereo, 8/16-bit combination.
pub const WAVE_FORMATS_ALL_STANDARD: u32 = 0x0FFF;
pub const WAVECAPS_VOLUME: u32 = 0x0004;
pub const WAVE_OUT_DRIVER_VERSION: u32 = 0x0100;
pub const WAVE_OUT_DEVICE_NAME: &str = "Audio Output";
/// MAXERRORLENGTH: waveOutGetErrorText texts fit in this many WCHARs with the terminator.
pub const MAXERRORLENGTH: usize = 256;

// ── mmreg.h: wave format tags ──
pub const WAVE_FORMAT_PCM: u16 = 0x0001;
pub const WAVE_FORMAT_ADPCM: u16 = 0x0002;
pub const WAVE_FORMAT_IMA_ADPCM: u16 = 0x0011;

// ── winsock.h ──
pub const WSADESCRIPTION_LEN: usize = 256;
pub const WSASYS_STATUS_LEN: usize = 128;
/// wVersion, wHighVersion, szDescription[257], szSystemStatus[129], iMaxSockets, iMaxUdpDg, (pad), lpVendorInfo.
pub const WSADATA_OFF_DESC: u32 = 4;
pub const WSADATA_OFF_STATUS: u32 = WSADATA_OFF_DESC + WSADESCRIPTION_LEN as u32 + 1;
pub const WSADATA_OFF_MAXSOCK: u32 = WSADATA_OFF_STATUS + WSASYS_STATUS_LEN as u32 + 1;
pub const WSADATA_OFF_MAXUDP: u32 = WSADATA_OFF_MAXSOCK + 2;
pub const WSADATA_OFF_VENDOR: u32 = (WSADATA_OFF_MAXUDP + 2 + 3) & !3;
pub const WSA_HIGH_VERSION: u32 = 0x0202;
pub const WSA_MAX_SOCKETS: u32 = 100;
pub const WSA_MAX_UDP_DG: u32 = 65467;
pub const WSAEFAULT: u32 = 10014;
pub const WSAVERNOTSUPPORTED: u32 = 10092;
pub const WSANOTINITIALISED: u32 = 10093;
pub const SOCKET_ERROR: u32 = 0xFFFF_FFFF;

/// Directories of the in-memory root.
pub const ROOT_DIRS: &[&str] = &["Windows", "Temp", "My Documents", "Program Files"];
pub const TEMP_PATH: &str = "\\Temp\\";
