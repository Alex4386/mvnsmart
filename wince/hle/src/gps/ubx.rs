//! u-blox UBX output: NAV-POSLLH, NAV-VELNED, NAV-SOL, NAV-TIMEUTC (u-blox 5/6 era) and NAV-PVT (u-blox 7 and
//! later) per epoch. Frame: B5 62, class, id, little-endian length, payload, Fletcher-8 checksum over class..payload.

use super::fix::{gps_week_tow, Fix, Utc};

const SYNC: [u8; 2] = [0xB5, 0x62];
pub const CLASS_NAV: u8 = 0x01;
pub const NAV_POSLLH: u8 = 0x02;
pub const NAV_SOL: u8 = 0x06;
pub const NAV_PVT: u8 = 0x07;
pub const NAV_VELNED: u8 = 0x12;
pub const NAV_TIMEUTC: u8 = 0x21;

pub const POSLLH_LEN: usize = 28;
pub const VELNED_LEN: usize = 36;
pub const SOL_LEN: usize = 52;
pub const TIMEUTC_LEN: usize = 20;
pub const PVT_LEN: usize = 92;

/// gpsFix / fixType.
const FIX_NONE: u8 = 0;
const FIX_2D: u8 = 2;
const FIX_3D: u8 = 3;
/// NAV-SOL flags: GPSfixOK, WKNSET, TOWSET.
const SOL_FIX_OK: u8 = 0x01;
const SOL_WKN_SET: u8 = 0x04;
const SOL_TOW_SET: u8 = 0x08;
/// NAV-TIMEUTC valid: validTOW, validWKN, validUTC.
const TIMEUTC_VALID: u8 = 0x07;
/// NAV-PVT valid: validDate, validTime, fullyResolved; flags: gnssFixOK.
const PVT_VALID: u8 = 0x07;
const PVT_FIX_OK: u8 = 0x01;

/// WGS 84 ellipsoid.
const WGS84_A: f64 = 6_378_137.0;
const WGS84_F: f64 = 1.0 / 298.257_223_563;

/// Wraps a payload in a UBX frame.
pub fn frame(class: u8, id: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend(SYNC);
    out.push(class);
    out.push(id);
    out.extend((payload.len() as u16).to_le_bytes());
    out.extend(payload);
    let (mut a, mut b) = (0u8, 0u8);
    for &x in &out[2..] {
        a = a.wrapping_add(x);
        b = b.wrapping_add(a);
    }
    out.extend([a, b]);
    out
}

fn i32r(v: f64) -> i32 {
    v.round().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}
fn u32r(v: f64) -> u32 {
    v.round().clamp(0.0, u32::MAX as f64) as u32
}

/// Values shared by the messages of one epoch.
struct Epoch {
    tow: u32,
    week: u16,
    t: Utc,
    fix_type: u8,
    lat: f64,
    lon: f64,
    /// Metres; ellipsoid height = MSL (geoid separation taken as 0, as in the NMEA output).
    alt: f64,
    /// North / east velocity, m/s.
    vn: f64,
    ve: f64,
    speed: f64,
    heading: f64,
    h_acc: f64,
    v_acc: f64,
    pdop: f64,
    num_sv: u8,
}

impl Epoch {
    fn new(fix: &Fix) -> Epoch {
        let (week, tow) = gps_week_tow(fix.time_ms);
        let v = fix.valid;
        let speed = if v { fix.speed() } else { 0.0 };
        let heading = if v { fix.heading().unwrap_or(0.0) } else { 0.0 };
        let (s, c) = heading.to_radians().sin_cos();
        Epoch {
            tow,
            week: week as u16,
            t: Utc::from_ms(fix.time_ms),
            fix_type: if !v {
                FIX_NONE
            } else if fix.is_3d() {
                FIX_3D
            } else {
                FIX_2D
            },
            lat: if v { fix.lat } else { 0.0 },
            lon: if v { fix.lon } else { 0.0 },
            alt: fix.alt().unwrap_or(0.0),
            vn: speed * c,
            ve: speed * s,
            speed,
            heading,
            h_acc: fix.h_error(),
            v_acc: fix.v_error(),
            pdop: fix.pdop(),
            num_sv: fix.used() as u8,
        }
    }

    fn ok(&self) -> bool {
        self.fix_type != FIX_NONE
    }

    /// ECEF position (m) and velocity (m/s) from geodetic position and the local north/east velocity.
    fn ecef(&self) -> ([f64; 3], [f64; 3]) {
        let (lat, lon) = (self.lat.to_radians(), self.lon.to_radians());
        let e2 = WGS84_F * (2.0 - WGS84_F);
        let n = WGS84_A / (1.0 - e2 * lat.sin().powi(2)).sqrt();
        let pos = [
            (n + self.alt) * lat.cos() * lon.cos(),
            (n + self.alt) * lat.cos() * lon.sin(),
            (n * (1.0 - e2) + self.alt) * lat.sin(),
        ];
        // ENU → ECEF with up velocity 0.
        let (e, nv) = (self.ve, self.vn);
        let vel = [
            -lon.sin() * e - lat.sin() * lon.cos() * nv,
            lon.cos() * e - lat.sin() * lon.sin() * nv,
            lat.cos() * nv,
        ];
        (pos, vel)
    }
}

