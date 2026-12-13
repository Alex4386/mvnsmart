//! A guest heap allocator with all metadata on the host side: best-fit over free blocks, 8-byte granularity,
//! coalescing within a segment, in-place growth and shrink. It only manages address ranges; `heap_api` supplies
//! segments (VM reservations) and touches guest memory.

use std::collections::{BTreeMap, BTreeSet};

pub const ALIGN: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Used {
    /// Bytes reserved for the block (multiple of ALIGN).
    block: u32,
    /// Bytes the caller asked for (HeapSize / LocalSize).
    req: u32,
}

#[derive(Default)]
pub struct HeapCore {
    /// segment base -> size
    segments: BTreeMap<u32, u32>,
    free_by_addr: BTreeMap<u32, u32>,
    free_by_size: BTreeSet<(u32, u32)>,
    used: BTreeMap<u32, Used>,
}

pub fn block_size(req: u32) -> Option<u32> {
    req.max(1).checked_add(ALIGN - 1).map(|v| v & !(ALIGN - 1))
}

impl HeapCore {
    pub fn add_segment(&mut self, base: u32, size: u32) {
        debug_assert!(base.is_multiple_of(ALIGN) && size.is_multiple_of(ALIGN));
        self.segments.insert(base, size);
        self.insert_free(base, size);
    }

    pub fn segments(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.segments.iter().map(|(&b, &s)| (b, s))
    }

    fn segment_of(&self, addr: u32) -> Option<(u32, u32)> {
        let (&b, &s) = self.segments.range(..=addr).next_back()?;
        (addr < b + s).then_some((b, s))
    }

    fn insert_free(&mut self, addr: u32, size: u32) {
        self.free_by_addr.insert(addr, size);
        self.free_by_size.insert((size, addr));
    }

    fn remove_free(&mut self, addr: u32) -> Option<u32> {
        let size = self.free_by_addr.remove(&addr)?;
        self.free_by_size.remove(&(size, addr));
        Some(size)
    }

    /// Best fit. None when no free block is large enough (the caller then adds a segment).
    pub fn alloc(&mut self, req: u32) -> Option<u32> {
        let need = block_size(req)?;
        let &(size, addr) = self.free_by_size.range((need, 0)..).next()?;
        self.remove_free(addr);
        if size > need {
            self.insert_free(addr + need, size - need);
        }
        self.used.insert(addr, Used { block: need, req });
        Some(addr)
    }

    /// Requested size of a live block.
    pub fn size(&self, addr: u32) -> Option<u32> {
        self.used.get(&addr).map(|u| u.req)
    }

    pub fn contains_block(&self, addr: u32) -> bool {
        self.used.contains_key(&addr)
    }

    pub fn owns(&self, addr: u32) -> bool {
        self.segment_of(addr).is_some()
    }

    /// Frees a block and coalesces it with free neighbours in the same segment. Returns the freed block size.
    pub fn free(&mut self, addr: u32) -> Option<u32> {
        let u = self.used.remove(&addr)?;
        self.release_range(addr, u.block);
        Some(u.block)
    }

    fn release_range(&mut self, addr: u32, size: u32) {
        let (sb, ss) = self.segment_of(addr).expect("block inside a segment");
        let (mut start, mut len) = (addr, size);
        if let Some((&pa, &ps)) = self.free_by_addr.range(..addr).next_back()
            && pa + ps == addr
            && pa >= sb
        {
            self.remove_free(pa);
            start = pa;
            len += ps;
        }
        let end = start + len;
        if end < sb + ss
            && let Some(ns) = self.free_by_addr.get(&end).copied()
        {
            self.remove_free(end);
            len += ns;
        }
        self.insert_free(start, len);
    }

    /// Resizes a block in place (shrinking always succeeds; growing uses the following free block).
    pub fn resize_in_place(&mut self, addr: u32, req: u32) -> bool {
        let Some(u) = self.used.get(&addr).copied() else { return false };
        let Some(need) = block_size(req) else { return false };
        if need <= u.block {
            if need < u.block {
                self.release_range(addr + need, u.block - need);
            }
            self.used.insert(addr, Used { block: need, req });
            return true;
        }
        let end = addr + u.block;
        let (sb, ss) = self.segment_of(addr).expect("segment");
        if end >= sb + ss {
            return false;
        }
        let Some(ns) = self.free_by_addr.get(&end).copied() else { return false };
        if u.block + ns < need {
            return false;
        }
        self.remove_free(end);
        let rest = u.block + ns - need;
        if rest > 0 {
            self.insert_free(addr + need, rest);
        }
        self.used.insert(addr, Used { block: need, req });
        true
    }

    /// Segments (other than the first) that are now entirely free; they are removed from the heap.
    pub fn take_empty_segments(&mut self) -> Vec<(u32, u32)> {
        let first = self.segments.keys().next().copied();
        let empty: Vec<(u32, u32)> = self
            .segments
            .iter()
            .filter(|(b, s)| Some(**b) != first && self.free_by_addr.get(b) == Some(s))
            .map(|(&b, &s)| (b, s))
            .collect();
        for &(b, _) in &empty {
            self.remove_free(b);
            self.segments.remove(&b);
        }
        empty
    }

    pub fn used_bytes(&self) -> u64 {
        self.used.values().map(|u| u.block as u64).sum()
    }

    pub fn free_bytes(&self) -> u64 {
        self.free_by_addr.values().map(|&s| s as u64).sum()
    }

    pub fn live_blocks(&self) -> usize {
        self.used.len()
    }
}
