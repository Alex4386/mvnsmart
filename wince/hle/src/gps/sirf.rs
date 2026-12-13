//! SiRF binary protocol output: one MID 41 (Geodetic Navigation Data) message per epoch.
//! Frame: A0 A2, 15-bit payload length (big-endian), payload, 15-bit checksum (sum of payload bytes), B0 B3.
//! All payload fields are big-endian.

use super::fix::{gps_week_tow, Fix, Utc};

const START: [u8; 2] = [0xA0, 0xA2];
const END: [u8; 2] = [0xB0, 0xB3];
const MASK_15: u32 = 0x7FFF;

pub const MID_GEODETIC_NAV: u8 = 41;
pub const GEODETIC_NAV_LEN: usize = 91;
/// Nav Valid: 0 = valid navigation; bit 0 = solution not yet overdetermined (fewer than 5 SVs, or no fix).
const NAV_VALID_OK: u16 = 0;
const NAV_VALID_NOT_OVERDETERMINED: u16 = 0x0001;
/// Nav Type bits 0-2: 0 = no navigation fix, 3 = 3-SV KF solution (2D), 4 = >3-SV KF solution (3D).
const NAV_TYPE_NONE: u16 = 0;
const NAV_TYPE_KF_3SV: u16 = 3;
const NAV_TYPE_KF_4SV: u16 = 4;
/// Nav Type bit 9: solution overdetermined (5 or more SVs).
const NAV_TYPE_OVERDETERMINED: u16 = 0x0200;
const OVERDETERMINED_SVS: usize = 5;
/// Map datum 21 = WGS 84.
const DATUM_WGS84: u8 = 21;
/// HDOP is reported ×5.
const HDOP_SCALE: f64 = 5.0;

/// Wraps a payload in a SiRF frame.
pub fn frame(payload: &[u8]) -> Vec<u8> {
    let len = payload.len() as u32 & MASK_15;
    let sum = payload.iter().fold(0u32, |a, &b| (a + b as u32) & MASK_15);
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend(START);
    out.extend((len as u16).to_be_bytes());
    out.extend(payload);
    out.extend((sum as u16).to_be_bytes());
    out.extend(END);
    out
}

fn sat_i32(v: f64) -> i32 {
    v.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}
fn sat_u32(v: f64) -> u32 {
    v.round().clamp(0.0, u32::MAX as f64) as u32
}
fn sat_u16(v: f64) -> u16 {
    v.round().clamp(0.0, u16::MAX as f64) as u16
}

/// MID 41 payload (91 bytes).
pub fn geodetic_nav(fix: &Fix) -> Vec<u8> {
    let (week, tow_ms) = gps_week_tow(fix.time_ms);
    let t = Utc::from_ms(fix.time_ms);
    let v = fix.valid;
    let sats = fix.constellation();
    let sv_mask = sats.iter().filter(|s| s.snr.is_some()).fold(0u32, |m, s| m | 1 << (s.prn - 1));
    let alt = fix.alt().unwrap_or(0.0);
    let over = v && fix.used() >= OVERDETERMINED_SVS;
    let nav_type = if !v {
        NAV_TYPE_NONE
    } else if fix.is_3d() {
        NAV_TYPE_KF_4SV
    } else {
        NAV_TYPE_KF_3SV
    } | if over { NAV_TYPE_OVERDETERMINED } else { 0 };
    let mut p = Vec::with_capacity(GEODETIC_NAV_LEN);
    p.push(MID_GEODETIC_NAV);
    p.extend((if over { NAV_VALID_OK } else { NAV_VALID_NOT_OVERDETERMINED }).to_be_bytes());
    p.extend(nav_type.to_be_bytes());
    p.extend((week as u16).to_be_bytes()); // extended week number
    p.extend(tow_ms.to_be_bytes()); // TOW, s × 1000
    p.extend((t.year as u16).to_be_bytes());
    p.extend([t.month as u8, t.day as u8, t.hour as u8, t.minute as u8]);
    p.extend(((t.second * 1000 + t.millis) as u16).to_be_bytes()); // UTC second, s × 1000
    p.extend(sv_mask.to_be_bytes());
    p.extend(sat_i32(if v { fix.lat * 1e7 } else { 0.0 }).to_be_bytes());
    p.extend(sat_i32(if v { fix.lon * 1e7 } else { 0.0 }).to_be_bytes());
    // Altitude from ellipsoid and from MSL, m × 100 (geoid separation taken as 0, as in the NMEA output).
    p.extend(sat_i32(alt * 100.0).to_be_bytes());
    p.extend(sat_i32(alt * 100.0).to_be_bytes());
    p.push(DATUM_WGS84);
    p.extend(sat_u16(if v { fix.speed() * 100.0 } else { 0.0 }).to_be_bytes()); // m/s × 100
    p.extend(sat_u16(if v { fix.heading().unwrap_or(0.0) * 100.0 } else { 0.0 }).to_be_bytes()); // deg × 100
    p.extend(0i16.to_be_bytes()); // magnetic variation (not implemented by SiRF either)
    p.extend(0i16.to_be_bytes()); // climb rate
    p.extend(0i16.to_be_bytes()); // heading rate
    p.extend(sat_u32(fix.h_error() * 100.0).to_be_bytes()); // EHPE, m × 100
    p.extend(sat_u32(fix.v_error() * 100.0).to_be_bytes()); // EVPE
    p.extend(0u32.to_be_bytes()); // estimated time error
    p.extend(0u16.to_be_bytes()); // estimated horizontal velocity error
    p.extend(0i32.to_be_bytes()); // clock bias
    p.extend(0u32.to_be_bytes()); // clock bias error
    p.extend(0i32.to_be_bytes()); // clock drift
    p.extend(0u32.to_be_bytes()); // clock drift error
    p.extend(0u32.to_be_bytes()); // distance travelled
    p.extend(0u16.to_be_bytes()); // distance error
    p.extend(0u16.to_be_bytes()); // heading error
    p.push(fix.used() as u8);
    p.push(if v { (fix.hdop() * HDOP_SCALE).round().min(255.0) as u8 } else { 0 });
    p.push(0); // additional mode info
    debug_assert_eq!(p.len(), GEODETIC_NAV_LEN);
    p
}

pub fn epoch(fix: &Fix) -> Vec<u8> {
    frame(&geodetic_nav(fix))
}
