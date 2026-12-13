//! Synchronisation objects (events, mutexes, semaphores), critical sections, and the grant pass that hands signalled
//! objects to blocked waiters in FIFO order (which also makes PulseEvent release exactly the current waiters).

use super::constants::*;
use super::threads::SyncWait;
use super::{KernelObject, ThreadId};
use crate::emu::Emu;
use std::collections::BTreeMap;

pub struct EventObj {
    pub manual: bool,
    pub signaled: bool,
}

impl KernelObject for EventObj {
    fn kind(&self) -> &'static str {
        "event"
    }
    fn waitable(&self) -> bool {
        true
    }
    fn is_signaled(&self, _tid: ThreadId) -> bool {
        self.signaled
    }
    fn acquire(&mut self, _tid: ThreadId) {
        if !self.manual {
            self.signaled = false;
        }
    }
}

pub struct MutexObj {
    pub owner: Option<ThreadId>,
    pub count: u32,
}

impl KernelObject for MutexObj {
    fn kind(&self) -> &'static str {
        "mutex"
    }
    fn waitable(&self) -> bool {
        true
    }
    fn is_signaled(&self, tid: ThreadId) -> bool {
        self.owner.is_none_or(|o| o == tid)
    }
    fn acquire(&mut self, tid: ThreadId) {
        self.owner = Some(tid);
        self.count += 1;
    }
}

pub struct SemaphoreObj {
    pub count: u32,
    pub max: u32,
}

impl KernelObject for SemaphoreObj {
    fn kind(&self) -> &'static str {
        "semaphore"
    }
    fn waitable(&self) -> bool {
        true
    }
    fn is_signaled(&self, _tid: ThreadId) -> bool {
        self.count > 0
    }
    fn acquire(&mut self, _tid: ThreadId) {
        self.count = self.count.saturating_sub(1);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CritSec {
    pub owner: Option<ThreadId>,
    pub count: u32,
    pub contentions: u32,
}

#[derive(Default)]
pub struct SyncState {
    pub crit: BTreeMap<u32, CritSec>,
}

/// Mirrors a critical section's state into the guest CRITICAL_SECTION.
pub fn write_cs(emu: &mut Emu, addr: u32) {
    let cs = emu.kernel.sync.crit.get(&addr).copied().unwrap_or_default();
    crate::mem::w32(emu, addr + CS_LOCK_COUNT, cs.count);
    crate::mem::w32(emu, addr + CS_OWNER_THREAD, cs.owner.unwrap_or(0));
    crate::mem::w32(emu, addr + CS_CONTENTIONS, cs.contentions);
}

/// Index of the first signalled handle for `tid` (None if none; Err if a handle is invalid).
pub fn first_signaled(emu: &Emu, tid: ThreadId, handles: &[u32]) -> Result<Option<usize>, ()> {
    for (i, &h) in handles.iter().enumerate() {
        let o = emu.kernel.handles.get(h).ok_or(())?;
        if o.is_signaled(tid) {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

/// Grants signalled objects and free critical sections to blocked waiters, oldest first.
pub fn grant_pass(emu: &mut Emu) {
    let mut waiters: Vec<(u64, ThreadId, SyncWait)> = emu
        .kernel
        .threads
        .map
        .values()
        .filter(|t| t.wait.is_some() && t.granted.is_none())
        .filter_map(|t| t.sync.clone().map(|s| (t.wait_seq, t.id, s)))
        .collect();
    if waiters.is_empty() {
        return;
    }
    waiters.sort_by_key(|w| w.0);
    for (_, tid, sw) in waiters {
        let grant = match sw {
            SyncWait::Objects { handles, msg_mask } => match first_signaled(emu, tid, &handles) {
                Ok(Some(i)) => {
                    if let Some(o) = emu.kernel.handles.get_mut(handles[i]) {
                        o.acquire(tid);
                    }
                    Some(WAIT_OBJECT_0 + i as u32)
                }
                Err(()) => Some(WAIT_FAILED),
                Ok(None) => match msg_mask {
                    Some(m) if crate::gwes::user::has_messages(emu, tid, m) => {
                        Some(WAIT_OBJECT_0 + handles.len() as u32)
                    }
                    _ => None,
                },
            },
            SyncWait::CritSec(addr) => {
                let cs = emu.kernel.sync.crit.entry(addr).or_default();
                if cs.owner.is_none() {
                    cs.owner = Some(tid);
                    cs.count = 1;
                    write_cs(emu, addr);
                    Some(0)
                } else {
                    None
                }
            }
        };
        if let Some(g) = grant
            && let Some(t) = emu.kernel.threads.map.get_mut(&tid)
        {
            t.granted = Some(g);
        }
    }
}

/// Releases what an exiting thread owned (mutexes become free; waiters are granted on the next pass).
pub fn on_thread_exit(emu: &mut Emu, tid: ThreadId) {
    for h in emu.kernel.handles.handles() {
        if let Some(m) = emu.kernel.handles.downcast_mut::<MutexObj>(h)
            && m.owner == Some(tid)
        {
            m.owner = None;
            m.count = 0;
        }
    }
}
