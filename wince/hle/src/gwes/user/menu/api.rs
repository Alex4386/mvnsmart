//! Menu APIs: LoadMenuW, CreateMenu, CreatePopupMenu, DestroyMenu, AppendMenuW, InsertMenuW, DeleteMenu,
//! RemoveMenu, CheckMenuItem, EnableMenuItem, GetSubMenu, Get/SetMenuItemInfoW, DrawMenuBar.

use super::model::MenuItem;
use crate::api::{ApiCall, ApiResult};
use crate::emu::Emu;
use crate::gwes::user::constants::*;
use crate::gwes::user::{class, paint, tree};
use crate::loader::{self, ResId};
use crate::mem;

/// Loads a MENU resource into menu objects.
pub fn load_menu(emu: &mut Emu, hinst: u32, name: &ResId) -> Option<u32> {
    let (addr, size) = loader::find_resource(emu, hinst, &ResId::Id(RT_MENU), name)?;
    let data = mem::read(emu, addr, size as usize);
    emu.user.menus.load(&data)
}

pub fn api_load_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (hinst, name) = (c.arg(emu, 0), c.arg(emu, 1));
    let id = loader::read_res_id(emu, name);
    match load_menu(emu, hinst, &id) {
        Some(h) => ApiResult::Ret(h),
        None => {
            c.set_last_error(emu, ERROR_RESOURCE_NAME_NOT_FOUND);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_create_menu(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(emu.user.menus.create(false))
}

pub fn api_create_popup_menu(emu: &mut Emu, _c: &mut ApiCall) -> ApiResult {
    ApiResult::Ret(emu.user.menus.create(true))
}

pub fn api_destroy_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let ok = emu.user.menus.destroy(h);
    if !ok {
        c.set_last_error(emu, ERROR_INVALID_MENU_HANDLE);
    }
    ApiResult::bool(ok)
}

/// An item described by MF_* flags and the AppendMenu/InsertMenu id and data arguments.
pub fn item_from_flags(emu: &mut Emu, flags: u32, id: u32, data: u32) -> MenuItem {
    let mut it = MenuItem { state: flags & (MF_GRAYED | MF_DISABLED | MF_CHECKED), ..Default::default() };
    it.ftype = flags & (MF_MENUBREAK | MF_MENUBARBREAK);
    if flags & MF_POPUP != 0 {
        it.submenu = id;
    } else {
        it.id = id;
    }
    if flags & MF_SEPARATOR != 0 {
        it.ftype |= MFT_SEPARATOR;
    } else if flags & MF_OWNERDRAW != 0 {
        it.ftype |= MFT_OWNERDRAW;
        it.data = data;
    } else if flags & MF_BITMAP != 0 {
        it.ftype |= MFT_BITMAP;
        it.data = data;
    } else if data != 0 {
        it.text = mem::wstr(emu, data, None);
    }
    it
}

pub fn api_append_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, flags, id, data) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    let it = item_from_flags(emu, flags, id, data);
    match emu.user.menus.get_mut(h) {
        Some(m) => {
            m.items.push(it);
            ApiResult::Ret(1)
        }
        None => {
            c.set_last_error(emu, ERROR_INVALID_MENU_HANDLE);
            ApiResult::Ret(0)
        }
    }
}

pub fn api_insert_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, pos, flags, id, data) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3), c.arg(emu, 4));
    let it = item_from_flags(emu, flags, id, data);
    let target = if flags & MF_BYPOSITION != 0 {
        let len = emu.user.menus.get(h).map(|m| m.items.len());
        len.map(|n| (h, (pos as usize).min(n)))
    } else {
        emu.user.menus.find(h, pos, false)
    };
    match target.and_then(|(m, i)| emu.user.menus.get_mut(m).map(|m| (m, i))) {
        Some((m, i)) => {
            m.items.insert(i, it);
            ApiResult::Ret(1)
        }
        None => ApiResult::Ret(0),
    }
}

fn remove(emu: &mut Emu, c: &ApiCall, destroy: bool) -> ApiResult {
    let (h, item, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some((m, i)) = emu.user.menus.find(h, item, flags & MF_BYPOSITION != 0) else { return ApiResult::Ret(0) };
    let it = emu.user.menus.get_mut(m).unwrap().items.remove(i);
    if destroy && it.submenu != 0 {
        emu.user.menus.destroy(it.submenu);
    }
    ApiResult::Ret(1)
}

pub fn api_delete_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    remove(emu, c, true)
}

pub fn api_remove_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    remove(emu, c, false)
}

pub fn api_check_menu_item(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, item, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some((m, i)) = emu.user.menus.find(h, item, flags & MF_BYPOSITION != 0) else { return ApiResult::Ret(0xFFFF_FFFF) };
    let it = &mut emu.user.menus.get_mut(m).unwrap().items[i];
    let old = it.state & MF_CHECKED;
    it.state = (it.state & !MF_CHECKED) | (flags & MF_CHECKED);
    ApiResult::Ret(old)
}

