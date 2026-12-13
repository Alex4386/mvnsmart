//! Window classes: the built-in classes and RegisterClassW, UnregisterClassW, GetClassInfoW, GetClassNameW,
//! GetClassLongW, SetClassLongW. Class atoms share the USER atom table with RegisterWindowMessageW.

use super::constants::*;
use super::types::*;
use super::wndproc::{proc_addr, resolve_proc};
use super::{misc, tree, UserState};
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::mem;

/// A class (or window) name argument: a string or a MAKEINTATOM value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClassRef {
    Name(String),
    Atom(u32),
}

pub fn read_class_ref(emu: &mut Emu, ptr: u32) -> ClassRef {
    if ptr < 0x10000 { ClassRef::Atom(ptr) } else { ClassRef::Name(mem::wstr(emu, ptr, Some(256))) }
}

/// Built-in classes: (name, procedure, class style, window extra bytes, background colour index + 1 or 0).
const BUILTIN: &[(&str, InternalProc, u32, u32, u32)] = &[
    ("BUTTON", InternalProc::Button, CS_DBLCLKS | CS_PARENTDC | CS_HREDRAW | CS_VREDRAW, 0, 0),
    ("STATIC", InternalProc::Static, CS_PARENTDC, 0, 0),
    ("EDIT", InternalProc::Edit, CS_DBLCLKS | CS_PARENTDC, 0, 0),
    ("LISTBOX", InternalProc::ListBox, CS_DBLCLKS | CS_PARENTDC, 0, 0),
    ("COMBOBOX", InternalProc::ComboBox, CS_DBLCLKS | CS_PARENTDC | CS_HREDRAW | CS_VREDRAW, 0, 0),
    ("ComboLBox", InternalProc::ComboLBox, CS_DBLCLKS, 0, 0),
    ("SCROLLBAR", InternalProc::ScrollBar, CS_DBLCLKS | CS_PARENTDC | CS_HREDRAW | CS_VREDRAW, 0, 0),
    ("#32770", InternalProc::Dialog, 0, DLGWINDOWEXTRA, COLOR_BTNFACE + 1),
    ("#32768", InternalProc::Menu, 0, 0, COLOR_MENU + 1),
    (TOOLBARCLASSNAME, InternalProc::CommandBar, CS_DBLCLKS, 0, COLOR_BTNFACE + 1),
];

/// Atom of "#32770" and "#32768" (MAKEINTATOM of the number, as on Windows).
fn fixed_atom(name: &str) -> Option<u32> {
    name.strip_prefix('#').and_then(|n| n.parse::<u32>().ok()).filter(|&n| n > 0 && n < 0x10000)
}

pub fn register_builtin_classes(emu: &mut Emu) {
    for &(name, p, style, extra, brush) in BUILTIN {
        let atom = fixed_atom(name).unwrap_or_else(|| misc::atom_add(&mut emu.user, name));
        emu.user.classes.push(Some(Class {
            name: name.to_string(),
            atom,
            style,
            proc_: Proc::Internal(p),
            cls_extra: Vec::new(),
            wnd_extra: extra,
            hinstance: 0,
            icon: 0,
            cursor: 0,
            brush,
            menu_name: 0,
            builtin: true,
        }));
    }
}

/// Index of a class; application classes take precedence over built-in ones with the same name.
pub fn find_class(u: &UserState, r: &ClassRef) -> Option<usize> {
    let matches = |c: &Class| match r {
        ClassRef::Name(n) => c.name.eq_ignore_ascii_case(n) || fixed_atom(n).is_some_and(|a| a == c.atom),
        ClassRef::Atom(a) => c.atom == *a,
    };
    let find = |builtin: bool| u.classes.iter().position(|c| c.as_ref().is_some_and(|c| c.builtin == builtin && matches(c)));
    find(false).or_else(|| find(true))
}

pub fn class_of(u: &UserState, idx: usize) -> Option<&Class> {
    u.classes.get(idx).and_then(|c| c.as_ref())
}

/// The built-in procedure of a window's class (to recognise built-in controls even when subclassed).
pub fn builtin_kind(u: &UserState, hwnd: u32) -> Option<InternalProc> {
    let w = tree::win(u, hwnd)?;
    match class_of(u, w.class)?.proc_ {
        Proc::Internal(p) => Some(p),
        Proc::Guest(_) => None,
    }
}

/// Registers an application class. Returns the atom, or None if the name is taken.
pub fn register_class(u: &mut UserState, mut class: Class) -> Option<u32> {
    if find_class(u, &ClassRef::Name(class.name.clone())).is_some_and(|i| !u.classes[i].as_ref().unwrap().builtin) {
        return None;
    }
    class.atom = fixed_atom(&class.name).unwrap_or_else(|| misc::atom_add(u, &class.name));
    let atom = class.atom;
    u.classes.push(Some(class));
    Some(atom)
}

