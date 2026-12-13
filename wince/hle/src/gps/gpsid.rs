//! gpsapi.dll: the GPS Intermediate Driver API (gpsapi.h). Only loadable when Config::gps.api is set. Reports the
//! host's fix as GPS_POSITION and signals the events of every open handle on each new fix.

use super::fix::{Fix, MAX_CHANNELS, MS_TO_KNOTS};
use crate::api::{ApiCall, ApiResult, ApiTable};
use crate::emu::Emu;
use crate::kernel::constants::{ERROR_INVALID_HANDLE, ERROR_INVALID_PARAMETER, ERROR_SUCCESS};
use crate::kernel::time::{filetime_to_systemtime, unix_ms_to_filetime, write_systemtime};
use crate::kernel::{self, KernelObject};
use crate::mem;

const DLL: &str = "gpsapi.dll";

pub const GPS_VERSION_1: u32 = 1;
/// sizeof(GPS_POSITION) and sizeof(GPS_DEVICE). Later GPSIDs also take larger, "extended" structs; we fill the
/// documented part of those.
pub const GPS_POSITION_SIZE: u32 = 344;
pub const GPS_DEVICE_SIZE: u32 = 216;
const GPS_MAX_PREFIX_NAME: usize = 16;
const GPS_MAX_FRIENDLY_NAME: usize = 64;

pub const GPS_VALID_UTC_TIME: u32 = 0x1;
pub const GPS_VALID_LATITUDE: u32 = 0x2;
pub const GPS_VALID_LONGITUDE: u32 = 0x4;
pub const GPS_VALID_SPEED: u32 = 0x8;
pub const GPS_VALID_HEADING: u32 = 0x10;
pub const GPS_VALID_ALTITUDE_WRT_SEA_LEVEL: u32 = 0x40;
pub const GPS_VALID_ALTITUDE_WRT_ELLIPSOID: u32 = 0x80;
pub const GPS_VALID_POSITION_DILUTION_OF_PRECISION: u32 = 0x100;
pub const GPS_VALID_HORIZONTAL_DILUTION_OF_PRECISION: u32 = 0x200;
pub const GPS_VALID_VERTICAL_DILUTION_OF_PRECISION: u32 = 0x400;
pub const GPS_VALID_SATELLITE_COUNT: u32 = 0x800;
pub const GPS_VALID_SATELLITES_USED_PRNS: u32 = 0x1000;
pub const GPS_VALID_SATELLITES_IN_VIEW: u32 = 0x2000;
pub const GPS_VALID_SATELLITES_IN_VIEW_PRNS: u32 = 0x4000;
pub const GPS_VALID_SATELLITES_IN_VIEW_ELEVATION: u32 = 0x8000;
pub const GPS_VALID_SATELLITES_IN_VIEW_AZIMUTH: u32 = 0x10000;
pub const GPS_VALID_SATELLITES_IN_VIEW_SIGNAL_TO_NOISE_RATIO: u32 = 0x20000;

/// GPS_FIX_QUALITY, GPS_FIX_TYPE, GPS_FIX_SELECTION.
const GPS_FIX_QUALITY_UNKNOWN: u32 = 0;
const GPS_FIX_QUALITY_GPS: u32 = 1;
const GPS_FIX_UNKNOWN: u32 = 0;
const GPS_FIX_2D: u32 = 1;
const GPS_FIX_3D: u32 = 2;
const GPS_FIX_SELECTION_AUTO: u32 = 1;
/// service.h
const SERVICE_STATE_ON: u32 = 1;

