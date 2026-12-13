//! Kernel: threads, scheduler and HLE trap dispatch, handles, heap and virtual memory, file mappings, sync, time.
//! Owner: kernel agent. The pub signatures in this file are the contract other modules call: keep them.
//! Add submodules freely (sched.rs, threads.rs, heap.rs, vm.rs, mapping.rs, sync.rs, time.rs, handles.rs, ...).

use crate::api::ApiTable;
use crate::emu::{Emu, StepResult};
use std::any::Any;

pub type ThreadId = u32;

/// All kernel state. Fields are private to the kernel module except where noted.
#[derive(Default)]
pub struct KernelState {
    /// Set by `mem` accessors when an HLE implementation touched unmapped guest memory.
    /// The trap handler turns it into an access-violation crash after the API returns.
    pub pending_fault: Option<u32>,
}

/// Anything a HANDLE refers to. Objects from other modules (fs files, find handles, serial ports) implement it too.
pub trait KernelObject: Any {
    fn kind(&self) -> &'static str;
    /// Waitable objects return true here and implement `is_signaled`/`acquire`.
    fn waitable(&self) -> bool {
        false
    }
    fn is_signaled(&self, _tid: ThreadId) -> bool {
        false
    }
    /// Called once when a wait on this object is satisfied (auto-reset events, mutex ownership, semaphore count).
    fn acquire(&mut self, _tid: ThreadId) {}
    /// Called after the last handle is closed, with the object already removed from the table.
    fn on_close(self: Box<Self>, _emu: &mut Emu) {}
}

/// Maps the KData page and the kernel trap page. Called once by Emu::new.
pub fn init(emu: &mut Emu) {
    let _ = emu;
}

/// Registers the kernel's coredll APIs (docs/api-ownership.md, "kernel/sys").
pub fn register(t: &mut ApiTable) {
    let _ = t;
}

/// Runs guest threads for about `budget_ms` of wall time.
pub fn run_slice(emu: &mut Emu, budget_ms: f64) -> StepResult {
    let _ = (emu, budget_ms);
    todo!("kernel::run_slice")
}

/// Earliest Platform::now_ms() time at which a blocked thread's timeout expires; f64::INFINITY if none.
pub fn next_wake_ms(emu: &mut Emu) -> f64 {
    let _ = emu;
    todo!("kernel::next_wake_ms")
}

/// Synchronously runs guest code at `addr` (Thumb if bit 0) with `args` (R0..R3, then the stack) on the current
/// thread and returns R0. Nests. Used for WndProcs, DllMain, qsort comparators, EnumFontFamilies callbacks, ...
pub fn call_guest(emu: &mut Emu, addr: u32, args: &[u32]) -> u32 {
    let _ = (emu, addr, args);
    todo!("kernel::call_guest")
}

/// Creates a thread starting at `entry` with `args` in R0..R3. Returning from `entry` exits the thread with R0.
/// If no thread has run yet, the first created thread becomes the current thread even while suspended, so the
/// loader can call_guest DllMain on it before resuming it.
pub fn create_thread(emu: &mut Emu, entry: u32, args: &[u32], stack_size: u32, suspended: bool) -> ThreadId {
    let _ = (emu, entry, args, stack_size, suspended);
    todo!("kernel::create_thread")
}

/// ResumeThread semantics (decrements the suspend count).
pub fn resume_thread(emu: &mut Emu, tid: ThreadId) {
    let _ = (emu, tid);
    todo!("kernel::resume_thread")
}

pub fn current_thread(emu: &Emu) -> ThreadId {
    let _ = emu;
    todo!("kernel::current_thread")
}

/// The HANDLE of a thread (for the loader and for GetCurrentThread-style needs).
pub fn thread_handle(emu: &Emu, tid: ThreadId) -> u32 {
    let _ = (emu, tid);
    todo!("kernel::thread_handle")
}

pub fn set_last_error(emu: &mut Emu, tid: ThreadId, code: u32) {
    let _ = (emu, tid, code);
    todo!("kernel::set_last_error")
}

