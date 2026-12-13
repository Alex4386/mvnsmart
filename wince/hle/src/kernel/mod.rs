//! Kernel: threads, scheduler and HLE trap dispatch, handles, heap and virtual memory, file mappings, sync, time.
//! Owner: kernel agent. The pub signatures in this file are the contract other modules call: keep them.
//! Add submodules freely (sched.rs, threads.rs, heap.rs, vm.rs, mapping.rs, sync.rs, time.rs, handles.rs, ...).

pub mod constants;
pub(crate) mod cpu;
mod crash;
mod handles;
pub mod heap;
mod heap_api;
pub mod mapping;
mod mapping_api;
mod misc_api;
mod device_api;
mod sched;
mod sync;
mod sync_api;
mod thread_api;
mod threads;
pub mod time;
mod trap;
mod vm;
mod vm_api;

#[cfg(test)]
pub(crate) mod tests;

use crate::api::{ApiDef, ApiTable};
use crate::emu::{Emu, StepResult};
use std::any::Any;
use wince_core::abi::{PTE_PRESENT, PTE_TRAP};

pub type ThreadId = u32;

/// Overridable lookups (tests run the kernel without a loader).
#[derive(Default)]
struct Hooks {
    resolve: Option<fn(&Emu, u32) -> Option<ApiDef>>,
    describe: Option<fn(&Emu, u32) -> String>,
}

/// All kernel state. Fields are private to the kernel module except where noted.
#[derive(Default)]
pub struct KernelState {
    /// Set by `mem` accessors when an HLE implementation touched unmapped guest memory.
    /// The trap handler turns it into an access-violation crash after the API returns.
    pub pending_fault: Option<u32>,
    /// (thread, API name) of the API the trap handler is running right now, cleared when guest code is entered
    /// again (call_guest). `tail_call` is only valid for that call.
    pub(crate) trap_call: Option<(ThreadId, &'static str)>,
    handles: handles::HandleTable,
    threads: threads::Threads,
    sched: sched::Sched,
    vm: vm::Vm,
    heaps: heap_api::Heaps,
    maps: mapping::MapState,
    sync: sync::SyncState,
    time: time::TimeState,
    hooks: Hooks,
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
    emu.kernel.sched.boot_ms = emu.plat.now_ms();
    let kdata = cpu::alloc_frame(emu);
    cpu::set_pte(emu, constants::KDATA_PAGE, kdata | PTE_PRESENT);
    emu.kernel.threads.kdata_frame = kdata;
    threads::update_kdata(emu);
    let trap = cpu::alloc_frame(emu);
    cpu::set_pte(emu, constants::KTRAP_PAGE, trap | PTE_PRESENT | PTE_TRAP);
    // The process heap is reserved lazily, after the loader has placed the exe.
}

/// Registers the kernel's coredll APIs (docs/api-owners.md, "kernel/sys").
pub fn register(t: &mut ApiTable) {
    heap_api::register(t);
    vm_api::register(t);
    mapping_api::register(t);
    sync_api::register(t);
    thread_api::register(t);
    time::register(t);
    misc_api::register(t);
    device_api::register(t);
}

/// Runs guest threads for about `budget_ms` of wall time.
pub fn run_slice(emu: &mut Emu, budget_ms: f64) -> StepResult {
    sched::run_slice(emu, budget_ms)
}

/// Earliest Platform::now_ms() time at which a blocked thread's timeout expires; f64::INFINITY if none.
pub fn next_wake_ms(emu: &mut Emu) -> f64 {
    sched::next_wake_ms(emu)
}

/// Synchronously runs guest code at `addr` (Thumb if bit 0) with `args` (R0..R3, then the stack) on the current
/// thread and returns R0. Nests. Used for WndProcs, DllMain, qsort comparators, EnumFontFamilies callbacks, ...
pub fn call_guest(emu: &mut Emu, addr: u32, args: &[u32]) -> u32 {
    sched::call_guest(emu, addr, args)
}

/// call_guest on thread `tid` (e.g. a driver's own callback thread, created suspended so it only ever runs callbacks).
/// Returns 0 without calling if the thread is gone.
pub fn call_guest_on(emu: &mut Emu, tid: ThreadId, addr: u32, args: &[u32]) -> u32 {
    sched::call_guest_on(emu, tid, addr, args)
}

/// Ends a thread that is not the current one (e.g. a driver's callback thread when the driver closes).
pub fn end_thread(emu: &mut Emu, tid: ThreadId) {
    if threads::is_alive(emu, tid) {
        threads::exit(emu, tid, 0);
    }
}

/// Ends the current API call by jumping to guest code at `addr` (Thumb if bit 0) with `args` in R0..R3, leaving LR
/// untouched: the guest function returns straight to the API's caller with its own R0 as the API result. Only valid
/// in the API the trap handler invoked for the guest (`is_direct_trap`), with at most 4 word arguments.
/// Unlike call_guest this leaves no Rust frame behind, so the callee may block, run modal loops or never return.
/// True if `c` is the call the trap handler made for guest code on its own thread (not a call the HLE made
/// internally, and no guest code has run since it started), so `tail_call` may end it.
pub fn is_direct_trap(emu: &Emu, c: &crate::api::ApiCall) -> bool {
    emu.kernel.trap_call == Some((c.tid, c.name)) && emu.kernel.threads.cur == Some(c.tid)
}

pub fn tail_call(emu: &mut Emu, addr: u32, args: &[u32; 4]) -> crate::api::ApiResult {
    for (i, a) in args.iter().enumerate() {
        cpu::set_reg(emu, i, *a);
    }
    cpu::set_pc_interwork(emu, addr);
    crate::api::ApiResult::NoReturn
}

/// Creates a thread starting at `entry` with `args` in R0..R3. Returning from `entry` exits the thread with R0.
/// If no thread has run yet, the first created thread becomes the current thread even while suspended, so the
/// loader can call_guest DllMain on it before resuming it.
pub fn create_thread(emu: &mut Emu, entry: u32, args: &[u32], stack_size: u32, suspended: bool) -> ThreadId {
    threads::create(emu, entry, args, stack_size, suspended)
}

/// ResumeThread semantics (decrements the suspend count).
pub fn resume_thread(emu: &mut Emu, tid: ThreadId) {
    if let Some(t) = emu.kernel.threads.map.get_mut(&tid) {
        t.suspend = t.suspend.saturating_sub(1);
    }
}

pub fn current_thread(emu: &Emu) -> ThreadId {
    emu.kernel.threads.cur.unwrap_or(0)
}

/// The HANDLE of a thread (for the loader and for GetCurrentThread-style needs).
pub fn thread_handle(emu: &Emu, tid: ThreadId) -> u32 {
    emu.kernel.threads.map.get(&tid).map_or(0, |t| t.handle)
}

pub fn set_last_error(emu: &mut Emu, tid: ThreadId, code: u32) {
    if let Some(t) = emu.kernel.threads.map.get_mut(&tid) {
        t.last_error = code;
    }
}

pub fn last_error(emu: &Emu, tid: ThreadId) -> u32 {
    emu.kernel.threads.map.get(&tid).map_or(0, |t| t.last_error)
}

// ── Handles ──

/// Returns a new handle (never 0 or 0xFFFFFFFF).
pub fn handle_alloc(emu: &mut Emu, obj: Box<dyn KernelObject>) -> u32 {
    emu.kernel.handles.alloc(obj)
}

/// Borrows a handle's object as a concrete type.
pub fn handle_get<T: KernelObject>(emu: &mut Emu, h: u32) -> Option<&mut T> {
    emu.kernel.handles.downcast_mut::<T>(h)
}

/// The kind() of a handle's object.
pub fn handle_kind(emu: &Emu, h: u32) -> Option<&'static str> {
    emu.kernel.handles.get(h).map(|o| o.kind())
}

