//! GPS receiver tests: NMEA formatting, SiRF and UBX framing and field placement, config parsing, routing of
//! outputs to serial devices, and the GPSID API.

use super::fix::{gps_week_tow, Fix, Utc};
use super::*;
use crate::config_json::parse_config;
use crate::emu::Config;
use crate::testing::fake_emu;

/// 2024-05-17 08:30:15.250 UTC.
const T: f64 = 1_715_934_615_250.0;

fn fix() -> Fix {
    Fix {
        valid: true,
        time_ms: T,
        lat: 37.5663,
        lon: 126.9779,
        alt_m: Some(38.0),
        speed_mps: Some(10.0),
        heading_deg: Some(90.0),
        accuracy_m: Some(5.0),
        satellites: None,
    }
}

fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}
fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

// ── NMEA ──

#[test]
fn nmea_checksum_matches_reference_sentences() {
    assert_eq!(nmea::checksum("GPGGA,123519,4807.038,N,01131.000,E,1,08,0.9,545.4,M,46.9,M,,"), "47");
    assert_eq!(nmea::checksum("GPRMC,123519,A,4807.038,N,01131.000,E,022.4,084.4,230394,003.1,W"), "6A");
}

#[test]
fn nmea_epoch_sentences() {
    let text = nmea::epoch(&fix(), &[]);
    let lines: Vec<&str> = text.split_terminator("\r\n").collect();
    let types: Vec<&str> = lines.iter().map(|l| &l[3..6]).collect();
    assert_eq!(types, ["RMC", "GGA", "GSA", "GSV", "GSV", "GSV", "VTG", "ZDA"]);
    for l in &lines {
        let (body, cs) = l[1..].split_once('*').unwrap();
        assert_eq!(nmea::checksum(body), cs, "{l}");
    }
    assert_eq!(lines[0].split('*').next().unwrap(), "$GPRMC,083015.25,A,3733.9780,N,12658.6740,E,19.44,90.0,170524,,,A");
    assert!(lines[1].starts_with("$GPGGA,083015.25,3733.9780,N,12658.6740,E,1,08,1.0,38.0,M,0.0,M,,*"));
    assert!(lines[6].starts_with("$GPVTG,90.0,T,,M,19.44,N,36.00,K,A*"));
    assert_eq!(lines[7].split('*').next().unwrap(), "$GPZDA,083015.25,17,05,2024,00,00");
    // Without a fix the receiver still reports its clock.
    let none = nmea::zda(&Fix::none(fix().time_ms));
    assert!(none.starts_with("$GPZDA,083015.25,17,05,2024,00,00*"));
    // Only the selected sentences, in the standard order.
    let some = nmea::epoch(&fix(), &[nmea::Sentence::Vtg, nmea::Sentence::Rmc]);
    assert!(some.starts_with("$GPRMC") && some.contains("$GPVTG") && !some.contains("GGA"));
}

#[test]
fn nmea_no_fix_and_hemispheres() {
    let none = nmea::rmc(&Fix::none(T));
    assert!(none.starts_with("$GPRMC,083015.25,V,,,,,,,170524,,,N*"), "{none}");
    let mut f = fix();
    f.lat = -33.8688;
    f.lon = -0.1276;
    assert!(nmea::rmc(&f).contains(",3352.1280,S,00007.6560,W,"));
    f.lat = 37.9999999;
    // Minutes that round to 60 carry into the degrees.
    assert!(nmea::rmc(&f).contains(",3800.0000,N,"));
}

// ── SiRF ──

#[test]
fn sirf_geodetic_nav_frame() {
    let out = sirf::epoch(&fix());
    assert_eq!(&out[..2], &[0xA0, 0xA2]);
    assert_eq!(&out[out.len() - 2..], &[0xB0, 0xB3]);
    let len = be16(&out, 2) as usize;
    assert_eq!(len, sirf::GEODETIC_NAV_LEN);
    let p = &out[4..4 + len];
    let sum = p.iter().fold(0u32, |a, &b| (a + b as u32) & 0x7FFF);
    assert_eq!(be16(&out, 4 + len) as u32, sum);
    assert_eq!(p[0], sirf::MID_GEODETIC_NAV);
    assert_eq!(be16(p, 1), 0); // nav valid
    assert_eq!(be16(p, 3), 0x0204); // ≥4-SV KF, overdetermined (8 SVs)
    let (week, tow) = gps_week_tow(T);
    assert_eq!((be16(p, 5) as u32, be32(p, 7)), (week, tow));
    assert_eq!(be16(p, 11), 2024);
    assert_eq!((p[13], p[14], p[15], p[16]), (5, 17, 8, 30));
    assert_eq!(be16(p, 17), 15_250);
    assert_eq!(be32(p, 23) as i32, 375_663_000);
    assert_eq!(be32(p, 27) as i32, 1_269_779_000);
    assert_eq!(be32(p, 35) as i32, 3800);
    assert_eq!(p[39], 21);
    assert_eq!(be16(p, 40), 1000); // 10 m/s
    assert_eq!(be16(p, 42), 9000); // 90°
    assert_eq!(p[88], 8);
    assert_eq!(p[89], 5); // HDOP 1.0 × 5
    let none = sirf::geodetic_nav(&Fix::none(T));
    assert_eq!((be16(&none, 1), be16(&none, 3)), (1, 0));
}

