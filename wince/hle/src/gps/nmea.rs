//! NMEA 0183 output: $GPRMC, $GPGGA, $GPGSA, $GPGSV, $GPVTG and $GPZDA per epoch (NMEA 2.3, with mode indicators).

use super::fix::{Fix, Utc, MAX_CHANNELS, MS_TO_KMH, MS_TO_KNOTS};

/// Talker ID of a GPS-only receiver.
const TALKER: &str = "GP";
const EOL: &str = "\r\n";
/// GGA fix quality.
const GGA_QUALITY_INVALID: u32 = 0;
const GGA_QUALITY_GPS: u32 = 1;
/// GSA fix mode.
const GSA_FIX_NONE: u32 = 1;
const GSA_FIX_2D: u32 = 2;
const GSA_FIX_3D: u32 = 3;
const GSV_SATS_PER_SENTENCE: usize = 4;
/// ZDA local zone hours / minutes: the times are UTC.
const ZDA_LOCAL_ZONE: &str = "00";

/// The sentences of one NMEA epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sentence {
    Rmc,
    Gga,
    Gsa,
    Gsv,
    Vtg,
    /// Date and time: the receiver's clock, also without a fix (programs set or show the time from it).
    Zda,
}

impl Sentence {
    pub const ALL: [Sentence; 6] = [Sentence::Rmc, Sentence::Gga, Sentence::Gsa, Sentence::Gsv, Sentence::Vtg, Sentence::Zda];

    /// From the three-letter sentence type ("RMC", case-insensitive).
    pub fn parse(s: &str) -> Option<Sentence> {
        Some(match s.to_ascii_uppercase().as_str() {
            "RMC" => Sentence::Rmc,
            "GGA" => Sentence::Gga,
            "GSA" => Sentence::Gsa,
            "GSV" => Sentence::Gsv,
            "VTG" => Sentence::Vtg,
            "ZDA" => Sentence::Zda,
            _ => return None,
        })
    }
}

/// XOR of the bytes between '$' and '*', as two upper-case hex digits.
pub fn checksum(body: &str) -> String {
    format!("{:02X}", body.bytes().fold(0u8, |a, b| a ^ b))
}

/// "$<body>*CS\r\n".
pub fn sentence(body: &str) -> String {
    format!("${body}*{}{EOL}", checksum(body))
}

/// |value| degrees as d..dmm.mmmm (minutes rounded once to 4 decimals, carrying into the degrees); also whether
/// the rounded value is zero.
fn deg_min(value: f64, deg_digits: usize) -> (String, bool) {
    let abs = value.abs();
    let mut deg = abs.floor() as u64;
    let mut units = ((abs - deg as f64) * 60.0 * 10_000.0).round() as u64;
    if units >= 60 * 10_000 {
        deg += 1;
        units -= 60 * 10_000;
    }
    (format!("{deg:0deg_digits$}{:02}.{:04}", units / 10_000, units % 10_000), deg == 0 && units == 0)
}

/// ["ddmm.mmmm", "N"|"S", "dddmm.mmmm", "E"|"W"]; empty without a fix. Zero after rounding is N / E.
fn lat_lon(fix: &Fix) -> [String; 4] {
    if !fix.valid {
        return Default::default();
    }
    let (lat, lat0) = deg_min(fix.lat, 2);
    let (lon, lon0) = deg_min(fix.lon, 3);
    let ns = if fix.lat < 0.0 && !lat0 { "S" } else { "N" };
    let ew = if fix.lon < 0.0 && !lon0 { "W" } else { "E" };
    [lat, ns.into(), lon, ew.into()]
}

/// The fix time rounded to the centisecond NMEA reports, so time and date roll over together.
fn utc(fix: &Fix) -> Utc {
    Utc::from_ms((fix.time_ms / 10.0).round() * 10.0)
}

fn time_field(t: &Utc) -> String {
    format!("{:02}{:02}{:02}.{:02}", t.hour, t.minute, t.second, t.millis / 10)
}

fn date_field(t: &Utc) -> String {
    format!("{:02}{:02}{:02}", t.day, t.month, t.year.rem_euclid(100))
}

fn course(fix: &Fix) -> String {
    fix.heading().filter(|_| fix.valid).map(|h| format!("{h:.1}")).unwrap_or_default()
}

pub fn rmc(fix: &Fix) -> String {
    let t = utc(fix);
    let [lat, ns, lon, ew] = lat_lon(fix);
    let v = fix.valid;
    let body = [
        format!("{TALKER}RMC"),
        time_field(&t),
        (if v { "A" } else { "V" }).into(),
        lat,
        ns,
        lon,
        ew,
        if v { format!("{:.2}", fix.speed() * MS_TO_KNOTS) } else { String::new() },
        course(fix),
        date_field(&t),
        String::new(), // magnetic variation
        String::new(), // its direction
        (if v { "A" } else { "N" }).into(),
    ];
    sentence(&body.join(","))
}

