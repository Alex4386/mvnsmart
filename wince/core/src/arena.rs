//! Frame arena: host memory that backs guest pages.
//!
//! Memory comes in chunks that are never moved or freed before the arena is dropped, so host offsets and host
//! pointers stay valid for the lifetime of the Core. A host offset is an opaque u32 in a private 4 GiB "offset space"
//! that is carved into 4 MiB slots; each chunk covers one or more consecutive slots. Offset 0 is never handed out
//! and means "out of memory".

use crate::abi::{PAGE_MASK, PAGE_SHIFT, PAGE_SIZE};
use std::alloc::{Layout, alloc_zeroed, dealloc};

const SLOT_SHIFT: u32 = 22;
const SLOT_BYTES: u64 = 1 << SLOT_SHIFT;
const SLOT_MASK: u32 = (1 << SLOT_SHIFT) - 1;
const SLOT_COUNT: usize = 1 << (32 - SLOT_SHIFT);
const FRAMES_PER_SLOT: u64 = SLOT_BYTES / PAGE_SIZE as u64;
const NO_CHUNK: u16 = u16::MAX;

struct Chunk {
    ptr: *mut u8,
    layout: Layout,
}

pub struct Arena {
    /// Host address of the start of each slot (null if the slot is unused).
    slot_base: Box<[*mut u8; SLOT_COUNT]>,
    /// Owning chunk of each slot.
    slot_chunk: Box<[u16; SLOT_COUNT]>,
    chunks: Vec<Chunk>,
    next_slot: u32,
    /// Bump region [bump, bump_end) of the newest chunk, never handed out yet (and therefore zero).
    bump: u64,
    bump_end: u64,
    /// Single frames that are free (zeroed again when handed out).
    free: Vec<u32>,
    /// One bit per frame of the used part of the offset space: set while the frame is allocated.
    used: Vec<u64>,
    in_use: u32,
}

impl Arena {
    pub fn new() -> Arena {
        Arena {
            slot_base: boxed_array(core::ptr::null_mut()),
            slot_chunk: boxed_array(NO_CHUNK),
            chunks: Vec::new(),
            next_slot: 0,
            bump: 0,
            bump_end: 0,
            free: Vec::new(),
            used: Vec::new(),
            in_use: 0,
        }
    }

    /// Host pointer for a host offset, or None if no chunk backs it. The rest of the 4 MiB slot is valid too, so a
    /// page-aligned offset yields a pointer to a whole valid page.
    #[inline(always)]
    pub fn host(&self, off: u32) -> Option<*mut u8> {
        let base = self.slot_base[(off >> SLOT_SHIFT) as usize];
        if base.is_null() {
            return None;
        }
        // SAFETY: a non-null slot base points at SLOT_BYTES valid bytes of its chunk.
        Some(unsafe { base.add((off & SLOT_MASK) as usize) })
    }

    /// The bytes [off, off + len) if they lie inside one chunk.
    pub fn slice(&mut self, off: u32, len: usize) -> Option<&mut [u8]> {
        let chunk = self.slot_chunk[(off >> SLOT_SHIFT) as usize];
        if chunk == NO_CHUNK {
            return None;
        }
        if len > 0 {
            let last = off as u64 + len as u64 - 1;
            if last > u32::MAX as u64 || self.slot_chunk[(last >> SLOT_SHIFT) as usize] != chunk {
                return None;
            }
        }
        let p = self.host(off)?;
        // SAFETY: [off, off + len) is inside one live chunk (checked above); chunks are contiguous across their slots.
        Some(unsafe { core::slice::from_raw_parts_mut(p, len) })
    }

    /// Adds a chunk of at least `frames` frames and makes it the bump region. The unused rest of the previous bump
    /// region goes to the free list.
    fn new_chunk(&mut self, frames: u64) -> bool {
        // The first chunk starts at offset 0, which is never handed out: make room for it.
        let frames = frames + (self.next_slot == 0) as u64;
        let bytes = (frames * PAGE_SIZE as u64).div_ceil(SLOT_BYTES).max(1) * SLOT_BYTES;
        let slots = bytes / SLOT_BYTES;
        if self.next_slot as u64 + slots > SLOT_COUNT as u64 || bytes > isize::MAX as u64 {
            return false;
        }
        let Ok(layout) = Layout::from_size_align(bytes as usize, PAGE_SIZE as usize) else {
            return false;
        };
        // SAFETY: the layout has a non-zero size.
        let ptr = unsafe { alloc_zeroed(layout) };
        if ptr.is_null() {
            return false;
        }
        while self.bump < self.bump_end {
            self.free.push(self.bump as u32);
            self.bump += PAGE_SIZE as u64;
        }
        let id = self.chunks.len() as u16;
        self.chunks.push(Chunk { ptr, layout });
        let first = self.next_slot as u64;
        for k in 0..slots {
            let s = (first + k) as usize;
            // SAFETY: k * SLOT_BYTES < bytes, the chunk size.
            self.slot_base[s] = unsafe { ptr.add((k * SLOT_BYTES) as usize) };
            self.slot_chunk[s] = id;
        }
        self.next_slot += slots as u32;
        let start = first * SLOT_BYTES;
        // Offset 0 is reserved as the failure value.
        self.bump = start.max(PAGE_SIZE as u64);
        self.bump_end = start + bytes;
        let words = (self.next_slot as u64 * FRAMES_PER_SLOT).div_ceil(64) as usize;
        self.used.resize(words, 0);
        true
    }

