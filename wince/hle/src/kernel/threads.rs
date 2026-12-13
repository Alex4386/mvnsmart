//! Threads: saved contexts, stacks (demand-committed VM regions with a guard page), TLS arrays, the thread object
//! behind thread handles, context switches and the KData page.

use super::constants::*;
use super::vm::{self, RegionKind};
use super::{KernelObject, ThreadId, cpu};
use crate::api::WaitPred;
use crate::emu::Emu;
use std::collections::BTreeMap;
use wince_core::abi::*;

/// A blocked thread: woken when `until` holds or at `deadline` (kernel clock, ms).
pub struct Wait {
    pub until: Option<WaitPred>,
    pub deadline: Option<f64>,
}

/// What a thread blocked in a kernel sync API is waiting for (granted by `sync::grant_pass`).
#[derive(Clone, Debug, PartialEq)]
pub enum SyncWait {
    /// Any of these handles; with `msg_mask`, also queue input (MsgWaitForMultipleObjectsEx).
    Objects { handles: Vec<u32>, msg_mask: Option<u32> },
    /// A critical section (guest struct address).
    CritSec(u32),
}

pub struct Thread {
    pub id: ThreadId,
    pub handle: u32,
    /// r0..r15, cpsr while the thread is not live.
    pub ctx: [u32; 17],
    pub stack_region: u32,
    pub tls: u32,
    pub suspend: u32,
    pub priority: i32,
    pub last_error: u32,
    pub wait: Option<Wait>,
    /// Re-invocation count and timeout flag for the API the thread is blocked in.
    pub retry: u32,
    pub timed_out: bool,
    pub block_start: f64,
    pub sync: Option<SyncWait>,
    pub granted: Option<u32>,
    pub wait_seq: u64,
    /// call_guest nesting levels this thread owns (innermost last).
    pub cg_frames: Vec<u32>,
    /// Reached CALLBACK_RETURN for a frame that is not the innermost Rust frame yet.
    pub return_pending: bool,
}

/// The object behind a thread handle. Signalled when the thread exits.
pub struct ThreadObj {
    pub tid: ThreadId,
    pub exited: bool,
    pub exit_code: u32,
}

impl KernelObject for ThreadObj {
    fn kind(&self) -> &'static str {
        "thread"
    }
    fn waitable(&self) -> bool {
        true
    }
    fn is_signaled(&self, _tid: ThreadId) -> bool {
        self.exited
    }
}

#[derive(Default)]
pub struct Threads {
    pub map: BTreeMap<ThreadId, Thread>,
    /// The live thread: its registers are in the core state block.
    pub cur: Option<ThreadId>,
    pub main: Option<ThreadId>,
    pub next_tid: u32,
    /// Allocated TLS slots (bit n = slot n), beyond the reserved ones.
    pub tls_used: u64,
    pub kdata_frame: u32,
}

/// Creates a thread; see kernel::create_thread.
pub fn create(emu: &mut Emu, entry: u32, args: &[u32], stack_size: u32, suspended: bool) -> ThreadId {
    let size = if stack_size == 0 { DEFAULT_STACK_SIZE } else { stack_size.max(PAGE) };
    let Some(size) = vm::round_up(size, PAGE) else { return 0 };
    let Some(total) = size.checked_add(PAGE) else { return 0 };
    let Some(base) = vm::reserve(emu, None, total, PAGE_READWRITE, RegionKind::Stack) else { return 0 };
    vm::set_auto_commit(emu, base, base + PAGE);
    let top = base + total;
    let tls = top - TLS_MINIMUM_AVAILABLE * 4;
    let t = &mut emu.kernel.threads;
    if t.next_tid == 0 {
        t.next_tid = FIRST_TID;
    }
    let tid = t.next_tid;
    t.next_tid += 4;
    let handle = emu.kernel.handles.alloc(Box::new(ThreadObj { tid, exited: false, exit_code: STILL_ACTIVE }));
    // The thread itself holds a reference until it exits.
    emu.kernel.handles.add_ref(handle);
    let mut ctx = [0u32; 17];
    for (i, a) in args.iter().take(4).enumerate() {
        ctx[i] = *a;
    }
    ctx[13] = tls & !7;
    ctx[14] = THREAD_RETURN;
    ctx[15] = if entry & 1 != 0 { entry & !1 } else { entry & !3 };
    ctx[16] = CPSR_MODE_USER | if entry & 1 != 0 { CPSR_T } else { 0 };
    let th = Thread {
        id: tid,
        handle,
        ctx,
        stack_region: base,
        tls,
        suspend: suspended as u32,
        priority: THREAD_PRIORITY_NORMAL,
        last_error: 0,
        wait: None,
        retry: 0,
        timed_out: false,
        block_start: 0.0,
        sync: None,
        granted: None,
        wait_seq: 0,
        cg_frames: Vec::new(),
        return_pending: false,
    };
    emu.kernel.threads.map.insert(tid, th);
    if emu.kernel.threads.main.is_none() {
        emu.kernel.threads.main = Some(tid);
    }
    if emu.kernel.threads.cur.is_none_or(|c| !emu.kernel.threads.map.contains_key(&c)) {
        emu.kernel.threads.cur = Some(tid);
        cpu::set_regs17(emu, &ctx);
        update_kdata(emu);
    }
    tid
}

