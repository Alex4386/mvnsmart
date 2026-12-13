//! qsort: a stable bottom-up merge sort over guest memory. Elements are merged back and forth between the array and
//! a temporary guest buffer, so the comparator always receives pointers into guest memory.

use super::util::def;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::{kernel, mem};

/// The two buffers of the merge sort: `false` = the caller's array, `true` = the temporary buffer.
pub trait SortBackend {
    /// Compares element `i` with element `j`, both in buffer `in_tmp`.
    fn cmp(&mut self, in_tmp: bool, i: usize, j: usize) -> i32;
    /// Copies `count` elements from buffer `from_tmp` index `i` to the other buffer index `j`.
    fn copy(&mut self, from_tmp: bool, i: usize, j: usize, count: usize);
}

/// Sorts `n` elements. Stable: equal elements keep their order. Ends with the result in the array.
pub fn merge_sort(n: usize, b: &mut dyn SortBackend) {
    if n < 2 {
        return;
    }
    let mut src_tmp = false;
    let mut width = 1;
    while width < n {
        let mut lo = 0;
        while lo < n {
            let mid = (lo + width).min(n);
            let hi = (lo + 2 * width).min(n);
            let (mut i, mut j, mut k) = (lo, mid, lo);
            while i < mid && j < hi {
                if b.cmp(src_tmp, i, j) <= 0 {
                    b.copy(src_tmp, i, k, 1);
                    i += 1;
                } else {
                    b.copy(src_tmp, j, k, 1);
                    j += 1;
                }
                k += 1;
            }
            if i < mid {
                b.copy(src_tmp, i, k, mid - i);
                k += mid - i;
            }
            if j < hi {
                b.copy(src_tmp, j, k, hi - j);
            }
            lo = hi;
        }
        src_tmp = !src_tmp;
        width *= 2;
    }
    if src_tmp {
        b.copy(true, 0, 0, n);
    }
}

struct GuestSort<'a> {
    e: &'a mut Emu,
    base: u32,
    tmp: u32,
    width: u32,
    cmp: u32,
}

impl GuestSort<'_> {
    fn addr(&self, in_tmp: bool, i: usize) -> u32 {
        (if in_tmp { self.tmp } else { self.base }).wrapping_add(i as u32 * self.width)
    }
}

impl SortBackend for GuestSort<'_> {
    fn cmp(&mut self, in_tmp: bool, i: usize, j: usize) -> i32 {
        let (a, b) = (self.addr(in_tmp, i), self.addr(in_tmp, j));
        kernel::call_guest(self.e, self.cmp, &[a, b]) as i32
    }
    fn copy(&mut self, from_tmp: bool, i: usize, j: usize, count: usize) {
        let (s, d) = (self.addr(from_tmp, i), self.addr(!from_tmp, j));
        mem::copy(self.e, d, s, count * self.width as usize);
    }
}

/// qsort(base, num, width, compare)
fn q_sort(e: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (base, num, width, cmp) = (c.regs[0], c.regs[1] as usize, c.regs[2], c.regs[3]);
    if num < 2 || width == 0 {
        return ApiResult::Void;
    }
    let Some(bytes) = (num as u64).checked_mul(width as u64).filter(|&b| b <= u32::MAX as u64) else {
        return ApiResult::Void;
    };
    let tmp = kernel::heap_alloc(e, bytes as u32, false);
    if tmp == 0 {
        e.log(crate::platform::LogLevel::Error, "crt", "qsort: out of memory for the merge buffer");
        return ApiResult::Void;
    }
    merge_sort(num, &mut GuestSort { e, base, tmp, width, cmp });
    kernel::heap_free(e, tmp);
    ApiResult::Void
}

pub fn register(t: &mut ApiTable) {
    def(t, "qsort", q_sort);
}

#[cfg(test)]
mod tests {
    use super::*;

    struct VecSort {
        a: Vec<(i32, usize)>,
        t: Vec<(i32, usize)>,
        cmps: usize,
    }
    impl SortBackend for VecSort {
        fn cmp(&mut self, in_tmp: bool, i: usize, j: usize) -> i32 {
            self.cmps += 1;
            let v = if in_tmp { &self.t } else { &self.a };
            v[i].0 - v[j].0
        }
        fn copy(&mut self, from_tmp: bool, i: usize, j: usize, count: usize) {
            for k in 0..count {
                if from_tmp {
                    self.a[j + k] = self.t[i + k];
                } else {
                    self.t[j + k] = self.a[i + k];
                }
            }
        }
    }

    fn sorted(keys: &[i32]) -> Vec<(i32, usize)> {
        let a: Vec<(i32, usize)> = keys.iter().copied().zip(0..).collect();
        let mut s = VecSort { t: a.clone(), a, cmps: 0 };
        merge_sort(keys.len(), &mut s);
        s.a
    }

    #[test]
    fn sorts_and_is_stable() {
        for n in 0..40 {
            let keys: Vec<i32> = (0..n).map(|i| (i * 7919) % 13).collect();
            let got = sorted(&keys);
            let mut want: Vec<(i32, usize)> = keys.iter().copied().zip(0..).collect();
            want.sort_by_key(|p| p.0); // std sort_by_key is stable
            assert_eq!(got, want, "n = {n}");
        }
    }
}
