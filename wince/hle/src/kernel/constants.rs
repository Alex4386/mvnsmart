//! Kernel constants. Win32 values are from the Windows CE 5.0 SDK headers (winbase.h, winnt.h, winerror.h, kfuncs.h,
//! pkfuncs.h); emulator layout values follow wince/ARCHITECTURE.md.
#![allow(dead_code)]

// ── Guest address space layout (ARCHITECTURE.md) ──
pub const PAGE: u32 = 0x1000;
// ── GetSystemInfo (winnt.h) ──
pub const PROCESSOR_ARCHITECTURE_ARM: u16 = 5;
pub const PROCESSOR_ARM920: u32 = 2336;
/// ARMv4 and later report level 4.
pub const PROCESSOR_LEVEL_ARM: u16 = 4;
/// lpMinimumApplicationAddress / lpMaximumApplicationAddress of a CE 6 process.
pub const MIN_APP_ADDRESS: u32 = 0x1_0000;
pub const MAX_APP_ADDRESS: u32 = 0x7FFF_FFFF;
/// VirtualAlloc allocation granularity (SYSTEM_INFO.dwAllocationGranularity).
pub const ALLOC_GRANULARITY: u32 = 0x1_0000;
pub const USER_VM_BASE: u32 = 0x0020_0000;
pub const USER_VM_END: u32 = 0x1000_0000;
pub const VIEW_BASE: u32 = 0x4000_0000;
pub const VIEW_END: u32 = 0xF000_0000;
pub const KTRAP_PAGE: u32 = 0xF010_0000;
/// Initial LR of every thread: returning from the thread procedure exits the thread with R0.
pub const THREAD_RETURN: u32 = KTRAP_PAGE;
/// LR of a call_guest callback.
pub const CALLBACK_RETURN: u32 = KTRAP_PAGE + 4;
/// PUserKData page (kfuncs.h: PUserKData = 0xFFFFC800).
pub const KDATA_PAGE: u32 = 0xFFFF_C000;
/// [PUserKData + 0]: lpvTls of the current thread.
pub const KDATA_TLS: u32 = 0xFFFF_C800;
/// [PUserKData + SYSHANDLE_OFFSET(4) + 4 * SH_CURTHREAD(1)]
pub const KDATA_TID: u32 = 0xFFFF_C808;
/// [PUserKData + SYSHANDLE_OFFSET(4) + 4 * SH_CURPROC(2)]
pub const KDATA_PID: u32 = 0xFFFF_C80C;

/// kfuncs.h: SYS_HANDLE_BASE 64, SH_CURTHREAD 1, SH_CURPROC 2.
pub const SYS_HANDLE_BASE: u32 = 64;
pub const SH_CURTHREAD: u32 = 1;
pub const SH_CURPROC: u32 = 2;
/// GetCurrentThread() / GetCurrentProcess() pseudo handles (inline macros in kfuncs.h).
pub const CURRENT_THREAD_HANDLE: u32 = SYS_HANDLE_BASE + SH_CURTHREAD;
pub const CURRENT_PROCESS_HANDLE: u32 = SYS_HANDLE_BASE + SH_CURPROC;

/// The single emulated process id.
pub const PROCESS_ID: u32 = 0x0000_0E42;
/// First handle value (handles step by 4 and are never reused).
pub const FIRST_HANDLE: u32 = 0x0000_1004;
/// First thread id (ids step by 4; disjoint from handle values).
pub const FIRST_TID: u32 = 0x2000_0004;

// ── Scheduler tuning ──
/// Instructions a thread may run before the scheduler switches to the next runnable thread.
pub const QUANTUM_INSNS: u32 = 200_000;
/// Instruction cap per ms of slice budget (10x what the interpreter can do; binds only if the clock is frozen).
pub const SLICE_INSNS_PER_MS: f64 = 1_000_000.0;
/// Maximum nesting of call_guest frames.
pub const MAX_CALLBACK_DEPTH: u32 = 256;
/// Emulated time a guest callback may spend with every thread in a timed wait (the kernel clock is skipped ahead
/// meanwhile) before the kernel declares it deadlocked rather than spinning forever with the host frozen.
pub const CALLBACK_MAX_VIRTUAL_WAIT_MS: f64 = 60_000.0;
/// Consecutive faults at the same address that the fault handler "resolved" before we give up.
pub const MAX_FAULT_REPEAT: u32 = 64;
/// Words scanned on the stack for the crash backtrace.
pub const BACKTRACE_SCAN_WORDS: u32 = 512;
pub const BACKTRACE_MAX: usize = 16;