/// GPS_POSITION field offsets (all of them, for reference).
#[allow(dead_code)]
mod pos {
    pub const VERSION: u32 = 0;
    pub const SIZE: u32 = 4;
    pub const VALID: u32 = 8;
    pub const FLAGS: u32 = 12;
    pub const UTC: u32 = 16;
    pub const LAT: u32 = 32;
    pub const LON: u32 = 40;
    pub const SPEED: u32 = 48;
    pub const HEADING: u32 = 52;
    pub const MAG_VAR: u32 = 56;
    pub const ALT_MSL: u32 = 64;
    pub const ALT_ELLIPSOID: u32 = 68;
    pub const FIX_QUALITY: u32 = 72;
    pub const FIX_TYPE: u32 = 76;
    pub const SELECTION: u32 = 80;
    pub const PDOP: u32 = 84;
    pub const HDOP: u32 = 88;
    pub const VDOP: u32 = 92;
    pub const SAT_COUNT: u32 = 96;
    pub const USED_PRNS: u32 = 100;
    pub const IN_VIEW: u32 = 148;
    pub const IN_VIEW_PRNS: u32 = 152;
    pub const IN_VIEW_ELEVATION: u32 = 200;
    pub const IN_VIEW_AZIMUTH: u32 = 248;
    pub const IN_VIEW_SNR: u32 = 296;
}

/// GPS_DEVICE field offsets.
mod dev {
    pub const SERVICE_STATE: u32 = 8;
    pub const DEVICE_STATE: u32 = 12;
    pub const LAST_DATA: u32 = 16;
    pub const DRIVER_PREFIX: u32 = 24;
    pub const MULTIPLEX_PREFIX: u32 = 56;
    pub const FRIENDLY_NAME: u32 = 88;
}

/// The multiplexer prefix GPSID uses for its own virtual port, and our device's friendly name.
const MULTIPLEX_PREFIX: &str = "GPD0:";
const FRIENDLY_NAME: &str = "Emulated GPS receiver";

/// An open GPSOpenDevice handle: the caller's new-data event. (The device-state event is signalled once at open:
/// the emulated device never changes state.)
pub struct GpsHandle {
    new_data: u32,
}

impl KernelObject for GpsHandle {
    fn kind(&self) -> &'static str {
        "gps"
    }
    fn on_close(self: Box<Self>, emu: &mut Emu) {
        let _ = self;
        let live: Vec<u32> = emu.gps.opens.iter().copied().filter(|h| kernel::handle_kind(emu, *h) == Some("gps")).collect();
        emu.gps.opens = live;
    }
}

pub fn register(t: &mut ApiTable) {
    t.def(DLL, "GPSOpenDevice", gps_open_device);
    t.def(DLL, "GPSCloseDevice", gps_close_device);
    t.def(DLL, "GPSGetPosition", gps_get_position);
    t.def(DLL, "GPSGetDeviceState", gps_get_device_state);
}

/// Signals the new-data event of every open handle (called for each host fix).
pub fn on_new_data(emu: &mut Emu) {
    let events: Vec<u32> = emu
        .gps
        .opens
        .clone()
        .into_iter()
        .filter_map(|h| kernel::handle_get::<GpsHandle>(emu, h).map(|g| g.new_data))
        .filter(|&e| e != 0)
        .collect();
    for e in events {
        kernel::set_event(emu, e);
    }
}

