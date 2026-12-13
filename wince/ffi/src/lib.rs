//! wince-ffi: the embeddable emulator.
//! - Native: C API `wce_emu_*` with a `WcePlatform` callback table (include/wince.h).
//! - wasm32: the same entry points exported to JS with (ptr, len) arguments, the Platform implemented by imports
//!   from module "wce_host" (see wince/src/host), plus `wce_alloc`/`wce_free`.
//!
//! The release profile uses panic=abort, so nothing here may panic on external data: every pointer, length, UTF-8
//! string and JSON document from the host is validated.

pub mod codec;
/// The EmulatorConfig JSON parser lives in wince-hle so native front ends share it.
pub use wince_hle::config_json as config;
pub mod constants;
pub mod cplatform;
pub mod ops;

#[cfg(not(target_arch = "wasm32"))]
pub mod capi;

#[cfg(target_arch = "wasm32")]
pub mod wasm_api;
#[cfg(target_arch = "wasm32")]
pub mod wasm_host;
#[cfg(target_arch = "wasm32")]
pub mod wasm_hostdll;

#[cfg(not(target_arch = "wasm32"))]
pub use capi::WceEmu;
pub use config::parse_config;
pub use cplatform::{CPlatform, WcePlatform};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_adv;