// ── UBX ──

#[test]
fn ubx_frames_and_fields() {
    let out = ubx::epoch(&fix());
    let mut msgs = Vec::new();
    let mut i = 0;
    while i < out.len() {
        assert_eq!(&out[i..i + 2], &[0xB5, 0x62]);
        let len = u16::from_le_bytes([out[i + 4], out[i + 5]]) as usize;
        let body = &out[i + 2..i + 6 + len];
        let (mut a, mut b) = (0u8, 0u8);
        for &x in body {
            a = a.wrapping_add(x);
            b = b.wrapping_add(a);
        }
        assert_eq!(&out[i + 6 + len..i + 8 + len], &[a, b]);
        msgs.push((out[i + 2], out[i + 3], out[i + 6..i + 6 + len].to_vec()));
        i += 8 + len;
    }
    let ids: Vec<(u8, u8, usize)> = msgs.iter().map(|(c, id, p)| (*c, *id, p.len())).collect();
    assert_eq!(
        ids,
        [(1, ubx::NAV_POSLLH, ubx::POSLLH_LEN), (1, ubx::NAV_VELNED, ubx::VELNED_LEN), (1, ubx::NAV_SOL, ubx::SOL_LEN), (1, ubx::NAV_TIMEUTC, ubx::TIMEUTC_LEN), (1, ubx::NAV_PVT, ubx::PVT_LEN)]
    );
    let (_, tow) = gps_week_tow(T);
    let posllh = &msgs[0].2;
    assert_eq!(le32(posllh, 0), tow);
    assert_eq!(le32(posllh, 4) as i32, 1_269_779_000); // lon first
    assert_eq!(le32(posllh, 8) as i32, 375_663_000);
    assert_eq!(le32(posllh, 16) as i32, 38_000); // hMSL mm
    let velned = &msgs[1].2;
    assert_eq!(le32(velned, 8) as i32, 1000); // velE cm/s (heading east)
    assert_eq!(le32(velned, 20), 1000); // gSpeed
    assert_eq!(le32(velned, 24) as i32, 9_000_000);
    let sol = &msgs[2].2;
    assert_eq!((sol[10], sol[11] & 1, sol[47]), (3, 1, 8));
    let pvt = &msgs[4].2;
    assert_eq!(u16::from_le_bytes([pvt[4], pvt[5]]), 2024);
    assert_eq!((pvt[20], pvt[21] & 1, pvt[23]), (3, 1, 8));
    assert_eq!(le32(pvt, 60) as i32, 10_000); // gSpeed mm/s
    let utc = &msgs[3].2;
    assert_eq!((utc[18], le32(utc, 8)), (15, 250_000_000));
    // 2D without altitude, nothing without a fix.
    let mut f = fix();
    f.alt_m = None;
    assert_eq!(ubx::epoch(&f)[6 + 10 + 8 + ubx::POSLLH_LEN + 8 + ubx::VELNED_LEN], 2);
}

#[test]
fn gps_time() {
    // 2024-05-17 08:30:15.25 UTC = GPS week 2314, Friday: 5 days + 08:30:33.25 into the week.
    assert_eq!(gps_week_tow(T), (2314, ((5 * 24 + 8) * 3600 + 30 * 60 + 33) * 1000 + 250));
    assert_eq!(Utc::from_ms(T), Utc { year: 2024, month: 5, day: 17, hour: 8, minute: 30, second: 15, millis: 250 });
}

// ── Config and routing ──

