//! Serial (COMn:) handles: opening, blocking ReadFile with COMMTIMEOUTS, and the Comm* APIs.

use super::constants::*;
use super::guest::{classify, fail, write_opt32, Target};
use super::serial::{read_plan, read_step, ReadStep};
use super::SerialHandle;
use crate::api::{ApiCall, ApiResult, ApiTable, WaitSpec};
use crate::emu::Emu;
use crate::platform::LogLevel;
use crate::{kernel, mem};

const DLL: &str = "coredll.dll";

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "SetCommState", set_comm_state);
    t.def(DLL, "GetCommState", get_comm_state);
    t.def(DLL, "SetupComm", setup_comm);
    t.def(DLL, "PurgeComm", purge_comm);
    t.def(DLL, "SetCommMask", set_comm_mask);
    t.def(DLL, "GetCommMask", get_comm_mask);
    t.def(DLL, "SetCommTimeouts", set_comm_timeouts);
    t.def(DLL, "GetCommTimeouts", get_comm_timeouts);
    t.def(DLL, "ClearCommError", clear_comm_error);
    t.def(DLL, "EscapeCommFunction", escape_comm_function);
    t.def(DLL, "GetCommModemStatus", get_comm_modem_status);
    t.def(DLL, "WaitCommEvent", wait_comm_event);
}

/// CreateFileW on a serial device ("COMn:", or a GPS output device such as "GPD0:").
pub fn open_port(emu: &mut Emu, c: &ApiCall, name: &str) -> ApiResult {
    let stream = emu.cfg.gps.stream_for(name);
    match stream {
        Some(_) => emu.log(LogLevel::Info, "serial", &format!("{name} opened: GPS data goes there")),
        // Usually the program's GPS port: without an output set for it, it never sees a fix.
        None => emu.log(LogLevel::Warn, "serial", &format!("{name} opened, but no GPS output is set for it (add {name} to the GPS outputs if the program reads GPS there)")),
    }
    let id = emu.fs.serial.open(name, stream);
    let h = kernel::handle_alloc(emu, Box::new(SerialHandle { port: id }));
    c.set_last_error(emu, ERROR_SUCCESS);
    ApiResult::Ret(h)
}

/// ReadFile on a serial port. Idempotent until it commits: it only consumes bytes when it returns.
pub fn serial_read(emu: &mut Emu, c: &ApiCall, port: u32, buf: u32, n: u32, pread: u32) -> ApiResult {
    let Some(p) = emu.fs.serial.ports.get(&port) else { return fail(emu, c, ERROR_INVALID_HANDLE, 0) };
    let plan = read_plan(&p.timeouts, n);
    let avail = emu.fs.serial.available(port).unwrap_or(0);
    let now = emu.plat.now_ms();
    let start = if c.retry == 0 {
        emu.fs.serial.pending_reads.insert(c.tid, now);
        now
    } else {
        *emu.fs.serial.pending_reads.get(&c.tid).unwrap_or(&now)
    };
    match read_step(plan, avail, c.timed_out, now - start) {
        ReadStep::Return => {
            emu.fs.serial.pending_reads.remove(&c.tid);
            let data = emu.fs.serial.read(port, n as usize);
            if !data.is_empty() {
                mem::write(emu, buf, &data);
            }
            write_opt32(emu, pread, data.len() as u32);
            ApiResult::Ret(1)
        }
        ReadStep::Block { min_bytes, timeout_ms } => {
            let min = min_bytes as u64;
            ApiResult::Block(WaitSpec {
                until: Some(Box::new(move |e: &Emu| e.fs.serial.available(port).is_none_or(|a| a >= min))),
                timeout_ms,
            })
        }
    }
}

fn port_arg(emu: &mut Emu, c: &ApiCall) -> Option<u32> {
    let h = c.arg(emu, 0);
    match classify(emu, h) {
        Target::Serial(p) if emu.fs.serial.ports.contains_key(&p) => Some(p),
        _ => None,
    }
}

macro_rules! with_port {
    ($emu:ident, $c:ident, $p:ident) => {
        let Some($p) = port_arg($emu, $c) else { return fail($emu, $c, ERROR_INVALID_HANDLE, 0) };
    };
}

/// SetCommState(hFile, lpDCB)
fn set_comm_state(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let ptr = c.arg(emu, 1);
    if ptr == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let bytes = mem::read(emu, ptr, DCB_SIZE);
    if let Some(port) = emu.fs.serial.ports.get_mut(&p) {
        port.dcb.copy_from_slice(&bytes);
        port.dcb[0..4].copy_from_slice(&(DCB_SIZE as u32).to_le_bytes());
    }
    ApiResult::Ret(1)
}

/// GetCommState(hFile, lpDCB)
fn get_comm_state(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let ptr = c.arg(emu, 1);
    if ptr == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let dcb = emu.fs.serial.ports[&p].dcb;
    mem::write(emu, ptr, &dcb);
    ApiResult::Ret(1)
}

/// SetupComm(hFile, dwInQueue, dwOutQueue)
fn setup_comm(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let (inq, outq) = (c.arg(emu, 1), c.arg(emu, 2));
    if let Some(port) = emu.fs.serial.ports.get_mut(&p) {
        port.in_queue = inq;
        port.out_queue = outq;
    }
    ApiResult::Ret(1)
}

