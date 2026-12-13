//! String and accelerator resources: LoadStringW (with the CE cchBufferMax == 0 quirk), LoadAcceleratorsW,
//! TranslateAcceleratorW.

use super::constants::*;
use super::message::read_msg;
use super::wndproc::send;
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::loader::{self, ResId};
use crate::mem;

/// One ACCELTABLEENTRY (fFlags, wAnsi/key, wId).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Accel {
    pub flags: u16,
    pub key: u16,
    pub cmd: u16,
}

/// Locates string `index` (0..16) in an RT_STRING block: (byte offset of its characters, length in units).
pub fn string_in_block(data: &[u8], index: u32) -> Option<(usize, usize)> {
    let mut p = 0usize;
    for i in 0..16 {
        let len = u16::from_le_bytes([*data.get(p)?, *data.get(p + 1)?]) as usize;
        if i == index {
            return (p + 2 + 2 * len <= data.len()).then_some((p + 2, len));
        }
        p += 2 + 2 * len;
    }
    None
}

/// Parses an RT_ACCELERATOR resource (8-byte entries, the last flagged 0x80).
pub fn parse_accels(data: &[u8]) -> Vec<Accel> {
    let mut v = Vec::new();
    for e in data.chunks_exact(8) {
        let w = |i: usize| u16::from_le_bytes([e[i], e[i + 1]]);
        v.push(Accel { flags: w(0) & !ACCEL_LAST, key: w(2), cmd: w(4) });
        if w(0) & ACCEL_LAST != 0 {
            break;
        }
    }
    v
}

/// The command an accelerator table maps a key message to.
pub fn match_accel(table: &[Accel], msg: u32, code: u32, shift: bool, ctrl: bool, alt: bool) -> Option<u16> {
    let virt = matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN);
    let chr = matches!(msg, WM_CHAR | WM_SYSCHAR);
    table
        .iter()
        .find(|a| {
            let is_virt = a.flags & FVIRTKEY != 0;
            if virt && is_virt {
                a.key as u32 == code
                    && (a.flags & FSHIFT != 0) == shift
                    && (a.flags & FCONTROL != 0) == ctrl
                    && (a.flags & FALT != 0) == alt
            } else if chr && !is_virt {
                a.key as u32 == code && ((a.flags & FALT != 0) == (msg == WM_SYSCHAR))
            } else {
                false
            }
        })
        .map(|a| a.cmd)
}

pub fn api_load_string(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, id, buf, cch) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let block = ResId::Id(((id >> 4) + 1) as u16);
    let found = loader::find_resource(emu, hinst, &ResId::Id(RT_STRING), &block).and_then(|(addr, size)| {
        let data = mem::read(emu, addr, size as usize);
        string_in_block(&data, id & 15).filter(|&(_, len)| len > 0).map(|(off, len)| (addr + off as u32, len))
    });
    if buf == 0 {
        return ApiResult::Ret(0);
    }
    match load_string_action(found, cch) {
        LoadString::NotFound => {
            if cch > 0 {
                mem::w16(emu, buf, 0);
            }
            c.set_last_error(emu, ERROR_RESOURCE_NAME_NOT_FOUND);
            ApiResult::Ret(0)
        }
        LoadString::StorePointer { ptr, len } => {
            mem::w32(emu, buf, ptr);
            ApiResult::Ret(len)
        }
        LoadString::Copy { from, units } => {
            mem::copy(emu, buf, from, 2 * units);
            mem::w16(emu, buf + 2 * units as u32, 0);
            ApiResult::Ret(units as u32)
        }
    }
}

/// What LoadStringW does for a located string (guest address and length) and a buffer size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadString {
    NotFound,
    /// CE quirk for cchBufferMax == 0: store a read-only pointer to the (not NUL-terminated) resource string.
    StorePointer { ptr: u32, len: u32 },
    /// Copy `units` characters and a NUL (truncated to cchBufferMax - 1).
    Copy { from: u32, units: usize },
}

pub fn load_string_action(found: Option<(u32, usize)>, cch: u32) -> LoadString {
    match found {
        None => LoadString::NotFound,
        Some((ptr, len)) if cch == 0 => LoadString::StorePointer { ptr, len: len as u32 },
        Some((from, len)) => LoadString::Copy { from, units: len.min(cch as usize - 1) },
    }
}

