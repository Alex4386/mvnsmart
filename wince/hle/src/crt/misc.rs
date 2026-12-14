//! Heap (malloc/new), the C++ array constructor/destructor iterators, _purecall, setjmp/longjmp, rand/srand and the sscanf entry point.

use super::constants::*;
use super::scanf::{scan, ScanArgs, ScanVal};
use super::util::{astr_bytes, branch_exchange, def, reg, set_reg, write_units};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::{kernel, mem};

// ── heap ──

/// malloc(0) returns a unique pointer, as in the MS CRT.
fn h_malloc(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(kernel::heap_alloc(e, c.regs[0].max(1), false))
}

fn h_calloc(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    match c.regs[0].checked_mul(c.regs[1]) {
        Some(n) => ApiResult::Ret(kernel::heap_alloc(e, n.max(1), true)),
        None => ApiResult::Ret(0),
    }
}

fn h_free(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    if c.regs[0] != 0 {
        kernel::heap_free(e, c.regs[0]);
    }
    ApiResult::Void
}

/// realloc(NULL, n) = malloc(n); realloc(p, 0) frees p and returns NULL.
fn h_realloc(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, n) = (c.regs[0], c.regs[1]);
    if p == 0 {
        return ApiResult::Ret(kernel::heap_alloc(e, n.max(1), false));
    }
    if n == 0 {
        kernel::heap_free(e, p);
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(kernel::heap_realloc(e, p, n))
}

fn h_msize(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(kernel::heap_size(e, c.regs[0]))
}

fn purecall(e: &mut Emu, _: &mut ApiCall) -> ApiResult {
    kernel::crash(e, "_purecall: pure virtual function call");
    ApiResult::NoReturn
}

// ── setjmp / longjmp ──
// jmp_buf layout (11 words, setjmp.h _JBLEN for ARM): r4..r11 at words 0..7, sp at word 8, lr at word 9.
// setjmp is reached by a BL to its thunk, so r4-r11, SP and LR at the trap are exactly the caller's state.

fn sj_setjmp(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let buf = c.regs[0];
    for i in 0..8u32 {
        let v = reg(e, 4 + i as usize);
        mem::w32(e, buf + 4 * (JB_R4 + i), v);
    }
    let lr = reg(e, 14);
    mem::w32(e, buf + 4 * JB_SP, c.sp);
    mem::w32(e, buf + 4 * JB_LR, lr);
    ApiResult::Ret(0)
}

/// longjmp(buf, val): restores the setjmp state and returns `val` (1 if 0) from setjmp.
fn sj_longjmp(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (buf, val) = (c.regs[0], c.regs[1]);
    let mut words = [0u32; 10];
    for (i, w) in words.iter_mut().enumerate() {
        *w = mem::r32(e, buf + 4 * i as u32);
    }
    if e.kernel.pending_fault.is_some() {
        return ApiResult::Void;
    }
    for i in 0..8 {
        set_reg(e, 4 + i, words[JB_R4 as usize + i]);
    }
    set_reg(e, 13, words[JB_SP as usize]);
    set_reg(e, 14, words[JB_LR as usize]);
    set_reg(e, 0, if val == 0 { 1 } else { val });
    branch_exchange(e, words[JB_LR as usize]);
    ApiResult::NoReturn
}

// ── rand ──

/// One step of the MS LCG: (new seed, result).
pub fn rand_step(seed: u32) -> (u32, u32) {
    let s = seed.wrapping_mul(RAND_MUL).wrapping_add(RAND_ADD);
    (s, (s >> 16) & RAND_MAX)
}

fn r_srand(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    e.crt.rand.insert(c.tid, c.regs[0]);
    ApiResult::Void
}

fn r_rand(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let seed = e.crt.rand.get(&c.tid).copied().unwrap_or(1);
    let (s, r) = rand_step(seed);
    e.crt.rand.insert(c.tid, s);
    ApiResult::Ret(r)
}

// ── sscanf ──

struct EmuScan<'a> {
    e: &'a mut Emu,
    c: &'a ApiCall,
    idx: usize,
}

impl ScanArgs for EmuScan<'_> {
    fn next_ptr(&mut self) -> u32 {
        let v = self.c.arg(self.e, self.idx);
        self.idx += 1;
        v
    }
    fn store(&mut self, p: u32, v: ScanVal) {
        match v {
            ScanVal::Int { value, size } => match size {
                1 => mem::w8(self.e, p, value as u32),
                2 => mem::w16(self.e, p, value as u32),
                8 => mem::w64(self.e, p, value),
                _ => mem::w32(self.e, p, value as u32),
            },
            ScanVal::F32(f) => mem::w32(self.e, p, f.to_bits()),
            ScanVal::F64(f) => mem::w64(self.e, p, f.to_bits()),
            ScanVal::Bytes(b) => mem::write(self.e, p, &b),
            ScanVal::Wide(w) => write_units(self.e, p, &w),
        }
    }
}

/// sscanf(input, fmt, ...)
fn s_sscanf(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let input = astr_bytes(e, c.regs[0], None);
    let fmt = astr_bytes(e, c.regs[1], None);
    let mut a = EmuScan { e, c, idx: 2 };
    ApiResult::Ret(scan(&input, &fmt, &mut a, CP_ACP) as u32)
}

// ── C++ arrays ──

/// `eh vector constructor iterator'(ptr, size, count, ctor, dtor): ctor(ptr + i * size) for each element in order.
/// (A constructor that throws would destroy the built ones with dtor; CE exceptions do not unwind through HLE calls.)
fn eh_vector_ctor(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, size, count, ctor) = (c.arg(e, 0), c.arg(e, 1), c.arg(e, 2) as i32, c.arg(e, 3));
    for i in 0..count.max(0) as u32 {
        kernel::call_guest(e, ctor, &[p.wrapping_add(i.wrapping_mul(size))]);
    }
    ApiResult::Void
}

/// `eh vector destructor iterator'(ptr, size, count, dtor): dtor for each element, last first.
fn eh_vector_dtor(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (p, size, count, dtor) = (c.arg(e, 0), c.arg(e, 1), c.arg(e, 2) as i32, c.arg(e, 3));
    for i in (0..count.max(0) as u32).rev() {
        kernel::call_guest(e, dtor, &[p.wrapping_add(i.wrapping_mul(size))]);
    }
    ApiResult::Void
}

pub fn register(t: &mut ApiTable) {
    def(t, "malloc", h_malloc);
    def(t, "calloc", h_calloc);
    def(t, "free", h_free);
    def(t, "realloc", h_realloc);
    def(t, "_msize", h_msize);
    def(t, "??2@YAPAXI@Z", h_malloc);
    def(t, "??3@YAXPAX@Z", h_free);
    def(t, "??_L@YAXPAXIHP6AX0@Z1@Z", eh_vector_ctor);
    def(t, "??_M@YAXPAXIHP6AX0@Z@Z", eh_vector_dtor);
    def(t, "_purecall", purecall);
    def(t, "setjmp", sj_setjmp);
    def(t, "longjmp", sj_longjmp);
    def(t, "srand", r_srand);
    def(t, "rand", r_rand);
    def(t, "sscanf", s_sscanf);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ms_lcg_sequence() {
        // The MS CRT with the default seed 1 yields 41, 18467, 6334, 26500, 19169.
        let mut s = 1;
        let mut got = vec![];
        for _ in 0..5 {
            let (ns, r) = rand_step(s);
            s = ns;
            got.push(r);
        }
        assert_eq!(got, vec![41, 18467, 6334, 26500, 19169]);
    }
}
