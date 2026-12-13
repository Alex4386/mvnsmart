//! str* and wcs* functions, written once over the unit width: `W = false` is char (bytes), `W = true` is wchar_t.
//! Narrow functions are byte-oriented (C locale), as in the MS CRT; the _mbs* family is not part of coredll.

use super::ctype::fold;
use super::util::{def, write_units};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;
use std::cmp::Ordering;

#[inline]
pub fn unit<const W: bool>() -> u32 {
    if W { 2 } else { 1 }
}

#[inline]
pub fn rd<const W: bool>(e: &mut Emu, a: u32) -> u16 {
    if W { mem::r16(e, a) as u16 } else { mem::r8(e, a) as u16 }
}

#[inline]
pub fn wr<const W: bool>(e: &mut Emu, a: u32, v: u16) {
    if W { mem::w16(e, a, v as u32) } else { mem::w8(e, a, v as u32) }
}

/// String units (bytes widened for narrow) up to the NUL, at most `max`.
pub fn read_str<const W: bool>(e: &mut Emu, a: u32, max: Option<usize>) -> Vec<u16> {
    if W { super::util::wstr_units(e, a, max) } else { super::util::astr_bytes(e, a, max).into_iter().map(|b| b as u16).collect() }
}

/// Writes units (narrow: low bytes) without a terminator.
pub fn write_str<const W: bool>(e: &mut Emu, a: u32, s: &[u16]) {
    if W {
        write_units(e, a, s);
    } else {
        let b: Vec<u8> = s.iter().map(|&u| u as u8).collect();
        mem::write(e, a, &b);
    }
}

fn sign(o: Ordering) -> ApiResult {
    ApiResult::Ret(match o {
        Ordering::Less => -1i32 as u32,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    })
}

/// Compares two strings, optionally case-folded and limited to `n` units.
fn compare<const W: bool>(e: &mut Emu, a: u32, b: u32, n: Option<usize>, icase: bool) -> Ordering {
    let lim = n.unwrap_or(usize::MAX);
    let u = unit::<W>();
    for k in 0..lim {
        let (x, y) = (rd::<W>(e, a.wrapping_add(k as u32 * u)), rd::<W>(e, b.wrapping_add(k as u32 * u)));
        let (x, y) = if icase { (fold(x, W), fold(y, W)) } else { (x, y) };
        if x != y || x == 0 || e.kernel.pending_fault.is_some() {
            return x.cmp(&y);
        }
    }
    Ordering::Equal
}

fn s_len<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(read_str::<W>(e, c.regs[0], None).len() as u32)
}

fn s_cpy<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s) = (c.regs[0], c.regs[1]);
    let mut v = read_str::<W>(e, s, None);
    v.push(0);
    write_str::<W>(e, d, &v);
    ApiResult::Ret(d)
}

/// strncpy: copies at most n units and pads with NULs up to n (no terminator if src is longer).
fn s_ncpy<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s, n) = (c.regs[0], c.regs[1], c.regs[2] as usize);
    let v = read_str::<W>(e, s, Some(n));
    write_str::<W>(e, d, &v);
    // Pad in guest memory instead of building an n-unit host buffer: a huge n must fault in the guest like the
    // real strncpy, not exhaust host memory.
    let pad = (n - v.len()) as u64 * unit::<W>() as u64;
    if pad > 0 {
        mem::fill(e, d.wrapping_add(v.len() as u32 * unit::<W>()), pad.min(u32::MAX as u64) as usize, 0);
    }
    ApiResult::Ret(d)
}

fn s_cat<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s) = (c.regs[0], c.regs[1]);
    let dl = read_str::<W>(e, d, None).len() as u32;
    let mut v = read_str::<W>(e, s, None);
    v.push(0);
    write_str::<W>(e, d + dl * unit::<W>(), &v);
    ApiResult::Ret(d)
}

/// strncat: appends at most n units, always terminates.
fn s_ncat<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s, n) = (c.regs[0], c.regs[1], c.regs[2] as usize);
    let dl = read_str::<W>(e, d, None).len() as u32;
    let mut v = read_str::<W>(e, s, Some(n));
    v.push(0);
    write_str::<W>(e, d + dl * unit::<W>(), &v);
    ApiResult::Ret(d)
}

fn s_cmp<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    sign(compare::<W>(e, c.regs[0], c.regs[1], None, false))
}
fn s_ncmp<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    sign(compare::<W>(e, c.regs[0], c.regs[1], Some(c.regs[2] as usize), false))
}
fn s_icmp<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    sign(compare::<W>(e, c.regs[0], c.regs[1], None, true))
}
fn s_nicmp<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    sign(compare::<W>(e, c.regs[0], c.regs[1], Some(c.regs[2] as usize), true))
}

/// strchr: the terminator itself can be searched for.
fn s_chr<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (s, ch) = (c.regs[0], if W { c.regs[1] as u16 } else { c.regs[1] as u8 as u16 });
    let v = read_str::<W>(e, s, None);
    let pos = if ch == 0 { Some(v.len()) } else { v.iter().position(|&u| u == ch) };
    ApiResult::Ret(pos.map_or(0, |p| s + p as u32 * unit::<W>()))
}

