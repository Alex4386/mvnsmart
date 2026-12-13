//! wasm32: plugin host DLLs (wince_hle::host_dll) implemented by JS. A plugin export call becomes the `host_call`
//! import; while it runs, JS reads and writes guest memory through `wce_guest_read` / `wce_guest_write`.

use crate::wasm_api::{bytes, bytes_mut};
use std::cell::Cell;
use std::ffi::c_char;
use wince_hle::host_dll::{GuestMem, HOST_CALL_ARGS, HostCallResult, HostDlls};

/// `host_call` result: the export is not implemented.
const CALL_MISSING: i32 = -1;
/// `host_call` result: out[0] is the return value, and out[1] the last error.
const CALL_SET_ERROR: i32 = 1;

#[link(wasm_import_module = "wce_host")]
unsafe extern "C" {
    /// args: HOST_CALL_ARGS u32 words. out: 2 u32 words (return value, last error).
    #[link_name = "host_call"]
    fn host_call(dll_ptr: *const c_char, dll_len: usize, name_ptr: *const c_char, name_len: usize, args: *const u32, out: *mut u32) -> i32;
}

type ActiveMem = *mut (dyn GuestMem + 'static);

thread_local! {
    /// Guest memory of the plugin call in progress (None outside one).
    static ACTIVE: Cell<Option<ActiveMem>> = const { Cell::new(None) };
}

/// Clears (restores) the active guest memory on every exit path.
struct Restore(Option<ActiveMem>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.with(|a| a.set(self.0));
    }
}

pub struct WasmHostDlls;

impl HostDlls for WasmHostDlls {
    fn call(&mut self, dll: &str, name: &str, args: &[u32; HOST_CALL_ARGS], mem: &mut dyn GuestMem) -> Option<HostCallResult> {
        let raw: *mut (dyn GuestMem + '_) = mem;
        // SAFETY: the pointer is only dereferenced through ACTIVE while this call is on the stack; Restore removes it
        // before `mem`'s borrow ends.
        let raw: ActiveMem = unsafe { std::mem::transmute(raw) };
        let _restore = Restore(ACTIVE.with(|a| a.replace(Some(raw))));
        let mut out = [0u32; 2];
        let r = unsafe { host_call(dll.as_ptr().cast(), dll.len(), name.as_ptr().cast(), name.len(), args.as_ptr(), out.as_mut_ptr()) };
        match r {
            CALL_MISSING => None,
            CALL_SET_ERROR => Some(HostCallResult { ret: out[0], last_error: Some(out[1]) }),
            _ => Some(HostCallResult { ret: out[0], last_error: None }),
        }
    }
}

fn with_active(f: impl FnOnce(&mut dyn GuestMem) -> bool) -> i32 {
    match ACTIVE.with(|a| a.take()) {
        Some(p) => {
            let _restore = Restore(Some(p));
            // SAFETY: see WasmHostDlls::call. Taking it out of ACTIVE keeps a nested call from aliasing it.
            f(unsafe { &mut *p }) as i32
        }
        None => 0,
    }
}

/// Copies `len` guest bytes at `addr` to wasm memory at `ptr`. 1 = done, 0 = unmapped, or no plugin call running.
#[unsafe(no_mangle)]
pub extern "C" fn wce_guest_read(addr: u32, ptr: u32, len: u32) -> i32 {
    let Some(out) = bytes_mut(ptr, len) else { return 0 };
    with_active(|m| m.read(addr, out))
}

/// Copies `len` bytes at `ptr` in wasm memory to the guest at `addr`. 1 = done, 0 = unmapped or read-only, or no
/// plugin call running.
#[unsafe(no_mangle)]
pub extern "C" fn wce_guest_write(addr: u32, ptr: u32, len: u32) -> i32 {
    let Some(data) = bytes(ptr, len) else { return 0 };
    with_active(|m| m.write(addr, data))
}