pub fn last_error(emu: &Emu, tid: ThreadId) -> u32 {
    let _ = (emu, tid);
    todo!("kernel::last_error")
}

// ── Handles ──

/// Returns a new handle (never 0 or 0xFFFFFFFF).
pub fn handle_alloc(emu: &mut Emu, obj: Box<dyn KernelObject>) -> u32 {
    let _ = (emu, obj);
    todo!("kernel::handle_alloc")
}

/// Borrows a handle's object as a concrete type.
pub fn handle_get<T: KernelObject>(emu: &mut Emu, h: u32) -> Option<&mut T> {
    let _ = (emu, h);
    todo!("kernel::handle_get")
}

/// The kind() of a handle's object.
pub fn handle_kind(emu: &Emu, h: u32) -> Option<&'static str> {
    let _ = (emu, h);
    todo!("kernel::handle_kind")
}

/// Closes one reference. Returns false if the handle was invalid.
pub fn handle_close(emu: &mut Emu, h: u32) -> bool {
    let _ = (emu, h);
    todo!("kernel::handle_close")
}

// ── Memory ──

/// Process heap (LocalAlloc/malloc/new). 8-byte aligned. 0 on failure.
pub fn heap_alloc(emu: &mut Emu, size: u32, zero: bool) -> u32 {
    let _ = (emu, size, zero);
    todo!("kernel::heap_alloc")
}
pub fn heap_free(emu: &mut Emu, ptr: u32) -> bool {
    let _ = (emu, ptr);
    todo!("kernel::heap_free")
}
pub fn heap_realloc(emu: &mut Emu, ptr: u32, size: u32) -> u32 {
    let _ = (emu, ptr, size);
    todo!("kernel::heap_realloc")
}
pub fn heap_size(emu: &Emu, ptr: u32) -> u32 {
    let _ = (emu, ptr);
    todo!("kernel::heap_size")
}

/// Commits whole zeroed pages anywhere in the user region with the given PTE flags (PRESENT is implied).
/// With `contiguous`, the frames are contiguous in host memory (see `host_slice`). Returns the guest address or 0.
pub fn alloc_pages(emu: &mut Emu, size: u32, pte_flags: u32, contiguous: bool) -> u32 {
    let _ = (emu, size, pte_flags, contiguous);
    todo!("kernel::alloc_pages")
}
pub fn free_pages(emu: &mut Emu, addr: u32) {
    let _ = (emu, addr);
    todo!("kernel::free_pages")
}
/// Direct mutable view of guest memory allocated by `alloc_pages(.., contiguous = true)` (e.g. DIB section bits).
/// None if the range is not one contiguous host block.
pub fn host_slice(emu: &mut Emu, addr: u32, len: usize) -> Option<&mut [u8]> {
    let _ = (emu, addr, len);
    todo!("kernel::host_slice")
}

// ── Time and process ──

/// ms since emulator boot (GetTickCount).
pub fn tick_count(emu: &mut Emu) -> u32 {
    let _ = emu;
    todo!("kernel::tick_count")
}

/// Ends the process: stops every thread and emits HostEvent::State(Exited).
pub fn exit_process(emu: &mut Emu, code: u32) {
    let _ = (emu, code);
    todo!("kernel::exit_process")
}

/// Reports a fatal guest error (HostEvent::Crash with registers and a backtrace) and ends the process.
pub fn crash(emu: &mut Emu, reason: &str) {
    let _ = (emu, reason);
    todo!("kernel::crash")
}

pub mod mapping {
    use crate::emu::Emu;

    /// Called by `mem` and by the trap loop for a non-present page. Pages in lazy file-backed views (or anything
    /// else the kernel can materialise). Returns true if the page is now present.
    pub fn handle_fault(emu: &mut Emu, addr: u32, write: bool) -> bool {
        let _ = (emu, addr, write);
        todo!("kernel::mapping::handle_fault")
    }
}
