//! wince-ffi: the embeddable emulator.
//! - Native: C API `wce_emu_*` with a `WcePlatform` callback table (include/wince.h).
//! - wasm32: the same entry points exported to JS, with the Platform implemented by imports from module "wce_host"
//!   (see wince/src/host).
//! Owner: ffi agent.
