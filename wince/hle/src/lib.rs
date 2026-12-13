//! wince-hle: Windows CE 5.0 userland (HLE) on top of the wince-core ARM interpreter.
//! See wince/ARCHITECTURE.md. Module ownership: wince/docs/api-owners.md.

pub mod api;
pub mod config_json;
pub mod crt;
pub mod device_profile;
pub mod emu;
pub mod fs;
pub mod gps;
pub mod gwes;
pub mod host_dll;
pub mod kernel;
pub mod loader;
pub mod mem;
pub mod patch;
pub mod platform;
pub mod testing;

pub use emu::{Config, DirEntry, Emu, InputEvent, PointerAction, StepResult};
pub use platform::Platform;

#[cfg(test)]
mod tests_host_dll;
