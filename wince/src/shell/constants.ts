/** Constants shared by the shell UI. Virtual-key codes follow winuser.h (identical on Windows CE). */

export const VK_BACK = 0x08;
export const VK_TAB = 0x09;
export const VK_RETURN = 0x0d;
export const VK_SHIFT = 0x10;
export const VK_CONTROL = 0x11;
export const VK_MENU = 0x12;
export const VK_ESCAPE = 0x1b;
export const VK_SPACE = 0x20;
export const VK_PRIOR = 0x21;
export const VK_NEXT = 0x22;
export const VK_END = 0x23;
export const VK_HOME = 0x24;
export const VK_LEFT = 0x25;
export const VK_UP = 0x26;
export const VK_RIGHT = 0x27;
export const VK_DOWN = 0x28;
export const VK_INSERT = 0x2d;
export const VK_DELETE = 0x2e;
/** '0'..'9' are 0x30..0x39, 'A'..'Z' are 0x41..0x5A. */
export const VK_0 = 0x30;
export const VK_A = 0x41;
export const VK_F1 = 0x70;
export const VK_F12 = 0x7b;
export const VK_NUMPAD0 = 0x60;
export const VK_MULTIPLY = 0x6a;
export const VK_ADD = 0x6b;
export const VK_SUBTRACT = 0x6d;
export const VK_DECIMAL = 0x6e;
export const VK_DIVIDE = 0x6f;
export const VK_OEM_1 = 0xba; // ;:
export const VK_OEM_PLUS = 0xbb;
export const VK_OEM_COMMA = 0xbc;
export const VK_OEM_MINUS = 0xbd;
export const VK_OEM_PERIOD = 0xbe;
export const VK_OEM_2 = 0xbf; // /?
export const VK_OEM_3 = 0xc0; // `~
export const VK_OEM_4 = 0xdb; // [{
export const VK_OEM_5 = 0xdc; // \|
export const VK_OEM_6 = 0xdd; // ]}
export const VK_OEM_7 = 0xde; // '"

/** Characters TranslateMessage produces for control keys. */
export const CHAR_BACKSPACE = '\b';
export const CHAR_TAB = '\t';
export const CHAR_RETURN = '\r';
export const CHAR_ESCAPE = '\x1b';

/** CE root and storage-card naming: the first card is "\Storage Card", then "\Storage Card2", ... */
export const CE_ROOT = '\\';
export const STORAGE_CARD_BASE = '\\Storage Card';

export const MAX_LOG_LINES = 5000;
export const LOG_SOURCE_SHELL = 'shell';

export const SETTINGS_STORAGE_KEY = 'wince.shell.settings.v1';
export const PROFILES_STORAGE_KEY = 'wince.shell.profiles.v1';
/** A profile at the root of a mounted folder or archive is offered for applying (the runner's name for it). */
export const PROFILE_FILE_NAME = 'wince-profile.json';
/** A profile written as an ES module (shared/profile-script.ts); preferred over the JSON one in the same folder. */
export const PROFILE_SCRIPT_NAME = 'wince-profile.js';
/** Profiles larger than this are not read from a mount. */
export const MAX_PROFILE_BYTES = 1024 * 1024;

/** Screen resolutions offered in Settings. */
export const RESOLUTION_PRESETS: ReadonlyArray<{ id: string; label: string; width: number; height: number }> = [
  { id: 'device-default', label: '320 × 240 (QVGA)', width: 320, height: 240 },
  { id: 'wqvga', label: '480 × 272 (WQVGA)', width: 480, height: 272 },
  { id: 'wvga-portrait', label: '480 × 800 (WVGA portrait)', width: 480, height: 800 },
  { id: 'wvga', label: '800 × 480 (WVGA)', width: 800, height: 480 },
];
export const RESOLUTION_CUSTOM = 'custom';
export const MIN_SCREEN_DIM = 64;
export const MAX_SCREEN_DIM = 2048;

/** COM ports offered for GPS in Settings (CE device names carry the colon). */
export const COM_PORTS = ['COM1:', 'COM2:', 'COM3:', 'COM4:', 'COM5:', 'COM6:', 'COM7:', 'COM8:', 'COM9:'];
/** Device names offered for GPS outputs (any "XXXn:" stream-driver name is accepted). */
export const GPS_DEVICE_SUGGESTIONS = [...COM_PORTS, 'GPD0:'];
export const GPS_PROTOCOLS = ['nmea', 'sirf', 'ubx'] as const;
export const GPS_PROTOCOL_LABELS: Record<(typeof GPS_PROTOCOLS)[number], string> = {
  nmea: 'NMEA 0183',
  sirf: 'SiRF binary',
  ubx: 'u-blox UBX',
};
export const NMEA_SENTENCES = ['RMC', 'GGA', 'GSA', 'GSV', 'VTG', 'ZDA'] as const;

export const REGISTRY_HIVES = ['HKEY_LOCAL_MACHINE', 'HKEY_CURRENT_USER', 'HKEY_CLASSES_ROOT', 'HKEY_USERS'];
export const REG_TYPES = ['REG_SZ', 'REG_DWORD', 'REG_BINARY', 'REG_MULTI_SZ'] as const;
export const U32_MAX = 0xffffffff;

/** CE waveOutSetVolume: low word = left channel, high word = right channel, 0xFFFF = full. */
export const WAVE_VOLUME_CHANNEL_MAX = 0xffff;
/** Lowest sample rate AudioContext.createBuffer must accept; slower waveOut streams are repeated up to it. */
export const WAVE_MIN_RATE = 3000;
/** How far ahead a waveOut stream starts after an underrun, so the following buffers join without gaps. */
export const WAVE_START_LEAD_S = 0.05;
/**
 * Events that grant user activation (HTML spec): a touch counts on its release (pointerup/touchend/click), a mouse
 * on the press. Audio and Safari's location prompt start only inside one of these.
 */
/** A gesture's AudioContext.resume() that has not settled by then counts as failed (the next gesture replaces the context). */
export const AUDIO_RESUME_TIMEOUT_MS = 1500;

export const USER_ACTIVATION_EVENTS = ['pointerdown', 'pointerup', 'touchend', 'click', 'keydown'] as const;

/** Fixed integer zooms, 'fit' (largest integer scale that fits) and 'fill' (fractional: fills the area). */
export const ZOOM_OPTIONS = ['1', '2', '3', 'fit', 'fill'] as const;
export type ZoomOption = (typeof ZOOM_OPTIONS)[number];
export const ZOOM_LABELS: Partial<Record<ZoomOption, string>> = { fit: 'Fit to window (integer)', fill: 'Fit screen' };

