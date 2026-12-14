//! The emulator instance. All state lives here; module logic is free functions over `&mut Emu`
//! (module state structs hold data only), which keeps cross-module calls free of borrow conflicts.
//! Owner: frozen contract (integration may extend `step`).

use crate::api::{self, ApiTable};
use crate::platform::{LogLevel, Platform};
use crate::{crt, fs, gps, gwes, kernel, loader};
use wince_core::Core;

/// Registry value to create before the program starts.
#[derive(Clone, Debug, PartialEq)]
pub struct RegSeed {
    /// "HKEY_LOCAL_MACHINE\\SOFTWARE\\X"
    pub key: String,
    pub value: String,
    pub data: RegSeedData,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RegSeedData {
    Sz(String),
    Dword(u32),
    Binary(Vec<u8>),
    MultiSz(Vec<String>),
}

/// SPI_GETOEMINFO when the device profile does not give one.
pub const DEFAULT_OEM_INFO: &str = "Windows CE Device";

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub screen_width: u32,
    pub screen_height: u32,
    pub registry_seed: Vec<RegSeed>,
    /// GPS outputs (serial devices and their protocols) and the GPSID API.
    pub gps: gps::GpsConfig,
    /// Log every HLE call (slow).
    pub trace_api: bool,
    /// OEM DLLs of the device (host_dll.rs).
    pub host_dlls: Vec<crate::host_dll::HostDll>,
    /// Binary patches applied to module images as they load (patch.rs).
    pub patches: Vec<crate::patch::BinPatch>,
    /// SystemParametersInfo(SPI_GETOEMINFO): the device's OEM/model string, which some programs check.
    pub oem_info: String,
}

impl Default for Config {
    fn default() -> Self {
        Config { screen_width: 320, screen_height: 240, registry_seed: Vec::new(), gps: gps::GpsConfig::default(), trace_api: false, host_dlls: Vec::new(), patches: Vec::new(), oem_info: DEFAULT_OEM_INFO.to_string() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerAction {
    Down,
    Move,
    Up,
}

/// Input from the host, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Pointer { action: PointerAction, x: i32, y: i32 },
    Key { down: bool, vk: u32, ch: Option<char> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepResult {
    /// More work is ready; call step again soon.
    Busy,
    /// Every thread is blocked; call again after input, GPS data, or at `next_wake_ms`.
    Idle,
    /// The process ended (or none is running).
    Exited,
}

/// An entry of a guest directory listing (for the host's file browser).
#[derive(Clone, Debug, PartialEq)]
pub struct DirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub mtime_ms: f64,
}

pub struct Emu {
    pub core: Core,
    pub plat: Box<dyn Platform>,
    pub cfg: Config,
    pub api: ApiTable,
    pub loader: loader::LoaderState,
    pub kernel: kernel::KernelState,
    pub fs: fs::FsState,
    pub user: gwes::user::UserState,
    pub gdi: gwes::gdi::GdiState,
    pub crt: crt::CrtState,
    pub gps: gps::GpsState,
    /// Runs plugin-form Config::host_dlls exports (None: they fail with ERROR_PROC_NOT_FOUND).
    pub host_dlls: Option<Box<dyn crate::host_dll::HostDlls>>,
}

impl Emu {
    pub fn new(plat: Box<dyn Platform>, cfg: Config) -> Emu {
        let mut api = ApiTable::default();
        api::register_all(&mut api);
        let host_names = crate::host_dll::register(&mut api, &cfg.host_dlls);
        let mut emu = Emu {
            core: Core::new(),
            plat,
            cfg,
            api,
            loader: Default::default(),
            kernel: Default::default(),
            fs: Default::default(),
            user: Default::default(),
            gdi: Default::default(),
            crt: Default::default(),
            gps: Default::default(),
            host_dlls: None,
        };
        emu.loader.host_dlls = host_names;
        kernel::init(&mut emu);
        loader::init(&mut emu);
        crt::init(&mut emu);
        fs::init(&mut emu);
        crate::host_dll::install_images(&mut emu);
        gwes::gdi::init(&mut emu);
        gwes::user::init(&mut emu);
        emu
    }

    /// Installs the implementation of the plugin-form host DLLs.
    pub fn set_host_dlls(&mut self, host: Box<dyn crate::host_dll::HostDlls>) {
        self.host_dlls = Some(host);
    }

    pub fn log(&mut self, level: LogLevel, source: &str, msg: &str) {
        self.plat.log(level, source, msg);
    }

    /// Makes host mount `host_mount` visible at `ce_path` (e.g. "\\Storage Card").
    pub fn mount(&mut self, ce_path: &str, host_mount: u32) -> bool {
        fs::mount(self, ce_path, host_mount)
    }

    pub fn unmount(&mut self, ce_path: &str) -> bool {
        fs::unmount(self, ce_path)
    }

    /// Loads the exe and its DLLs and starts the main thread.
    pub fn run_exe(&mut self, exe_path: &str, cmdline: &str) -> Result<(), String> {
        loader::load_process(self, exe_path, cmdline).map(|_| ())
    }

    /// Runs guest code for about `budget_ms`, fires timers and presents the screen.
    pub fn step(&mut self, budget_ms: f64) -> StepResult {
        let now = self.plat.now_ms();
        gwes::user::tick(self, now);
        fs::audio_tick(self, now);
        let r = kernel::run_slice(self, budget_ms);
        gwes::gdi::present(self);
        r
    }

    /// Monotonic ms (Platform::now_ms clock) at which a blocked thread or timer next needs service; f64::INFINITY if none.
    pub fn next_wake_ms(&mut self) -> f64 {
        let k = kernel::next_wake_ms(self);
        let u = gwes::user::next_timer_ms(self);
        k.min(u).min(fs::audio_next_wake_ms(self))
    }

    pub fn input(&mut self, ev: InputEvent) {
        gwes::user::inject_input(self, ev);
    }

    /// Receiver bytes (e.g. recorded NMEA) delivered as is to every NMEA GPS output.
    pub fn push_gps(&mut self, data: &[u8]) {
        gps::push_raw(self, data);
    }

    /// This second's position fix (or `gps::Fix::none`): encoded for every GPS output and reported through GPSID.
    pub fn set_gps_fix(&mut self, fix: gps::Fix) {
        gps::set_fix(self, fix);
    }

    pub fn list_dir(&mut self, ce_path: &str) -> Option<Vec<DirEntry>> {
        fs::list(self, ce_path)
    }

    /// Terminates the running process.
    pub fn stop(&mut self) {
        kernel::exit_process(self, 0);
    }
}