pub fn api_enable_menu_item(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, item, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2));
    let Some((m, i)) = emu.user.menus.find(h, item, flags & MF_BYPOSITION != 0) else { return ApiResult::Ret(0xFFFF_FFFF) };
    let it = &mut emu.user.menus.get_mut(m).unwrap().items[i];
    let old = it.state & (MF_GRAYED | MF_DISABLED);
    it.state = (it.state & !(MF_GRAYED | MF_DISABLED)) | (flags & (MF_GRAYED | MF_DISABLED));
    ApiResult::Ret(old)
}

pub fn api_get_sub_menu(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, pos) = (c.arg(emu, 0), c.arg(emu, 1));
    ApiResult::Ret(emu.user.menus.get(h).and_then(|m| m.items.get(pos as usize)).map_or(0, |it| it.submenu))
}

pub fn api_get_menu_item_info(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, item, by_pos, p) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) != 0, c.arg(emu, 3));
    let Some((m, i)) = emu.user.menus.find(h, item, by_pos) else { return ApiResult::Ret(0) };
    let it = emu.user.menus.get(m).unwrap().items[i].clone();
    let mask = mem::r32(emu, p + 4);
    if mask & MIIM_TYPE != 0 {
        mem::w32(emu, p + 8, it.ftype);
        if it.ftype & (MFT_SEPARATOR | MFT_BITMAP | MFT_OWNERDRAW) == 0 {
            let buf = mem::r32(emu, p + 36);
            let cch = mem::r32(emu, p + 40);
            // With a buffer, cch returns the characters copied; without one (or cch 0), the length needed.
            let n = if buf != 0 && cch > 0 {
                mem::write_wstr(emu, buf, &it.text, Some(cch as usize)) as u32
            } else {
                it.text.encode_utf16().count() as u32
            };
            mem::w32(emu, p + 40, n);
        } else {
            mem::w32(emu, p + 36, it.data);
        }
    }
    if mask & MIIM_STATE != 0 {
        mem::w32(emu, p + 12, it.state);
    }
    if mask & MIIM_ID != 0 {
        mem::w32(emu, p + 16, it.id);
    }
    if mask & MIIM_SUBMENU != 0 {
        mem::w32(emu, p + 20, it.submenu);
    }
    if mask & MIIM_CHECKMARKS != 0 {
        mem::w32(emu, p + 24, it.bmp_checked);
        mem::w32(emu, p + 28, it.bmp_unchecked);
    }
    if mask & MIIM_DATA != 0 {
        mem::w32(emu, p + 32, it.data);
    }
    ApiResult::Ret(1)
}

pub fn api_set_menu_item_info(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, item, by_pos, p) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2) != 0, c.arg(emu, 3));
    let Some((m, i)) = emu.user.menus.find(h, item, by_pos) else { return ApiResult::Ret(0) };
    let f: Vec<u32> = (0..11).map(|k| mem::r32(emu, p + 4 * k)).collect();
    let text = if f[1] & MIIM_TYPE != 0 && f[2] & (MFT_SEPARATOR | MFT_BITMAP | MFT_OWNERDRAW) == 0 && f[9] != 0 {
        Some(mem::wstr(emu, f[9], None))
    } else {
        None
    };
    let it = &mut emu.user.menus.get_mut(m).unwrap().items[i];
    let mask = f[1];
    if mask & MIIM_TYPE != 0 {
        it.ftype = f[2];
        match text {
            Some(t) => it.text = t,
            None => it.data = f[9],
        }
    }
    if mask & MIIM_STATE != 0 {
        it.state = f[3];
    }
    if mask & MIIM_ID != 0 {
        it.id = f[4];
    }
    if mask & MIIM_SUBMENU != 0 {
        it.submenu = f[5];
    }
    if mask & MIIM_CHECKMARKS != 0 {
        it.bmp_checked = f[6];
        it.bmp_unchecked = f[7];
    }
    if mask & MIIM_DATA != 0 {
        it.data = f[8];
    }
    ApiResult::Ret(1)
}

/// DrawMenuBar: CE menus live in command bars; redraw the window's command bars.
pub fn api_draw_menu_bar(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    let Some(w) = tree::win(&emu.user, h) else { return ApiResult::Ret(0) };
    let kids = w.children.clone();
    for k in kids {
        if class::builtin_kind(&emu.user, k) == Some(crate::gwes::user::types::InternalProc::CommandBar) {
            paint::invalidate(emu, k, None, true);
        }
    }
    paint::invalidate_frame(emu, h);
    ApiResult::Ret(1)
}
