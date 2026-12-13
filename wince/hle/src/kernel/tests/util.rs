//! Test harness: an Emu with a test thunk resolver, a tiny ARM assembler and direct API invocation.

use crate::api::{ApiCall, ApiDef, ApiFn, ApiResult};
use crate::emu::{Config, Emu};
use crate::kernel::cpu;
use crate::testing::{FakeLog, FakePlatform, fake_emu_with};
use std::cell::RefCell;
use std::rc::Rc;
use wince_core::abi::*;

pub const THUNK_BASE: u32 = 0xF000_0000;
pub const CODE_BASE: u32 = 0x0001_0000;

thread_local! {
    static THUNKS: RefCell<Vec<(&'static str, &'static str, Option<ApiFn>)>> = const { RefCell::new(Vec::new()) };
}

fn resolve(emu: &Emu, pc: u32) -> Option<ApiDef> {
    let i = (pc.checked_sub(THUNK_BASE)? / 4) as usize;
    let (dll, name, f) = THUNKS.with(|t| t.borrow().get(i).copied())?;
    match f {
        Some(func) => Some(ApiDef { dll, name, func }),
        None => emu.api.get(dll, name),
    }
}

fn describe(_emu: &Emu, a: u32) -> String {
    format!("0x{a:08x}")
}

pub struct T {
    pub emu: Emu,
    pub log: Rc<RefCell<FakeLog>>,
}

/// A fresh emulator; `tick_ms` is how far the fake clock moves on every now_ms() call.
pub fn setup(tick_ms: f64) -> T {
    THUNKS.with(|t| t.borrow_mut().clear());
    let mut p = FakePlatform::new();
    p.tick_ms = tick_ms;
    let (mut emu, log) = fake_emu_with(p, Config::default());
    emu.kernel.hooks.resolve = Some(resolve);
    emu.kernel.hooks.describe = Some(describe);
    let f = cpu::alloc_frame(&mut emu);
    cpu::set_pte(&mut emu, THUNK_BASE, f | PTE_PRESENT | PTE_TRAP);
    T { emu, log }
}

/// Thunk address for a test function.
pub fn thunk_fn(name: &'static str, f: ApiFn) -> u32 {
    THUNKS.with(|t| {
        let mut t = t.borrow_mut();
        t.push(("test.dll", name, Some(f)));
        THUNK_BASE + 4 * (t.len() as u32 - 1)
    })
}

/// Thunk address for a registered coredll API.
pub fn thunk(name: &'static str) -> u32 {
    THUNKS.with(|t| {
        let mut t = t.borrow_mut();
        t.push(("coredll.dll", name, None));
        THUNK_BASE + 4 * (t.len() as u32 - 1)
    })
}

/// Maps fresh pages (PRESENT | WRITE | EXEC) at a fixed address.
pub fn map(emu: &mut Emu, addr: u32, len: u32) {
    let mut p = addr & !PAGE_MASK;
    while p < addr + len {
        if cpu::pte(emu, p) & PTE_PRESENT == 0 {
            let f = cpu::alloc_frame(emu);
            cpu::set_pte(emu, p, f | PTE_PRESENT | PTE_WRITE | PTE_EXEC);
        }
        p += PAGE_SIZE;
    }
}

/// A minimal ARM assembler.
pub struct Asm {
    pub base: u32,
    pub w: Vec<u32>,
}