fn s_rchr<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (s, ch) = (c.regs[0], if W { c.regs[1] as u16 } else { c.regs[1] as u8 as u16 });
    let v = read_str::<W>(e, s, None);
    let pos = if ch == 0 { Some(v.len()) } else { v.iter().rposition(|&u| u == ch) };
    ApiResult::Ret(pos.map_or(0, |p| s + p as u32 * unit::<W>()))
}

fn s_str<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (s, n) = (c.regs[0], c.regs[1]);
    let hay = read_str::<W>(e, s, None);
    let needle = read_str::<W>(e, n, None);
    if needle.is_empty() {
        return ApiResult::Ret(s);
    }
    let pos = hay.windows(needle.len()).position(|w| w == needle.as_slice());
    ApiResult::Ret(pos.map_or(0, |p| s + p as u32 * unit::<W>()))
}

fn s_spn<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = read_str::<W>(e, c.regs[0], None);
    let set = read_str::<W>(e, c.regs[1], None);
    ApiResult::Ret(s.iter().take_while(|u| set.contains(u)).count() as u32)
}

fn s_cspn<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = read_str::<W>(e, c.regs[0], None);
    let set = read_str::<W>(e, c.regs[1], None);
    ApiResult::Ret(s.iter().take_while(|u| !set.contains(u)).count() as u32)
}

fn s_pbrk<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.regs[0];
    let s = read_str::<W>(e, p, None);
    let set = read_str::<W>(e, c.regs[1], None);
    let pos = s.iter().position(|u| set.contains(u));
    ApiResult::Ret(pos.map_or(0, |i| p + i as u32 * unit::<W>()))
}

/// strtok/wcstok (CE has the two-argument form): per-thread position in `CrtState`.
fn s_tok<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (s, delim) = (c.regs[0], c.regs[1]);
    let u = unit::<W>();
    let mut p = if s != 0 {
        s
    } else {
        let saved = if W { e.crt.wcstok.get(&c.tid) } else { e.crt.strtok.get(&c.tid) };
        match saved.copied() {
            Some(p) if p != 0 => p,
            _ => return ApiResult::Ret(0),
        }
    };
    let set = read_str::<W>(e, delim, None);
    while rd::<W>(e, p) != 0 && set.contains(&rd::<W>(e, p)) {
        p += u;
    }
    let save = |e: &mut Emu, v: u32| {
        if W {
            e.crt.wcstok.insert(c.tid, v);
        } else {
            e.crt.strtok.insert(c.tid, v);
        }
    };
    if rd::<W>(e, p) == 0 {
        save(e, 0);
        return ApiResult::Ret(0);
    }
    let start = p;
    loop {
        let ch = rd::<W>(e, p);
        if ch == 0 || e.kernel.pending_fault.is_some() {
            save(e, p);
            break;
        }
        if set.contains(&ch) {
            wr::<W>(e, p, 0);
            save(e, p + u);
            break;
        }
        p += u;
    }
    ApiResult::Ret(start)
}

/// _strdup/_wcsdup: malloc'd copy (NULL for NULL).
fn s_dup<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = c.regs[0];
    if s == 0 {
        return ApiResult::Ret(0);
    }
    let mut v = read_str::<W>(e, s, None);
    v.push(0);
    let p = crate::kernel::heap_alloc(e, v.len() as u32 * unit::<W>(), false);
    if p != 0 {
        write_str::<W>(e, p, &v);
    }
    ApiResult::Ret(p)
}

/// In-place case conversion (_wcslwr/_wcsupr, ASCII for narrow). Returns the string.
fn s_case<const W: bool, const UPPER: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = c.regs[0];
    let v: Vec<u16> = read_str::<W>(e, s, None)
        .into_iter()
        .map(|u| match (W, UPPER) {
            (true, true) => super::ctype::to_upper_w(u),
            (true, false) => super::ctype::to_lower_w(u),
            (false, true) => (u as u8).to_ascii_uppercase() as u16,
            (false, false) => (u as u8).to_ascii_lowercase() as u16,
        })
        .collect();
    write_str::<W>(e, s, &v);
    ApiResult::Ret(s)
}

fn s_rev<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let s = c.regs[0];
    let mut v = read_str::<W>(e, s, None);
    v.reverse();
    write_str::<W>(e, s, &v);
    ApiResult::Ret(s)
}

/// _wcsnset(s, ch, n): sets the first min(n, len) units to ch.
fn s_nset<const W: bool>(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (s, ch, n) = (c.regs[0], c.regs[1] as u16, c.regs[2] as usize);
    let len = read_str::<W>(e, s, Some(n)).len();
    write_str::<W>(e, s, &vec![ch; len]);
    ApiResult::Ret(s)
}

// ── memory ──