// ── Threads (winbase.h, CE) ──
pub const DEFAULT_STACK_SIZE: u32 = 0x1_0000;
pub const CREATE_SUSPENDED: u32 = 0x0000_0004;
pub const STACK_SIZE_PARAM_IS_A_RESERVATION: u32 = 0x0001_0000;
pub const STILL_ACTIVE: u32 = 0x0000_0103;
pub const THREAD_PRIORITY_TIME_CRITICAL: i32 = 0;
pub const THREAD_PRIORITY_HIGHEST: i32 = 1;
pub const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 2;
pub const THREAD_PRIORITY_NORMAL: i32 = 3;
pub const THREAD_PRIORITY_BELOW_NORMAL: i32 = 4;
pub const THREAD_PRIORITY_LOWEST: i32 = 5;
pub const THREAD_PRIORITY_ABOVE_IDLE: i32 = 6;
pub const THREAD_PRIORITY_IDLE: i32 = 7;
/// winbase.h: THREAD_PRIORITY_ERROR_RETURN = MAXLONG.
pub const THREAD_PRIORITY_ERROR_RETURN: u32 = 0x7FFF_FFFF;
pub const TLS_MINIMUM_AVAILABLE: u32 = 64;
/// Slots 0..3 are reserved for the system (TLSSLOT_MSGQUEUE, TLSSLOT_RUNTIME, TLSSLOT_KERNEL, ...).
pub const TLS_RESERVED_SLOTS: u32 = 4;
pub const TLS_OUT_OF_INDEXES: u32 = 0xFFFF_FFFF;
/// pkfuncs.h TlsCall types.
pub const TLS_FUNCALLOC: u32 = 0;
pub const TLS_FUNCFREE: u32 = 1;

// ── Waits and sync ──
pub const INFINITE: u32 = 0xFFFF_FFFF;
pub const WAIT_OBJECT_0: u32 = 0;
pub const WAIT_ABANDONED: u32 = 0x80;
pub const WAIT_TIMEOUT: u32 = 0x102;
pub const WAIT_FAILED: u32 = 0xFFFF_FFFF;
pub const MAXIMUM_WAIT_OBJECTS: u32 = 64;
/// kfuncs.h EventModify functions.
pub const EVENT_PULSE: u32 = 1;
pub const EVENT_RESET: u32 = 2;
pub const EVENT_SET: u32 = 3;
/// CE CRITICAL_SECTION: LockCount, OwnerThread, hCrit, needtrap, dwContentions.
pub const CS_LOCK_COUNT: u32 = 0;
pub const CS_OWNER_THREAD: u32 = 4;
pub const CS_HCRIT: u32 = 8;
pub const CS_NEEDTRAP: u32 = 12;
pub const CS_CONTENTIONS: u32 = 16;
pub const CRITICAL_SECTION_SIZE: u32 = 20;

// ── Errors (winerror.h) ──
pub const ERROR_SUCCESS: u32 = 0;
pub const ERROR_INVALID_FUNCTION: u32 = 1;
pub const ERROR_FILE_NOT_FOUND: u32 = 2;
pub const ERROR_ACCESS_DENIED: u32 = 5;
pub const ERROR_INVALID_HANDLE: u32 = 6;
pub const ERROR_NOT_ENOUGH_MEMORY: u32 = 8;
pub const ERROR_OUTOFMEMORY: u32 = 14;
pub const ERROR_INVALID_PARAMETER: u32 = 87;
pub const ERROR_NOT_SUPPORTED: u32 = 50;
/// CTL_CODE(DeviceType, Function, Method, Access) = DeviceType << 16 | Access << 14 | Function << 2 | Method (winioctl.h).
pub const CTL_DEVICE_SHIFT: u32 = 16;
pub const CTL_FUNCTION_SHIFT: u32 = 2;
pub const CTL_FUNCTION_MASK: u32 = 0xFFF;
/// Function codes 0x800-0xFFF are reserved for OEMs/customers.
pub const CTL_FUNCTION_OEM_FIRST: u32 = 0x800;
pub const ERROR_ALREADY_EXISTS: u32 = 183;
pub const ERROR_NOT_OWNER: u32 = 288;
pub const ERROR_TOO_MANY_POSTS: u32 = 298;
pub const ERROR_INVALID_ADDRESS: u32 = 487;
pub const ERROR_FILE_INVALID: u32 = 1006;
pub const ERROR_MAPPED_ALIGNMENT: u32 = 1132;