pub fn gga(fix: &Fix) -> String {
    let t = utc(fix);
    let [lat, ns, lon, ew] = lat_lon(fix);
    let alt = fix.alt();
    let body = [
        format!("{TALKER}GGA"),
        time_field(&t),
        lat,
        ns,
        lon,
        ew,
        (if fix.valid { GGA_QUALITY_GPS } else { GGA_QUALITY_INVALID }).to_string(),
        format!("{:02}", fix.used()),
        if fix.valid { format!("{:.1}", fix.hdop()) } else { String::new() },
        alt.map(|a| format!("{a:.1}")).unwrap_or_default(),
        "M".into(),
        // Geoid separation: the altitude is already above mean sea level.
        (if alt.is_some() { "0.0" } else { "" }).into(),
        "M".into(),
        String::new(), // age of DGPS data
        String::new(), // DGPS station
    ];
    sentence(&body.join(","))
}

pub fn gsa(fix: &Fix) -> String {
    let used: Vec<u32> = fix.constellation().iter().filter(|s| s.snr.is_some()).map(|s| s.prn).collect();
    let mut body = vec![format!("{TALKER}GSA"), "A".into()];
    let mode = if !fix.valid {
        GSA_FIX_NONE
    } else if fix.is_3d() {
        GSA_FIX_3D
    } else {
        GSA_FIX_2D
    };
    body.push(mode.to_string());
    for i in 0..MAX_CHANNELS {
        body.push(used.get(i).map(|p| format!("{p:02}")).unwrap_or_default());
    }
    if fix.valid {
        body.extend([format!("{:.1}", fix.pdop()), format!("{:.1}", fix.hdop()), format!("{:.1}", fix.vdop())]);
    } else {
        body.extend([String::new(), String::new(), String::new()]);
    }
    sentence(&body.join(","))
}

pub fn gsv(fix: &Fix) -> Vec<String> {
    let sats = fix.constellation();
    let total = sats.len().div_ceil(GSV_SATS_PER_SENTENCE).max(1);
    (0..total)
        .map(|m| {
            let mut body = vec![format!("{TALKER}GSV"), total.to_string(), (m + 1).to_string(), format!("{:02}", sats.len())];
            for s in sats.iter().skip(m * GSV_SATS_PER_SENTENCE).take(GSV_SATS_PER_SENTENCE) {
                body.push(format!("{:02}", s.prn));
                body.push(format!("{:02}", s.elevation));
                body.push(format!("{:03}", s.azimuth));
                body.push(s.snr.map(|n| format!("{n:02}")).unwrap_or_default());
            }
            sentence(&body.join(","))
        })
        .collect()
}

pub fn vtg(fix: &Fix) -> String {
    let v = fix.valid;
    let body = [
        format!("{TALKER}VTG"),
        course(fix),
        "T".into(),
        String::new(), // magnetic course
        "M".into(),
        if v { format!("{:.2}", fix.speed() * MS_TO_KNOTS) } else { String::new() },
        "N".into(),
        if v { format!("{:.2}", fix.speed() * MS_TO_KMH) } else { String::new() },
        "K".into(),
        (if v { "A" } else { "N" }).into(),
    ];
    sentence(&body.join(","))
}

/// $GPZDA,hhmmss.ss,dd,mm,yyyy,zh,zm: UTC with the four-digit year; the local zone fields are 00 (UTC).
pub fn zda(fix: &Fix) -> String {
    let t = utc(fix);
    let body = [
        format!("{TALKER}ZDA"),
        time_field(&t),
        format!("{:02}", t.day),
        format!("{:02}", t.month),
        format!("{:04}", t.year),
        ZDA_LOCAL_ZONE.into(),
        ZDA_LOCAL_ZONE.into(),
    ];
    sentence(&body.join(","))
}

/// One epoch of the selected sentences (all when `only` is empty), in the order RMC, GGA, GSA, GSV..., VTG, ZDA.
pub fn epoch(fix: &Fix, only: &[Sentence]) -> String {
    let want = |s: Sentence| only.is_empty() || only.contains(&s);
    let mut out = String::new();
    for s in Sentence::ALL {
        if !want(s) {
            continue;
        }
        match s {
            Sentence::Rmc => out += &rmc(fix),
            Sentence::Gga => out += &gga(fix),
            Sentence::Gsa => out += &gsa(fix),
            Sentence::Gsv => gsv(fix).iter().for_each(|g| out += g),
            Sentence::Vtg => out += &vtg(fix),
            Sentence::Zda => out += &zda(fix),
        }
    }
    out
}