/// HANDLE GPSOpenDevice(HANDLE hNewLocationData, HANDLE hDeviceStateChange, const WCHAR *szDeviceName, DWORD dwFlags)
fn gps_open_device(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (new_data, state_change, name, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    // szDeviceName and dwFlags are reserved.
    if name != 0 || flags != 0 {
        c.set_last_error(emu, ERROR_INVALID_PARAMETER);
        return ApiResult::Ret(0);
    }
    let h = kernel::handle_alloc(emu, Box::new(GpsHandle { new_data }));
    emu.gps.opens.push(h);
    // The device is on from the start; data, if any, is already there.
    if state_change != 0 {
        kernel::set_event(emu, state_change);
    }
    if new_data != 0 && emu.gps.last.is_some() {
        kernel::set_event(emu, new_data);
    }
    c.set_last_error(emu, ERROR_SUCCESS);
    ApiResult::Ret(h)
}

/// DWORD GPSCloseDevice(HANDLE hGPSDevice)
fn gps_close_device(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let h = c.arg(emu, 0);
    if kernel::handle_get::<GpsHandle>(emu, h).is_none() {
        return ApiResult::Ret(ERROR_INVALID_HANDLE);
    }
    kernel::handle_close(emu, h);
    ApiResult::Ret(ERROR_SUCCESS)
}

/// True if the struct at `p` declares version 1 and at least `size` bytes.
fn valid_struct(emu: &mut Emu, p: u32, size: u32) -> bool {
    p != 0
        && mem::r32(emu, p) == GPS_VERSION_1
        && mem::r32(emu, p + 4) >= size
}

/// DWORD GPSGetPosition(HANDLE hGPSDevice, GPS_POSITION *pGPSPosition, DWORD dwMaximumAge, DWORD dwFlags)
/// Returns the last fix; fields older than dwMaximumAge (ms) are not marked valid.
fn gps_get_position(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let (h, p, max_age, flags) = (c.arg(emu, 0), c.arg(emu, 1), c.arg(emu, 2), c.arg(emu, 3));
    if flags != 0 || !valid_struct(emu, p, GPS_POSITION_SIZE) {
        return ApiResult::Ret(ERROR_INVALID_PARAMETER);
    }
    // A NULL handle reads the cache, like a real GPSID.
    if h != 0 && kernel::handle_get::<GpsHandle>(emu, h).is_none() {
        return ApiResult::Ret(ERROR_INVALID_HANDLE);
    }
    let now = emu.plat.now_ms();
    let fresh = emu.gps.last.filter(|(_, at)| now - at <= max_age as f64).map(|(f, _)| f);
    write_position(emu, p, fresh.as_ref());
    ApiResult::Ret(ERROR_SUCCESS)
}

/// Fills the documented 344 bytes of GPS_POSITION (dwVersion and dwSize are left as the caller set them).
pub fn write_position(emu: &mut Emu, p: u32, fix: Option<&Fix>) {
    mem::fill(emu, p + pos::VALID, (GPS_POSITION_SIZE - pos::VALID) as usize, 0);
    let Some(f) = fix else { return };
    let mut valid = GPS_VALID_UTC_TIME | GPS_VALID_SATELLITES_IN_VIEW | GPS_VALID_SATELLITES_IN_VIEW_PRNS;
    valid |= GPS_VALID_SATELLITES_IN_VIEW_ELEVATION | GPS_VALID_SATELLITES_IN_VIEW_AZIMUTH | GPS_VALID_SATELLITES_IN_VIEW_SIGNAL_TO_NOISE_RATIO;
    if let Some(st) = filetime_to_systemtime(unix_ms_to_filetime(f.time_ms)) {
        write_systemtime(emu, p + pos::UTC, &st);
    }
    let sats = f.constellation();
    for (i, s) in sats.iter().take(MAX_CHANNELS).enumerate() {
        let o = i as u32 * 4;
        mem::w32(emu, p + pos::IN_VIEW_PRNS + o, s.prn);
        mem::w32(emu, p + pos::IN_VIEW_ELEVATION + o, s.elevation);
        mem::w32(emu, p + pos::IN_VIEW_AZIMUTH + o, s.azimuth);
        mem::w32(emu, p + pos::IN_VIEW_SNR + o, s.snr.unwrap_or(0));
    }
    mem::w32(emu, p + pos::IN_VIEW, sats.len().min(MAX_CHANNELS) as u32);
    mem::w32(emu, p + pos::FIX_QUALITY, if f.valid { GPS_FIX_QUALITY_GPS } else { GPS_FIX_QUALITY_UNKNOWN });
    mem::w32(emu, p + pos::FIX_TYPE, if !f.valid { GPS_FIX_UNKNOWN } else if f.is_3d() { GPS_FIX_3D } else { GPS_FIX_2D });
    mem::w32(emu, p + pos::SELECTION, GPS_FIX_SELECTION_AUTO);
    if f.valid {
        valid |= GPS_VALID_LATITUDE | GPS_VALID_LONGITUDE | GPS_VALID_SPEED;
        mem::w64(emu, p + pos::LAT, f.lat.to_bits());
        mem::w64(emu, p + pos::LON, f.lon.to_bits());
        mem::w32(emu, p + pos::SPEED, ((f.speed() * MS_TO_KNOTS) as f32).to_bits());
        if let Some(hd) = f.heading() {
            valid |= GPS_VALID_HEADING;
            mem::w32(emu, p + pos::HEADING, (hd as f32).to_bits());
        }
        if let Some(alt) = f.alt() {
            // flAltitudeWRTEllipsoid is the geoid separation, which we take as 0 (as in the NMEA output).
            valid |= GPS_VALID_ALTITUDE_WRT_SEA_LEVEL | GPS_VALID_ALTITUDE_WRT_ELLIPSOID;
            mem::w32(emu, p + pos::ALT_MSL, (alt as f32).to_bits());
            mem::w32(emu, p + pos::ALT_ELLIPSOID, 0f32.to_bits());
        }
        valid |= GPS_VALID_POSITION_DILUTION_OF_PRECISION | GPS_VALID_HORIZONTAL_DILUTION_OF_PRECISION | GPS_VALID_VERTICAL_DILUTION_OF_PRECISION;
        mem::w32(emu, p + pos::PDOP, (f.pdop() as f32).to_bits());
        mem::w32(emu, p + pos::HDOP, (f.hdop() as f32).to_bits());
        mem::w32(emu, p + pos::VDOP, (f.vdop() as f32).to_bits());
        valid |= GPS_VALID_SATELLITE_COUNT | GPS_VALID_SATELLITES_USED_PRNS;
        let used: Vec<u32> = sats.iter().filter(|s| s.snr.is_some()).map(|s| s.prn).collect();
        mem::w32(emu, p + pos::SAT_COUNT, used.len() as u32);
        for (i, prn) in used.iter().enumerate() {
            mem::w32(emu, p + pos::USED_PRNS + i as u32 * 4, *prn);
        }
    }
    mem::w32(emu, p + pos::VALID, valid);
}

/// DWORD GPSGetDeviceState(GPS_DEVICE *pGPSDevice)
fn gps_get_device_state(emu: &mut Emu, c: &mut ApiCall) -> ApiResult {
    let p = c.arg(emu, 0);
    if !valid_struct(emu, p, GPS_DEVICE_SIZE) {
        return ApiResult::Ret(ERROR_INVALID_PARAMETER);
    }
    mem::fill(emu, p + dev::SERVICE_STATE, (GPS_DEVICE_SIZE - dev::SERVICE_STATE) as usize, 0);
    mem::w32(emu, p + dev::SERVICE_STATE, SERVICE_STATE_ON);
    mem::w32(emu, p + dev::DEVICE_STATE, SERVICE_STATE_ON);
    if let Some((f, _)) = emu.gps.last {
        mem::w64(emu, p + dev::LAST_DATA, unix_ms_to_filetime(f.time_ms));
    }
    let driver = emu.cfg.gps.outputs.first().map_or("COM1:".to_string(), |o| o.device.clone());
    mem::write_wstr(emu, p + dev::DRIVER_PREFIX, &driver, Some(GPS_MAX_PREFIX_NAME));
    mem::write_wstr(emu, p + dev::MULTIPLEX_PREFIX, MULTIPLEX_PREFIX, Some(GPS_MAX_PREFIX_NAME));
    mem::write_wstr(emu, p + dev::FRIENDLY_NAME, FRIENDLY_NAME, Some(GPS_MAX_FRIENDLY_NAME));
    ApiResult::Ret(ERROR_SUCCESS)
}