/// PurgeComm(hFile, dwFlags)
fn purge_comm(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let flags = c.arg(emu, 1);
    if flags & !(PURGE_TXABORT | PURGE_RXABORT | PURGE_TXCLEAR | PURGE_RXCLEAR) != 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    if flags & PURGE_RXCLEAR != 0 {
        emu.fs.serial.purge_rx(p);
    }
    ApiResult::Ret(1)
}

/// SetCommMask(hFile, dwEvtMask). A pending WaitCommEvent returns with a zero mask.
fn set_comm_mask(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let mask = c.arg(emu, 1);
    if let Some(port) = emu.fs.serial.ports.get_mut(&p) {
        port.mask = mask;
        port.mask_gen = port.mask_gen.wrapping_add(1);
    }
    ApiResult::Ret(1)
}

/// GetCommMask(hFile, lpEvtMask)
fn get_comm_mask(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let ptr = c.arg(emu, 1);
    let mask = emu.fs.serial.ports[&p].mask;
    write_opt32(emu, ptr, mask);
    ApiResult::Ret(1)
}

/// SetCommTimeouts(hFile, lpCommTimeouts)
fn set_comm_timeouts(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let ptr = c.arg(emu, 1);
    if ptr == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let mut t = [0u32; 5];
    for (i, v) in t.iter_mut().enumerate() {
        *v = mem::r32(emu, ptr + 4 * i as u32);
    }
    if let Some(port) = emu.fs.serial.ports.get_mut(&p) {
        port.timeouts = t;
    }
    ApiResult::Ret(1)
}

/// GetCommTimeouts(hFile, lpCommTimeouts)
fn get_comm_timeouts(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let ptr = c.arg(emu, 1);
    if ptr == 0 {
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let t = emu.fs.serial.ports[&p].timeouts;
    for (i, v) in t.iter().enumerate() {
        mem::w32(emu, ptr + 4 * i as u32, *v);
    }
    ApiResult::Ret(1)
}

/// ClearCommError(hFile, lpErrors, lpStat). COMSTAT = { DWORD flags; DWORD cbInQue; DWORD cbOutQue; }.
fn clear_comm_error(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, p);
    let (perr, pstat) = (c.arg(emu, 1), c.arg(emu, 2));
    let avail = emu.fs.serial.available(p).unwrap_or(0);
    let errors = emu.fs.serial.ports.get_mut(&p).map_or(0, |port| std::mem::take(&mut port.errors));
    write_opt32(emu, perr, errors);
    if pstat != 0 {
        mem::w32(emu, pstat, 0);
        mem::w32(emu, pstat + 4, avail.min(u32::MAX as u64) as u32);
        mem::w32(emu, pstat + 8, 0);
    }
    ApiResult::Ret(1)
}

/// EscapeCommFunction(hFile, dwFunc): modem lines are virtual; every function succeeds.
fn escape_comm_function(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, _p);
    ApiResult::Ret(1)
}

/// GetCommModemStatus(hFile, lpModemStat): a GPS receiver with CTS, DSR and carrier up.
fn get_comm_modem_status(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    with_port!(emu, c, _p);
    let ptr = c.arg(emu, 1);
    write_opt32(emu, ptr, MS_CTS_ON | MS_DSR_ON | MS_RLSD_ON);
    ApiResult::Ret(1)
}

/// WaitCommEvent(hFile, lpEvtMask, lpOverlapped): blocks until a monitored event (EV_RXCHAR: data buffered;
/// EV_RXFLAG: the buffered data holds the DCB EvtChar) or until SetCommMask changes the mask (then *lpEvtMask = 0).
fn wait_comm_event(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let pmask = c.arg(emu, 1);
    let Some(p) = port_arg(emu, c) else {
        emu.fs.serial.pending_waits.remove(&c.tid);
        return fail(emu, c, ERROR_INVALID_HANDLE, 0);
    };
    let (mask, mask_gen) = {
        let port = &emu.fs.serial.ports[&p];
        (port.mask, port.mask_gen)
    };
    if c.retry == 0 {
        emu.fs.serial.pending_waits.insert(c.tid, mask_gen);
    }
    let captured = *emu.fs.serial.pending_waits.get(&c.tid).unwrap_or(&mask_gen);
    if mask_gen != captured {
        emu.fs.serial.pending_waits.remove(&c.tid);
        write_opt32(emu, pmask, 0);
        return ApiResult::Ret(1);
    }
    if mask == 0 {
        emu.fs.serial.pending_waits.remove(&c.tid);
        return fail(emu, c, ERROR_INVALID_PARAMETER, 0);
    }
    let events = emu.fs.serial.pending_events(p);
    if events != 0 {
        emu.fs.serial.pending_waits.remove(&c.tid);
        write_opt32(emu, pmask, events);
        return ApiResult::Ret(1);
    }
    ApiResult::Block(WaitSpec {
        until: Some(Box::new(move |e: &Emu| match e.fs.serial.ports.get(&p) {
            None => true,
            Some(port) => port.mask_gen != captured || e.fs.serial.pending_events(p) != 0,
        })),
        timeout_ms: None,
    })
}
