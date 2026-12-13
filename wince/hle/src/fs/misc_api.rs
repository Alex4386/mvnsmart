//! CE property databases (unsupported: they fail cleanly) and ws2.dll WSAStartup/WSACleanup.

use super::constants::*;
use super::guest::fail;
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::mem;

const DLL: &str = "coredll.dll";
const WS2: &str = "ws2.dll";
const WSA_DESCRIPTION: &str = "WinSock 2.0";
const WSA_STATUS: &str = "Running";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "CeCreateDatabase", db_fail_zero);
    t.def(DLL, "CeDeleteDatabase", db_fail_zero);
    t.def(DLL, "CeFindFirstDatabase", db_fail_handle);
    t.def(DLL, "CeFindNextDatabase", db_fail_zero);
    t.def(DLL, "CeOidGetInfo", db_fail_zero);
    t.def(DLL, "CeOpenDatabase", db_fail_handle);
    t.def(DLL, "CeReadRecordProps", db_fail_zero);
    t.def(DLL, "CeSeekDatabase", db_fail_zero);
    t.def(DLL, "CeSetDatabaseInfo", db_fail_zero);
    t.def(DLL, "CeWriteRecordProps", db_fail_zero);
    t.def(WS2, "WSAStartup", wsa_startup);
    t.def(WS2, "WSACleanup", wsa_cleanup);
}

/// Database calls returning a CEOID/BOOL/count: 0 with ERROR_NOT_SUPPORTED.
fn db_fail_zero(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    fail(emu, c, ERROR_NOT_SUPPORTED, 0)
}

/// Database calls returning a HANDLE: INVALID_HANDLE_VALUE with ERROR_NOT_SUPPORTED.
fn db_fail_handle(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    fail(emu, c, ERROR_NOT_SUPPORTED, INVALID_HANDLE_VALUE)
}

/// The version WSAStartup grants for a request (LOBYTE major, HIBYTE minor), or None if unsupported.
pub fn wsa_version(requested: u32) -> Option<u32> {
    let req = requested & 0xFFFF;
    let (major, minor) = (req & 0xFF, req >> 8);
    if major == 0 {
        return None;
    }
    if (major, minor) > (2, 2) { Some(WSA_HIGH_VERSION) } else { Some(req) }
}

/// WSADATA image for a granted version.
pub fn wsadata_bytes(version: u32) -> Vec<u8> {
    let mut v = vec![0u8; WSADATA_OFF_VENDOR as usize + 4];
    v[0..2].copy_from_slice(&(version as u16).to_le_bytes());
    v[2..4].copy_from_slice(&(WSA_HIGH_VERSION as u16).to_le_bytes());
    let d = WSADATA_OFF_DESC as usize;
    v[d..d + WSA_DESCRIPTION.len()].copy_from_slice(WSA_DESCRIPTION.as_bytes());
    let s = WSADATA_OFF_STATUS as usize;
    v[s..s + WSA_STATUS.len()].copy_from_slice(WSA_STATUS.as_bytes());
    let m = WSADATA_OFF_MAXSOCK as usize;
    v[m..m + 2].copy_from_slice(&(WSA_MAX_SOCKETS as u16).to_le_bytes());
    let u = WSADATA_OFF_MAXUDP as usize;
    v[u..u + 2].copy_from_slice(&(WSA_MAX_UDP_DG as u16).to_le_bytes());
    v
}

/// WSAStartup(wVersionRequested, lpWSAData): returns the error code directly.
fn wsa_startup(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let requested = c.arg(emu, 0);
    let out = c.arg(emu, 1);
    if out == 0 {
        return ApiResult::Ret(WSAEFAULT);
    }
    let Some(version) = wsa_version(requested) else {
        mem::write(emu, out, &wsadata_bytes(WSA_HIGH_VERSION));
        return ApiResult::Ret(WSAVERNOTSUPPORTED);
    };
    mem::write(emu, out, &wsadata_bytes(version));
    emu.fs.wsa_starts += 1;
    ApiResult::Ret(0)
}

/// WSACleanup(): SOCKET_ERROR with WSANOTINITIALISED if WSAStartup was not called.
fn wsa_cleanup(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    if emu.fs.wsa_starts == 0 {
        return fail(emu, c, WSANOTINITIALISED, SOCKET_ERROR);
    }
    emu.fs.wsa_starts -= 1;
    ApiResult::Ret(0)
}