fn posllh(e: &Epoch) -> Vec<u8> {
    let mut p = Vec::with_capacity(POSLLH_LEN);
    p.extend(e.tow.to_le_bytes());
    p.extend(i32r(e.lon * 1e7).to_le_bytes());
    p.extend(i32r(e.lat * 1e7).to_le_bytes());
    p.extend(i32r(e.alt * 1000.0).to_le_bytes()); // height above ellipsoid, mm
    p.extend(i32r(e.alt * 1000.0).to_le_bytes()); // height above MSL, mm
    p.extend(u32r(e.h_acc * 1000.0).to_le_bytes());
    p.extend(u32r(e.v_acc * 1000.0).to_le_bytes());
    p
}

fn velned(e: &Epoch) -> Vec<u8> {
    let mut p = Vec::with_capacity(VELNED_LEN);
    p.extend(e.tow.to_le_bytes());
    p.extend(i32r(e.vn * 100.0).to_le_bytes()); // cm/s
    p.extend(i32r(e.ve * 100.0).to_le_bytes());
    p.extend(0i32.to_le_bytes()); // velD
    p.extend(u32r(e.speed * 100.0).to_le_bytes()); // 3D speed
    p.extend(u32r(e.speed * 100.0).to_le_bytes()); // ground speed
    p.extend(i32r(e.heading * 1e5).to_le_bytes());
    p.extend(0u32.to_le_bytes()); // sAcc
    p.extend(0u32.to_le_bytes()); // cAcc
    p
}

fn sol(e: &Epoch) -> Vec<u8> {
    let (pos, vel) = if e.ok() { e.ecef() } else { ([0.0; 3], [0.0; 3]) };
    let mut p = Vec::with_capacity(SOL_LEN);
    p.extend(e.tow.to_le_bytes());
    p.extend(0i32.to_le_bytes()); // fTOW, ns
    p.extend((e.week as i16).to_le_bytes());
    p.push(e.fix_type);
    p.push(SOL_WKN_SET | SOL_TOW_SET | if e.ok() { SOL_FIX_OK } else { 0 });
    for c in pos {
        p.extend(i32r(c * 100.0).to_le_bytes()); // cm
    }
    p.extend(u32r(e.h_acc.hypot(e.v_acc) * 100.0).to_le_bytes()); // pAcc, cm
    for c in vel {
        p.extend(i32r(c * 100.0).to_le_bytes()); // cm/s
    }
    p.extend(0u32.to_le_bytes()); // sAcc
    p.extend(((e.pdop * 100.0).round().min(u16::MAX as f64) as u16).to_le_bytes());
    p.push(0); // reserved
    p.push(e.num_sv);
    p.extend(0u32.to_le_bytes()); // reserved
    p
}

fn timeutc(e: &Epoch) -> Vec<u8> {
    let mut p = Vec::with_capacity(TIMEUTC_LEN);
    p.extend(e.tow.to_le_bytes());
    p.extend(0u32.to_le_bytes()); // tAcc, ns
    p.extend(((e.t.millis * 1_000_000) as i32).to_le_bytes()); // nano: fraction of the second
    p.extend((e.t.year as u16).to_le_bytes());
    p.extend([e.t.month as u8, e.t.day as u8, e.t.hour as u8, e.t.minute as u8, e.t.second as u8, TIMEUTC_VALID]);
    p
}

fn pvt(e: &Epoch) -> Vec<u8> {
    let mut p = Vec::with_capacity(PVT_LEN);
    p.extend(e.tow.to_le_bytes());
    p.extend((e.t.year as u16).to_le_bytes());
    p.extend([e.t.month as u8, e.t.day as u8, e.t.hour as u8, e.t.minute as u8, e.t.second as u8, PVT_VALID]);
    p.extend(0u32.to_le_bytes()); // tAcc
    p.extend(((e.t.millis * 1_000_000) as i32).to_le_bytes()); // nano
    p.push(e.fix_type);
    p.push(if e.ok() { PVT_FIX_OK } else { 0 });
    p.push(0); // flags2
    p.push(e.num_sv);
    p.extend(i32r(e.lon * 1e7).to_le_bytes());
    p.extend(i32r(e.lat * 1e7).to_le_bytes());
    p.extend(i32r(e.alt * 1000.0).to_le_bytes()); // height, mm
    p.extend(i32r(e.alt * 1000.0).to_le_bytes()); // hMSL, mm
    p.extend(u32r(e.h_acc * 1000.0).to_le_bytes());
    p.extend(u32r(e.v_acc * 1000.0).to_le_bytes());
    p.extend(i32r(e.vn * 1000.0).to_le_bytes()); // mm/s
    p.extend(i32r(e.ve * 1000.0).to_le_bytes());
    p.extend(0i32.to_le_bytes()); // velD
    p.extend(i32r(e.speed * 1000.0).to_le_bytes()); // gSpeed
    p.extend(i32r(e.heading * 1e5).to_le_bytes()); // headMot
    p.extend(0u32.to_le_bytes()); // sAcc
    p.extend(0u32.to_le_bytes()); // headAcc
    p.extend(((e.pdop * 100.0).round().min(u16::MAX as f64) as u16).to_le_bytes());
    p.extend([0u8; 6]); // flags3 + reserved
    p.extend(0i32.to_le_bytes()); // headVeh
    p.extend(0i16.to_le_bytes()); // magDec
    p.extend(0u16.to_le_bytes()); // magAcc
    p
}

pub fn epoch(fix: &Fix) -> Vec<u8> {
    let e = Epoch::new(fix);
    let mut out = Vec::new();
    for (id, payload) in [(NAV_POSLLH, posllh(&e)), (NAV_VELNED, velned(&e)), (NAV_SOL, sol(&e)), (NAV_TIMEUTC, timeutc(&e)), (NAV_PVT, pvt(&e))] {
        out.extend(frame(CLASS_NAV, id, &payload));
    }
    out
}