// ── Virtual memory (winnt.h) ──
pub const MEM_COMMIT: u32 = 0x0000_1000;
pub const MEM_RESERVE: u32 = 0x0000_2000;
pub const MEM_DECOMMIT: u32 = 0x0000_4000;
pub const MEM_RELEASE: u32 = 0x0000_8000;
pub const MEM_FREE: u32 = 0x0001_0000;
pub const MEM_PRIVATE: u32 = 0x0002_0000;
pub const MEM_MAPPED: u32 = 0x0004_0000;
pub const MEM_TOP_DOWN: u32 = 0x0010_0000;
/// CE only: pages are committed on first touch.
pub const MEM_AUTO_COMMIT: u32 = 0x0040_0000;
pub const MEM_IMAGE: u32 = 0x0100_0000;
pub const PAGE_NOACCESS: u32 = 0x01;
pub const PAGE_READONLY: u32 = 0x02;
pub const PAGE_READWRITE: u32 = 0x04;
pub const PAGE_WRITECOPY: u32 = 0x08;
pub const PAGE_EXECUTE: u32 = 0x10;
pub const PAGE_EXECUTE_READ: u32 = 0x20;
pub const PAGE_EXECUTE_READWRITE: u32 = 0x40;
pub const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
pub const PAGE_GUARD: u32 = 0x100;
pub const PAGE_NOCACHE: u32 = 0x200;
/// CE only.
pub const PAGE_PHYSICAL: u32 = 0x400;
/// MEMORY_BASIC_INFORMATION: 7 DWORDs.
pub const MBI_SIZE: u32 = 28;
/// MEMORYSTATUS: 8 DWORDs.
pub const MEMORYSTATUS_SIZE: u32 = 32;
/// Physical memory reported by GlobalMemoryStatus (64 MB device).
pub const TOTAL_PHYS: u32 = 64 << 20;
/// Object store pages reported by GetSystemMemoryDivision (fs::constants::OBJECT_STORE_SIZE / PAGE).
pub const OBJECT_STORE_PAGES: u32 = (32 << 20) / PAGE;
/// SetSystemMemoryDivision results (winbase.h).
pub const SYSMEM_CHANGED: u32 = 0;
pub const SYSMEM_MUSTREBOOT: u32 = 1;
pub const SYSMEM_REBOOTPENDING: u32 = 2;
pub const SYSMEM_FAILED: u32 = 3;

// ── Heaps (winbase.h / winnt.h) ──
pub const LMEM_FIXED: u32 = 0x00;
pub const LMEM_MOVEABLE: u32 = 0x02;
pub const LMEM_ZEROINIT: u32 = 0x40;
pub const LMEM_MODIFY: u32 = 0x80;
pub const HEAP_NO_SERIALIZE: u32 = 0x01;
pub const HEAP_GENERATE_EXCEPTIONS: u32 = 0x04;
pub const HEAP_ZERO_MEMORY: u32 = 0x08;
pub const HEAP_REALLOC_IN_PLACE_ONLY: u32 = 0x10;
/// Reservation of one heap segment (pages are committed on first touch).
pub const HEAP_SEGMENT_SIZE: u32 = 4 << 20;
/// Requests at least this large get a dedicated segment.
pub const HEAP_LARGE_BLOCK: u32 = 1 << 20;

// ── File mappings (winbase.h / winnt.h) ──
pub const INVALID_HANDLE_VALUE: u32 = 0xFFFF_FFFF;
pub const FILE_MAP_COPY: u32 = 0x0001;
pub const FILE_MAP_WRITE: u32 = 0x0002;
pub const FILE_MAP_READ: u32 = 0x0004;
pub const FILE_MAP_ALL_ACCESS: u32 = 0x000F_001F;
pub const GENERIC_READ: u32 = 0x8000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;
pub const CREATE_NEW: u32 = 1;
pub const CREATE_ALWAYS: u32 = 2;
pub const OPEN_EXISTING: u32 = 3;
pub const OPEN_ALWAYS: u32 = 4;
pub const TRUNCATE_EXISTING: u32 = 5;
/// Resident file-backed pages before LRU eviction starts (256 MiB).
pub const MAX_RESIDENT_MAPPED_PAGES: usize = (256 << 20) / PAGE as usize;
/// Pages reclaimed at once when the frame allocator runs dry.
pub const RECLAIM_BATCH: usize = 256;

// ── Exceptions ──
/// excpt.h: EXCEPTION_CONTINUE_SEARCH (filter result).
pub const EXCEPTION_CONTINUE_SEARCH: u32 = 0;
/// excpt.h: EXCEPTION_DISPOSITION ExceptionContinueSearch (language handler result).
pub const EXCEPTION_DISPOSITION_CONTINUE_SEARCH: u32 = 1;

// ── Time ──
/// FILETIME ticks (100 ns) between 1601-01-01 and 1970-01-01.
pub const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;
pub const FILETIME_PER_MS: u64 = 10_000;
/// QueryPerformanceFrequency: the performance counter counts microseconds of the emulator clock.
pub const PERF_COUNTER_HZ: u64 = 1_000_000;
pub const SYSTEMTIME_SIZE: u32 = 16;
/// TIME_ZONE_INFORMATION: Bias, StandardName[32], StandardDate, StandardBias, DaylightName[32], DaylightDate,
/// DaylightBias.
pub const TZI_SIZE: u32 = 172;
pub const TZI_STANDARD_NAME: u32 = 4;
pub const TZI_STANDARD_DATE: u32 = 68;
pub const TZI_STANDARD_BIAS: u32 = 84;
pub const TZI_DAYLIGHT_NAME: u32 = 88;
pub const TZI_DAYLIGHT_DATE: u32 = 152;
pub const TZI_DAYLIGHT_BIAS: u32 = 168;
pub const TZ_NAME_CHARS: usize = 32;
pub const TIME_ZONE_ID_UNKNOWN: u32 = 0;