#[test]
fn config_outputs() {
    let c = parse_config(
        br#"{"gpsOutputs":[{"device":"com2"},{"device":"\\GPD0:","protocol":"sirf"},{"device":"gps1","protocol":"ubx"},
            {"device":"COM3:","protocol":"nmea","sentences":["rmc","GGA"]}],"gpsApi":true}"#,
    )
    .unwrap();
    assert!(c.gps.api);
    let devs: Vec<(&str, &Protocol)> = c.gps.outputs.iter().map(|o| (o.device.as_str(), &o.protocol)).collect();
    assert_eq!(devs[0], ("COM2:", &Protocol::Nmea { sentences: vec![] }));
    assert_eq!(devs[1], ("GPD0:", &Protocol::Sirf));
    assert_eq!(devs[2], ("GPS1:", &Protocol::Ubx));
    assert_eq!(devs[3].1, &Protocol::Nmea { sentences: vec![nmea::Sentence::Rmc, nmea::Sentence::Gga] });
    assert!(parse_config(br#"{"gpsOutputs":[{"device":"COM2:","protocol":"garmin"}]}"#).is_err());
    assert!(parse_config(br#"{"gpsOutputs":[{"device":"COM2:"},{"device":"com2"}]}"#).is_err());
    assert!(parse_config(br#"{"gpsOutputs":[{"device":"not a port"}]}"#).is_err());
    // gpsOutputs wins over the legacy gpsPorts; an empty list means "no serial GPS".
    let c = parse_config(br#"{"gpsPorts":["COM5:"],"gpsOutputs":[]}"#).unwrap();
    assert!(c.gps.outputs.is_empty());
}

#[test]
fn device_names() {
    use crate::fs::path::device_name;
    assert_eq!(device_name("GPD0:").as_deref(), Some("GPD0:"));
    assert_eq!(device_name("\\gps12:").as_deref(), Some("GPS12:"));
    assert_eq!(device_name("\\$device\\GPD1").as_deref(), Some("GPD1:"));
    assert_eq!(device_name("GPD0"), None);
    assert_eq!(device_name("file1.txt"), None);
}

#[test]
fn each_output_gets_its_protocol() {
    let mut cfg = Config::default();
    cfg.gps = parse_config(br#"{"gpsOutputs":[{"device":"COM2:"},{"device":"GPD0:","protocol":"sirf"}]}"#).unwrap().gps;
    let (mut emu, _) = fake_emu(cfg);
    let com2 = emu.fs.serial.open("COM2:", emu.cfg.gps.stream_for("COM2:"));
    let gpd = emu.fs.serial.open("GPD0:", emu.cfg.gps.stream_for("GPD0:"));
    let com1 = emu.fs.serial.open("COM1:", emu.cfg.gps.stream_for("COM1:"));
    emu.set_gps_fix(fix());
    assert!(emu.fs.serial.read(com2, 4096).starts_with(b"$GPRMC"));
    assert_eq!(emu.fs.serial.read(gpd, 4096), sirf::epoch(&fix()));
    assert!(emu.fs.serial.read(com1, 4096).is_empty());
    // Raw bytes go to NMEA outputs only.
    emu.push_gps(b"$GPTXT\r\n");
    assert_eq!(emu.fs.serial.read(com2, 64), b"$GPTXT\r\n");
    assert!(emu.fs.serial.read(gpd, 64).is_empty());
}

// ── GPSID ──

#[test]
fn gpsid_position() {
    let (mut emu, _) = fake_emu(Config::default());
    let p = crate::kernel::heap_alloc(&mut emu, gpsid::GPS_POSITION_SIZE, true);
    crate::mem::w32(&mut emu, p, gpsid::GPS_VERSION_1);
    crate::mem::w32(&mut emu, p + 4, gpsid::GPS_POSITION_SIZE);
    gpsid::write_position(&mut emu, p, Some(&fix()));
    let valid = crate::mem::r32(&mut emu, p + 8);
    for bit in [gpsid::GPS_VALID_LATITUDE, gpsid::GPS_VALID_SPEED, gpsid::GPS_VALID_HEADING, gpsid::GPS_VALID_ALTITUDE_WRT_SEA_LEVEL] {
        assert_ne!(valid & bit, 0);
    }
    assert_eq!(f64::from_bits(crate::mem::r64(&mut emu, p + 32)), 37.5663);
    let knots = f32::from_bits(crate::mem::r32(&mut emu, p + 48));
    assert!((knots - 19.438).abs() < 0.01);
    assert_eq!(crate::mem::r32(&mut emu, p + 76), 2); // GPS_FIX_3D
    assert_eq!(crate::mem::r32(&mut emu, p + 96), 8);
    assert_eq!(crate::mem::r16(&mut emu, p + 16), 2024);
    // Stale or missing data: nothing is valid.
    gpsid::write_position(&mut emu, p, None);
    assert_eq!(crate::mem::r32(&mut emu, p + 8), 0);
}

#[test]
fn gpsapi_dll_only_when_enabled() {
    use crate::loader::modules::hle_dll;
    assert_eq!(hle_dll("gpsapi.dll"), Some("gpsapi.dll"));
    let off = Config::default();
    assert!(!off.gps.api);
}