/// Makes `tid` the live thread (saves the previous one's registers).
pub fn switch_to(emu: &mut Emu, tid: ThreadId) {
    if emu.kernel.threads.cur == Some(tid) {
        return;
    }
    let live = cpu::regs17(emu);
    if let Some(c) = emu.kernel.threads.cur
        && let Some(t) = emu.kernel.threads.map.get_mut(&c)
    {
        t.ctx = live;
    }
    let Some(ctx) = emu.kernel.threads.map.get(&tid).map(|t| t.ctx) else { return };
    cpu::set_regs17(emu, &ctx);
    emu.kernel.threads.cur = Some(tid);
    update_kdata(emu);
}

/// Writes the current thread's TLS pointer and ids into the KData page.
pub fn update_kdata(emu: &mut Emu) {
    let f = emu.kernel.threads.kdata_frame;
    if f == 0 {
        return;
    }
    let (tls, tid) = match emu.kernel.threads.cur.and_then(|c| emu.kernel.threads.map.get(&c)) {
        Some(t) => (t.tls, t.id),
        None => (0, 0),
    };
    let page = cpu::host_bytes(emu, f, PAGE as usize);
    let mut put = |addr: u32, v: u32| {
        let o = (addr - KDATA_PAGE) as usize;
        page[o..o + 4].copy_from_slice(&v.to_le_bytes());
    };
    put(KDATA_TLS, tls);
    put(KDATA_TID, tid);
    put(KDATA_PID, PROCESS_ID);
}

pub fn is_alive(emu: &Emu, tid: ThreadId) -> bool {
    emu.kernel.threads.map.contains_key(&tid)
}

/// Ends a thread: signals its handle, releases owned mutexes and its stack. The main thread ends the process.
pub fn exit(emu: &mut Emu, tid: ThreadId, code: u32) {
    let Some(t) = emu.kernel.threads.map.remove(&tid) else { return };
    if let Some(o) = emu.kernel.handles.downcast_mut::<ThreadObj>(t.handle) {
        o.exited = true;
        o.exit_code = code;
    }
    super::handle_close(emu, t.handle);
    super::sync::on_thread_exit(emu, tid);
    let _ = vm::release(emu, t.stack_region);
    let is_main = emu.kernel.threads.main == Some(tid);
    if is_main || emu.kernel.threads.map.is_empty() {
        super::exit_process(emu, code);
    }
}

/// Thread id behind a handle (or the GetCurrentThread pseudo handle).
pub fn tid_of_handle(emu: &Emu, caller: ThreadId, h: u32) -> Option<ThreadId> {
    if h == CURRENT_THREAD_HANDLE {
        return Some(caller);
    }
    emu.kernel.handles.downcast::<ThreadObj>(h).map(|o| o.tid)
}

// ── TLS ──

pub fn tls_alloc(emu: &mut Emu) -> u32 {
    for slot in TLS_RESERVED_SLOTS..TLS_MINIMUM_AVAILABLE {
        if emu.kernel.threads.tls_used & (1u64 << slot) == 0 {
            emu.kernel.threads.tls_used |= 1u64 << slot;
            return slot;
        }
    }
    TLS_OUT_OF_INDEXES
}

pub fn tls_free(emu: &mut Emu, slot: u32) -> bool {
    if !(TLS_RESERVED_SLOTS..TLS_MINIMUM_AVAILABLE).contains(&slot) || emu.kernel.threads.tls_used & (1u64 << slot) == 0
    {
        return false;
    }
    emu.kernel.threads.tls_used &= !(1u64 << slot);
    let arrays: Vec<u32> = emu.kernel.threads.map.values().map(|t| t.tls).collect();
    for a in arrays {
        crate::mem::w32(emu, a + slot * 4, 0);
    }
    true
}

pub fn tls_array(emu: &Emu, tid: ThreadId) -> Option<u32> {
    emu.kernel.threads.map.get(&tid).map(|t| t.tls)
}