#[allow(dead_code)]
impl Asm {
    pub fn new(base: u32) -> Asm {
        Asm { base, w: Vec::new() }
    }
    pub fn here(&self) -> u32 {
        self.base + 4 * self.w.len() as u32
    }
    pub fn raw(&mut self, v: u32) -> &mut Self {
        self.w.push(v);
        self
    }
    pub fn mov_imm(&mut self, rd: u32, imm: u32) -> &mut Self {
        assert!(imm < 256);
        self.raw(0xE3A0_0000 | rd << 12 | imm)
    }
    pub fn mov(&mut self, rd: u32, rm: u32) -> &mut Self {
        self.raw(0xE1A0_0000 | rd << 12 | rm)
    }
    pub fn add_imm(&mut self, rd: u32, rn: u32, imm: u32) -> &mut Self {
        self.raw(0xE280_0000 | rn << 16 | rd << 12 | imm)
    }
    pub fn sub_imm(&mut self, rd: u32, rn: u32, imm: u32) -> &mut Self {
        self.raw(0xE240_0000 | rn << 16 | rd << 12 | imm)
    }
    pub fn add(&mut self, rd: u32, rn: u32, rm: u32) -> &mut Self {
        self.raw(0xE080_0000 | rn << 16 | rd << 12 | rm)
    }
    pub fn cmp_imm(&mut self, rn: u32, imm: u32) -> &mut Self {
        self.raw(0xE350_0000 | rn << 16 | imm)
    }
    /// LDR rd, [rn, #off]
    pub fn ldr(&mut self, rd: u32, rn: u32, off: u32) -> &mut Self {
        self.raw(0xE590_0000 | rn << 16 | rd << 12 | off)
    }
    /// STR rd, [rn, #off]
    pub fn str(&mut self, rd: u32, rn: u32, off: u32) -> &mut Self {
        self.raw(0xE580_0000 | rn << 16 | rd << 12 | off)
    }
    /// Loads a 32-bit constant (literal pool inline).
    pub fn li(&mut self, rd: u32, v: u32) -> &mut Self {
        self.raw(0xE59F_0000 | rd << 12).raw(0xEA00_0000).raw(v)
    }
    pub fn push_r4_lr(&mut self) -> &mut Self {
        self.raw(0xE92D_4010)
    }
    pub fn pop_r4_pc(&mut self) -> &mut Self {
        self.raw(0xE8BD_8010)
    }
    pub fn bx_lr(&mut self) -> &mut Self {
        self.raw(0xE12F_FF1E)
    }
    /// Calls an absolute address (clobbers r12 and lr).
    pub fn call(&mut self, addr: u32) -> &mut Self {
        self.li(12, addr).mov(14, 15).raw(0xE12F_FF1C)
    }
    /// B<cond> to an absolute address.
    pub fn b_cond(&mut self, cond: u32, target: u32) -> &mut Self {
        let off = (target.wrapping_sub(self.here() + 8) as i32 >> 2) as u32 & 0x00FF_FFFF;
        self.raw(cond << 28 | 0x0A00_0000 | off)
    }
    pub fn b(&mut self, target: u32) -> &mut Self {
        self.b_cond(0xE, target)
    }
    /// Writes the code into (freshly mapped) guest memory and returns its base.
    pub fn install(&self, emu: &mut Emu) -> u32 {
        map(emu, self.base, 4 * self.w.len() as u32);
        let bytes: Vec<u8> = self.w.iter().flat_map(|v| v.to_le_bytes()).collect();
        crate::mem::write(emu, self.base, &bytes);
        self.base
    }
}

/// Invokes a registered coredll API directly on the current thread. Args beyond 4 go on a scratch stack.
pub fn api(emu: &mut Emu, name: &'static str, args: &[u32]) -> ApiResult {
    let def = emu.api.get("coredll.dll", name).unwrap_or_else(|| panic!("{name} not registered"));
    call_def(emu, def, args, 0, false)
}

/// Invokes an API as thread `tid` with a given retry count.
pub fn api_as(emu: &mut Emu, tid: u32, name: &'static str, args: &[u32], retry: u32) -> ApiResult {
    let def = emu.api.get("coredll.dll", name).unwrap_or_else(|| panic!("{name} not registered"));
    let saved = crate::kernel::current_thread(emu);
    crate::kernel::threads::switch_to(emu, tid);
    let r = call_def(emu, def, args, retry, false);
    crate::kernel::threads::switch_to(emu, saved);
    r
}

pub fn call_def(emu: &mut Emu, def: ApiDef, args: &[u32], retry: u32, timed_out: bool) -> ApiResult {
    const SCRATCH: u32 = 0x0000_F000;
    map(emu, SCRATCH, 0x1000);
    for (i, a) in args.iter().skip(4).enumerate() {
        crate::mem::w32(emu, SCRATCH + 4 * i as u32, *a);
    }
    let mut regs = [0u32; 4];
    for (i, a) in args.iter().take(4).enumerate() {
        regs[i] = *a;
    }
    let tid = crate::kernel::current_thread(emu);
    let mut c = ApiCall { dll: def.dll, name: def.name, tid, retry, timed_out, sp: SCRATCH, regs };
    (def.func)(emu, &mut c)
}

pub fn ret(r: ApiResult) -> u32 {
    match r {
        ApiResult::Ret(v) => v,
        ApiResult::Void => 0,
        ApiResult::Ret64(lo, _) => lo,
        ApiResult::Block(_) => panic!("unexpected Block"),
        ApiResult::NoReturn => panic!("unexpected NoReturn"),
    }
}

/// A thread parked forever so the API helpers have a current thread.
pub fn host_thread(emu: &mut Emu) -> u32 {
    let code = Asm::new(0x0002_0000).raw(0xEAFF_FFFE).install(emu);
    crate::kernel::create_thread(emu, code, &[], 0, true)
}

/// Runs slices until the process exits or `max` slices pass. Returns the number of slices run.
pub fn run_until_exit(emu: &mut Emu, max: u32) -> u32 {
    for i in 0..max {
        if crate::kernel::run_slice(emu, 50.0) == crate::emu::StepResult::Exited {
            return i;
        }
    }
    max
}

pub fn exit_detail(log: &Rc<RefCell<FakeLog>>) -> Option<String> {
    log.borrow().events.iter().find_map(|e| match e {
        crate::platform::HostEvent::State { detail, .. } => Some(detail.clone()),
        _ => None,
    })
}

pub fn crash_reason(log: &Rc<RefCell<FakeLog>>) -> Option<String> {
    log.borrow().events.iter().find_map(|e| match e {
        crate::platform::HostEvent::Crash { reason, .. } => Some(reason.clone()),
        _ => None,
    })
}
