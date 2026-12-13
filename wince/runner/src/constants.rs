//! Named constants of the runner. Win32 values are from winnt.h / winbase.h / wingdi.h.

/// winnt.h FILE_ATTRIBUTE_*.
pub const FILE_ATTRIBUTE_READONLY: u32 = 0x0000_0001;
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x0000_0002;
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 0x0000_0004;

/// winnt.h FILE_WRITE_ATTRIBUTES access right.
#[allow(dead_code)] // used on Windows hosts only
pub const FILE_WRITE_ATTRIBUTES: u32 = 0x0000_0100;
/// winbase.h FILE_FLAG_BACKUP_SEMANTICS: needed to open a directory handle.
#[allow(dead_code)] // used on Windows hosts only
pub const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

/// Reserved DOS device names (any extension): opening them on a Windows host reaches a device, not a file.
pub const DOS_DEVICE_NAMES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
/// "COM" / "LPT" followed by one digit (0-9, or superscript 1-3) are devices too.
pub const DOS_PORT_PREFIXES: &[&str] = &["COM", "LPT"];

/// winbase.h GetTimeZoneInformation results.
pub const TIME_ZONE_ID_INVALID: u32 = 0xFFFF_FFFF;
pub const TIME_ZONE_ID_STANDARD: u32 = 1;
pub const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
/// sizeof(TIME_ZONE_INFORMATION): LONG Bias; WCHAR StandardName[32]; SYSTEMTIME StandardDate; LONG StandardBias;
/// WCHAR DaylightName[32]; SYSTEMTIME DaylightDate; LONG DaylightBias.
pub const TZI_BYTES: usize = 172;
pub const TZI_STANDARD_BIAS_OFFSET: usize = 84;
pub const TZI_DAYLIGHT_BIAS_OFFSET: usize = 168;

/// wingdi.h FW_SEMIBOLD: weights at or above it are drawn bold.
pub const FW_SEMIBOLD: i32 = 600;

/// wince_core::abi::ST_INSN_LO / ST_INSN_HI: the retired-instruction counter in the core's state block
/// (the runner does not depend on wince-core directly).
pub const ST_INSN_LO: usize = 20;
pub const ST_INSN_HI: usize = 21;

/// Guest time slice per Emu::step call.
pub const STEP_BUDGET_MS: f64 = 16.0;
/// Longest sleep while every thread is idle (keeps taps, GPS and the wall budget responsive).
pub const MAX_IDLE_SLEEP_MS: f64 = 50.0;
/// How long an injected tap stays down.
pub const TAP_HOLD_MS: f64 = 100.0;
/// NMEA epochs are fed at 1 Hz.
pub const NMEA_PERIOD_MS: f64 = 1000.0;

/// Default wall-clock budget.
pub const DEFAULT_SECONDS: f64 = 30.0;
pub const DEFAULT_FONT: &str = r"C:\Windows\Fonts\malgun.ttf";
pub const FONTS_DIR: &str = r"C:\Windows\Fonts";
pub const STORAGE_FILE: &str = "wince-storage.json";