fn m_cpy(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, s, n) = (c.regs[0], c.regs[1], c.regs[2]);
    mem::copy(e, d, s, n as usize);
    ApiResult::Ret(d)
}

fn m_set(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (d, v, n) = (c.regs[0], c.regs[1], c.regs[2]);
    mem::fill(e, d, n as usize, v as u8);
    ApiResult::Ret(d)
}

/// memcmp/memchr work through guest memory a page at a time: they stop at the first difference / match like the real
/// functions (never touching a page past it), and a large `n` costs no host buffer of that size.
fn page_chunk(addrs: &[u32], remaining: usize) -> usize {
    use wince_core::abi::{PAGE_MASK, PAGE_SIZE};
    addrs.iter().map(|&a| (PAGE_SIZE - (a & PAGE_MASK)) as usize).fold(remaining, usize::min)
}

/// Compares two byte slices like memcmp (or _memicmp with ASCII folding).
pub fn mem_order(x: &[u8], y: &[u8], icase: bool) -> Ordering {
    if icase {
        x.iter().map(u8::to_ascii_lowercase).cmp(y.iter().map(u8::to_ascii_lowercase))
    } else {
        x.cmp(y)
    }
}

fn m_cmp_impl(e: &mut Emu, c: &ApiCall, icase: bool) -> ApiResult {
    let (a, b, n) = (c.regs[0], c.regs[1], c.regs[2] as usize);
    let mut off = 0usize;
    while off < n {
        let (pa, pb) = (a.wrapping_add(off as u32), b.wrapping_add(off as u32));
        let k = page_chunk(&[pa, pb], n - off);
        let x = mem::read(e, pa, k);
        let y = mem::read(e, pb, k);
        let o = mem_order(&x, &y, icase);
        if o != Ordering::Equal || e.kernel.pending_fault.is_some() {
            return sign(o);
        }
        off += k;
    }
    sign(Ordering::Equal)
}

fn m_chr(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (s, ch, n) = (c.regs[0], c.regs[1] as u8, c.regs[2] as usize);
    let mut off = 0usize;
    while off < n {
        let at = s.wrapping_add(off as u32);
        let k = page_chunk(&[at], n - off);
        let v = mem::read(e, at, k);
        if let Some(p) = v.iter().position(|&b| b == ch) {
            return ApiResult::Ret(at + p as u32);
        }
        if e.kernel.pending_fault.is_some() {
            break;
        }
        off += k;
    }
    ApiResult::Ret(0)
}

pub fn register(t: &mut ApiTable) {
    def(t, "strlen", s_len::<false>);
    def(t, "wcslen", s_len::<true>);
    def(t, "strcpy", s_cpy::<false>);
    def(t, "wcscpy", s_cpy::<true>);
    def(t, "strncpy", s_ncpy::<false>);
    def(t, "wcsncpy", s_ncpy::<true>);
    def(t, "strcat", s_cat::<false>);
    def(t, "wcscat", s_cat::<true>);
    def(t, "strncat", s_ncat::<false>);
    def(t, "wcsncat", s_ncat::<true>);
    def(t, "strcmp", s_cmp::<false>);
    def(t, "wcscmp", s_cmp::<true>);
    def(t, "strncmp", s_ncmp::<false>);
    def(t, "wcsncmp", s_ncmp::<true>);
    def(t, "_stricmp", s_icmp::<false>);
    def(t, "_wcsicmp", s_icmp::<true>);
    def(t, "_strnicmp", s_nicmp::<false>);
    def(t, "_wcsnicmp", s_nicmp::<true>);
    def(t, "strchr", s_chr::<false>);
    def(t, "wcschr", s_chr::<true>);
    def(t, "strrchr", s_rchr::<false>);
    def(t, "wcsrchr", s_rchr::<true>);
    def(t, "strstr", s_str::<false>);
    def(t, "wcsstr", s_str::<true>);
    def(t, "strspn", s_spn::<false>);
    def(t, "wcsspn", s_spn::<true>);
    def(t, "strcspn", s_cspn::<false>);
    def(t, "wcscspn", s_cspn::<true>);
    def(t, "strpbrk", s_pbrk::<false>);
    def(t, "wcspbrk", s_pbrk::<true>);
    def(t, "strtok", s_tok::<false>);
    def(t, "wcstok", s_tok::<true>);
    def(t, "_strdup", s_dup::<false>);
    def(t, "_wcsdup", s_dup::<true>);
    def(t, "_wcslwr", s_case::<true, false>);
    def(t, "_wcsupr", s_case::<true, true>);
    def(t, "_wcsrev", s_rev::<true>);
    def(t, "_wcsnset", s_nset::<true>);
    def(t, "memcpy", m_cpy);
    def(t, "memmove", m_cpy);
    def(t, "memset", m_set);
    def(t, "memcmp", |e, c| m_cmp_impl(e, c, false));
    def(t, "_memicmp", |e, c| m_cmp_impl(e, c, true));
    def(t, "memchr", m_chr);
}