pub fn api_register_class(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let f: Vec<u32> = (0..10).map(|i| mem::r32(emu, p + 4 * i)).collect();
    let name = match read_class_ref(emu, f[9]) {
        ClassRef::Name(n) => n,
        ClassRef::Atom(a) => misc::atom_name(&emu.user, a).unwrap_or_else(|| format!("#{a}")),
    };
    let proc_ = resolve_proc(emu, f[1]);
    let class = Class {
        name,
        atom: 0,
        style: f[0],
        proc_,
        cls_extra: vec![0; f[2].min(0x1000) as usize],
        wnd_extra: f[3].min(0x1000),
        hinstance: f[4],
        icon: f[5],
        cursor: f[6],
        brush: f[7],
        menu_name: f[8],
        builtin: false,
    };
    match register_class(&mut emu.user, class) {
        Some(a) => ApiResult::Ret(a),
        None => {
            c.set_last_error(emu, ERROR_CLASS_ALREADY_EXISTS);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_unregister_class(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    let r = read_class_ref(emu, p);
    let Some(idx) = find_class(&emu.user, &r) else {
        c.set_last_error(emu, ERROR_CLASS_DOES_NOT_EXIST);
        return ApiResult::Ret(0);
    };
    if emu.user.classes[idx].as_ref().unwrap().builtin {
        c.set_last_error(emu, ERROR_CLASS_DOES_NOT_EXIST);
        return ApiResult::Ret(0);
    }
    if emu.user.windows.values().any(|w| w.class == idx) {
        c.set_last_error(emu, ERROR_CLASS_HAS_WINDOWS);
        return ApiResult::Ret(0);
    }
    emu.user.classes[idx] = None;
    ApiResult::Ret(1)
}

pub fn api_get_class_info(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let name_ptr = c.arg(emu, 1);
    let out = c.arg(emu, 2);
    let r = read_class_ref(emu, name_ptr);
    let Some(cls) = find_class(&emu.user, &r).and_then(|i| class_of(&emu.user, i)).cloned() else {
        c.set_last_error(emu, ERROR_CLASS_DOES_NOT_EXIST);
        return ApiResult::Ret(0);
    };
    let wp = proc_addr(emu, cls.proc_);
    let vals = [
        cls.style,
        wp,
        cls.cls_extra.len() as u32,
        cls.wnd_extra,
        cls.hinstance,
        cls.icon,
        cls.cursor,
        cls.brush,
        cls.menu_name,
        name_ptr,
    ];
    for (i, v) in vals.iter().enumerate() {
        mem::w32(emu, out + 4 * i as u32, *v);
    }
    ApiResult::Ret(1)
}

pub fn api_get_class_name(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let hwnd = c.arg(emu, 0);
    let buf = c.arg(emu, 1);
    let cch = c.arg(emu, 2) as usize;
    let Some(name) = tree::win(&emu.user, hwnd).and_then(|w| class_of(&emu.user, w.class)).map(|c| c.name.clone()) else {
        c.set_last_error(emu, ERROR_INVALID_WINDOW_HANDLE);
        return ApiResult::Ret(0);
    };
    if cch == 0 {
        return ApiResult::Ret(0);
    }
    ApiResult::Ret(mem::write_wstr(emu, buf, &name, Some(cch)) as u32)
}

fn class_long(emu: &mut Emu, hwnd: u32, idx: i32, set: Option<u32>) -> Option<u32> {
    let ci = tree::win(&emu.user, hwnd)?.class;
    let cls = class_of(&emu.user, ci)?.clone();
    let old = match idx {
        GCL_MENUNAME => cls.menu_name,
        GCL_HBRBACKGROUND => cls.brush,
        GCL_HCURSOR => cls.cursor,
        GCL_HICON => cls.icon,
        GCL_CBWNDEXTRA => cls.wnd_extra,
        GCL_CBCLSEXTRA => cls.cls_extra.len() as u32,
        GCL_WNDPROC => proc_addr(emu, cls.proc_),
        GCL_STYLE => cls.style,
        i if i >= 0 && (i as usize) + 4 <= cls.cls_extra.len() => {
            let i = i as usize;
            u32::from_le_bytes(cls.cls_extra[i..i + 4].try_into().unwrap())
        }
        _ => return None,
    };
    if let Some(v) = set {
        let newp = if idx == GCL_WNDPROC { Some(resolve_proc(emu, v)) } else { None };
        let c = emu.user.classes[ci].as_mut()?;
        match idx {
            GCL_MENUNAME => c.menu_name = v,
            GCL_HBRBACKGROUND => c.brush = v,
            GCL_HCURSOR => c.cursor = v,
            GCL_HICON => c.icon = v,
            GCL_WNDPROC => c.proc_ = newp.unwrap(),
            GCL_STYLE => c.style = v,
            GCL_CBWNDEXTRA | GCL_CBCLSEXTRA => return None,
            i => {
                let i = i as usize;
                c.cls_extra[i..i + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    Some(old)
}

pub fn api_get_class_long(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, i) = (c.arg(emu, 0), c.arg_i(emu, 1));
    match class_long(emu, h, i, None) {
        Some(v) => ApiResult::Ret(v),
        None => {
            c.set_last_error(emu, ERROR_INVALID_INDEX);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_set_class_long(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, i, v) = (c.arg(emu, 0), c.arg_i(emu, 1), c.arg(emu, 2));
    match class_long(emu, h, i, Some(v)) {
        Some(v) => ApiResult::Ret(v),
        None => {
            c.set_last_error(emu, ERROR_INVALID_INDEX);
            ApiResult::Ret(0)
        }
    }
}