    fn mark(&mut self, off: u32, used: bool) {
        let f = (off >> PAGE_SHIFT) as usize;
        if used {
            self.used[f / 64] |= 1 << (f % 64);
        } else {
            self.used[f / 64] &= !(1 << (f % 64));
        }
    }

    fn is_used(&self, off: u32) -> bool {
        let f = (off >> PAGE_SHIFT) as usize;
        self.used.get(f / 64).is_some_and(|w| w & (1 << (f % 64)) != 0)
    }

    /// One zeroed frame, or 0 when out of memory.
    pub fn alloc_frame(&mut self) -> u32 {
        if let Some(f) = self.free.pop() {
            if let Some(p) = self.host(f) {
                // SAFETY: a frame offset is page aligned, so the page lies inside its slot.
                unsafe { core::ptr::write_bytes(p, 0, PAGE_SIZE as usize) };
            }
            self.mark(f, true);
            self.in_use += 1;
            return f;
        }
        self.alloc_frames(1)
    }

    /// `count` zeroed frames that are contiguous in host memory, or 0. Each frame can later be freed on its own.
    /// A run of freed frames inside one chunk is reused before fresh memory is taken, so create/destroy cycles of
    /// contiguous blocks do not grow the arena.
    pub fn alloc_frames(&mut self, count: u32) -> u32 {
        if count == 0 {
            return 0;
        }
        if count > 1
            && let Some(off) = self.take_free_run(count)
        {
            return off;
        }
        let bytes = count as u64 * PAGE_SIZE as u64;
        if self.bump + bytes > self.bump_end && !self.new_chunk(count as u64) {
            return 0;
        }
        debug_assert!(self.bump + bytes <= self.bump_end);
        let off = self.bump as u32;
        self.bump += bytes;
        for i in 0..count {
            self.mark(off + i * PAGE_SIZE, true);
        }
        self.in_use += count;
        off
    }

    /// Takes `count` free frames with consecutive offsets inside one chunk (hence contiguous on the host), zeroed.
    fn take_free_run(&mut self, count: u32) -> Option<u32> {
        let n = count as usize;
        if self.free.len() < n {
            return None;
        }
        self.free.sort_unstable();
        let mut start = 0;
        for i in 0..self.free.len() {
            if i > start {
                let (prev, cur) = (self.free[i - 1], self.free[i]);
                let adjacent = prev as u64 + PAGE_SIZE as u64 == cur as u64
                    && self.slot_chunk[(prev >> SLOT_SHIFT) as usize] == self.slot_chunk[(cur >> SLOT_SHIFT) as usize];
                if !adjacent {
                    start = i;
                }
            }
            if i + 1 - start == n {
                let off = self.free[start];
                self.free.drain(start..=i);
                if let Some(p) = self.host(off) {
                    // SAFETY: the n frames are consecutive inside one chunk, which is contiguous across its slots.
                    unsafe { core::ptr::write_bytes(p, 0, n * PAGE_SIZE as usize) };
                }
                for k in 0..count {
                    self.mark(off + k * PAGE_SIZE, true);
                }
                self.in_use += count;
                return Some(off);
            }
        }
        None
    }

    /// Returns a frame to the allocator. Offsets that are not allocated frames are ignored.
    pub fn free_frame(&mut self, off: u32) {
        if off == 0 || off & PAGE_MASK != 0 || !self.is_used(off) {
            return;
        }
        self.mark(off, false);
        self.free.push(off);
        self.in_use -= 1;
    }

    pub fn frames_in_use(&self) -> u32 {
        self.in_use
    }
}

impl Default for Arena {
    fn default() -> Self {
        Arena::new()
    }
}

impl Drop for Arena {
    fn drop(&mut self) {
        for c in self.chunks.drain(..) {
            // SAFETY: allocated in new_chunk with exactly this layout and never freed before.
            unsafe { dealloc(c.ptr, c.layout) };
        }
    }
}

fn boxed_array<T: Copy, const N: usize>(v: T) -> Box<[T; N]> {
    match vec![v; N].into_boxed_slice().try_into() {
        Ok(b) => b,
        Err(_) => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_distinct_zeroed_and_reused() {
        let mut a = Arena::new();
        let f1 = a.alloc_frame();
        let f2 = a.alloc_frame();
        assert!(f1 != 0 && f2 != 0 && f1 != f2);
        assert_eq!(f1 & PAGE_MASK, 0);
        a.slice(f1, 4096).unwrap().fill(0xAB);
        assert_eq!(a.frames_in_use(), 2);
        a.free_frame(f1);
        a.free_frame(f1); // double free is ignored
        assert_eq!(a.frames_in_use(), 1);
        let f3 = a.alloc_frame();
        assert_eq!(f3, f1);
        assert!(a.slice(f3, 4096).unwrap().iter().all(|&b| b == 0));
    }

    #[test]
    fn contiguous_and_large_allocations() {
        let mut a = Arena::new();
        let small = a.alloc_frame();
        // Bigger than a chunk: gets its own multi-slot chunk.
        let big = a.alloc_frames(3000);
        assert!(big != 0);
        let s = a.slice(big, 3000 * 4096).unwrap();
        s[0] = 1;
        s[3000 * 4096 - 1] = 2;
        // Host pointers of earlier frames never move.
        let p_small = a.host(small).unwrap();
        let more = a.alloc_frames(700);
        assert!(more != 0);
        assert_eq!(a.host(small).unwrap(), p_small);
        assert_eq!(a.frames_in_use(), 1 + 3000 + 700);
        // A slice may not leave its chunk.
        assert!(a.slice(small, 64 << 20).is_none());
        assert!(a.slice(0xfff0_0000, 16).is_none());
    }
}