pub fn api_load_accelerators(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, name) = (c.arg(emu, 0), c.arg(emu, 1));
    let id = loader::read_res_id(emu, name);
    let Some((addr, size)) = loader::find_resource(emu, hinst, &ResId::Id(RT_ACCELERATOR), &id) else {
        c.set_last_error(emu, ERROR_RESOURCE_NAME_NOT_FOUND);
        return ApiResult::Ret(0);
    };
    let data = mem::read(emu, addr, size as usize);
    let table = parse_accels(&data);
    emu.user.next_accel += 4;
    let h = emu.user.next_accel;
    emu.user.accels.insert(h, table);
    ApiResult::Ret(h)
}

pub fn api_translate_accelerator(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    emu.user.cur_tid = c.tid;
    let (hwnd, hacc, p) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some(table) = emu.user.accels.get(&hacc).cloned() else { return ApiResult::Ret(0) };
    let m = read_msg(emu, p);
    let down = |vk: u32| emu.user.keys.get(vk as usize).is_some_and(|k| k & 0x80 != 0);
    let (shift, ctrl, alt) = (down(VK_SHIFT), down(VK_CONTROL), down(VK_MENU));
    match match_accel(&table, m.msg, m.wparam, shift, ctrl, alt) {
        Some(cmd) if super::tree::exists(&emu.user, hwnd) => {
            send(emu, hwnd, WM_COMMAND, cmd as u32 | (1 << 16), 0);
            ApiResult::Ret(1)
        }
        _ => ApiResult::Ret(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(strings: &[&str]) -> Vec<u8> {
        let mut v = Vec::new();
        for i in 0..16 {
            let s = strings.get(i).copied().unwrap_or("");
            let u: Vec<u16> = s.encode_utf16().collect();
            v.extend_from_slice(&(u.len() as u16).to_le_bytes());
            for x in u {
                v.extend_from_slice(&x.to_le_bytes());
            }
        }
        v
    }

    #[test]
    fn string_table_lookup() {
        let d = block(&["", "Hello", "", "경로 안내"]);
        assert_eq!(string_in_block(&d, 0), Some((2, 0)));
        assert_eq!(string_in_block(&d, 1), Some((4, 5)));
        let (off, len) = string_in_block(&d, 3).unwrap();
        let units: Vec<u16> = d[off..off + 2 * len].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16_lossy(&units), "경로 안내");
        assert_eq!(string_in_block(&d[..10], 3), None);
    }

    #[test]
    fn load_string_quirk_and_truncation() {
        assert_eq!(load_string_action(Some((0x1000, 5)), 0), LoadString::StorePointer { ptr: 0x1000, len: 5 });
        assert_eq!(load_string_action(Some((0x1000, 5)), 3), LoadString::Copy { from: 0x1000, units: 2 });
        assert_eq!(load_string_action(Some((0x1000, 5)), 64), LoadString::Copy { from: 0x1000, units: 5 });
        assert_eq!(load_string_action(None, 64), LoadString::NotFound);
    }

    #[test]
    fn accelerators() {
        let mut d = Vec::new();
        for (f, k, id) in [(FVIRTKEY | FCONTROL, 0x4F, 100u16), (0, 'q' as u16, 101), (FVIRTKEY | ACCEL_LAST, VK_ESCAPE as u16, 102)] {
            for w in [f, k, id, 0] {
                d.extend_from_slice(&w.to_le_bytes());
            }
        }
        d.extend_from_slice(&[0xAA; 8]);
        let t = parse_accels(&d);
        assert_eq!(t.len(), 3);
        assert_eq!(match_accel(&t, WM_KEYDOWN, 0x4F, false, true, false), Some(100));
        assert_eq!(match_accel(&t, WM_KEYDOWN, 0x4F, false, false, false), None);
        assert_eq!(match_accel(&t, WM_CHAR, 'q' as u32, false, false, false), Some(101));
        assert_eq!(match_accel(&t, WM_KEYDOWN, VK_ESCAPE, false, false, false), Some(102));
    }
}