/// Closes one reference. Returns false if the handle was invalid.
pub fn handle_close(emu: &mut Emu, h: u32) -> bool {
    match emu.kernel.handles.release(h) {
        Err(()) => false,
        Ok(None) => true,
        Ok(Some(obj)) => {
            emu.kernel.maps.for_mapping.remove(&h);
            obj.on_close(emu);
            true
        }
    }
}

/// SetEvent on an event handle (for drivers that signal guest events). Returns false if `h` is not an event.
pub fn set_event(emu: &mut Emu, h: u32) -> bool {
    let Some(ev) = emu.kernel.handles.downcast_mut::<sync::EventObj>(h) else { return false };
    ev.signaled = true;
    sync::grant_pass(emu);
    true
}

// ── Memory ──

/// Process heap (LocalAlloc/malloc/new). 8-byte aligned. 0 on failure.
pub fn heap_alloc(emu: &mut Emu, size: u32, zero: bool) -> u32 {
    let h = heap_api::process_heap(emu);
    heap_api::alloc(emu, h, size, zero)
}
pub fn heap_free(emu: &mut Emu, ptr: u32) -> bool {
    let h = heap_api::heap_of(emu, ptr).unwrap_or(emu.kernel.heaps.process);
    heap_api::free(emu, h, ptr)
}
pub fn heap_realloc(emu: &mut Emu, ptr: u32, size: u32) -> u32 {
    if ptr == 0 {
        return heap_alloc(emu, size, false);
    }
    if size == 0 {
        heap_free(emu, ptr);
        return 0;
    }
    let h = heap_api::heap_of(emu, ptr).unwrap_or(emu.kernel.heaps.process);
    heap_api::realloc(emu, h, ptr, size, true, false)
}
pub fn heap_size(emu: &Emu, ptr: u32) -> u32 {
    heap_api::heap_of(emu, ptr).and_then(|h| heap_api::size(emu, h, ptr)).unwrap_or(0)
}

/// Commits whole zeroed pages anywhere in the user region with the given PTE flags (PRESENT is implied).
/// With `contiguous`, the frames are contiguous in host memory (see `host_slice`). Returns the guest address or 0.
pub fn alloc_pages(emu: &mut Emu, size: u32, pte_flags: u32, contiguous: bool) -> u32 {
    vm_api::alloc_pages(emu, size, pte_flags, contiguous)
}
pub fn free_pages(emu: &mut Emu, addr: u32) {
    vm_api::free_pages(emu, addr)
}
/// Direct mutable view of guest memory allocated by `alloc_pages(.., contiguous = true)` (e.g. DIB section bits).
/// None if the range is not one contiguous host block.
pub fn host_slice(emu: &mut Emu, addr: u32, len: usize) -> Option<&mut [u8]> {
    vm_api::host_slice(emu, addr, len)
}

// ── Time and process ──

/// ms since emulator boot (GetTickCount).
pub fn tick_count(emu: &mut Emu) -> u32 {
    sched::tick_count(emu)
}

/// Ends the process: stops every thread and emits HostEvent::State(Exited).
pub fn exit_process(emu: &mut Emu, code: u32) {
    crash::exit_process(emu, code)
}

/// Reports a fatal guest error (HostEvent::Crash with registers and a backtrace) and ends the process.
pub fn crash(emu: &mut Emu, reason: &str) {
    crash::crash(emu, reason)
}
