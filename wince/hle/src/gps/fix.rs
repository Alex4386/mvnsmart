//! The position fix the host reports once per second, and the values every output derives from it (DOP, the
//! satellite constellation). Receivers report "no fix" with the current time when `Fix::valid` is false.

/// One second of receiver output. Optional fields are `None` when the source does not know them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fix {
    /// False = the receiver has no position (outputs still report time and "no fix").
    pub valid: bool,
    /// UTC, ms since the Unix epoch.
    pub time_ms: f64,
    /// Degrees, WGS 84.
    pub lat: f64,
    pub lon: f64,
    /// Metres above mean sea level.
    pub alt_m: Option<f64>,
    /// Ground speed, m/s.
    pub speed_mps: Option<f64>,
    /// Course over ground, degrees clockwise from true north.
    pub heading_deg: Option<f64>,
    /// Horizontal accuracy (~1 sigma), metres.
    pub accuracy_m: Option<f64>,
    /// Satellites used in the solution.
    pub satellites: Option<u32>,
}

impl Fix {
    /// A "no fix" report at `time_ms`.
    pub fn none(time_ms: f64) -> Fix {
        Fix { valid: false, time_ms, lat: 0.0, lon: 0.0, alt_m: None, speed_mps: None, heading_deg: None, accuracy_m: None, satellites: None }
    }

    /// Altitude when the fix is 3D.
    pub fn alt(&self) -> Option<f64> {
        self.alt_m.filter(|a| self.valid && a.is_finite())
    }

    /// Ground speed (0 when unknown or negative).
    pub fn speed(&self) -> f64 {
        self.speed_mps.filter(|s| s.is_finite() && *s > 0.0).unwrap_or(0.0)
    }

    /// Course normalized to [0, 360), when known.
    pub fn heading(&self) -> Option<f64> {
        self.heading_deg.filter(|h| h.is_finite()).map(|h| h.rem_euclid(360.0))
    }

    /// 2D (no altitude) or 3D.
    pub fn is_3d(&self) -> bool {
        self.alt().is_some()
    }

    /// Satellites used in the solution (0 without a fix).
    pub fn used(&self) -> usize {
        if !self.valid {
            return 0;
        }
        (self.satellites.unwrap_or(DEFAULT_SATELLITES) as usize).min(MAX_CHANNELS)
    }

    /// HDOP derived from the horizontal accuracy (accuracy ≈ HDOP × UERE), clamped to a plausible range.
    pub fn hdop(&self) -> f64 {
        match self.accuracy_m {
            Some(a) if a.is_finite() && a > 0.0 => (a / UERE_M).clamp(HDOP_MIN, DOP_MAX),
            _ => HDOP_DEFAULT,
        }
    }

    pub fn vdop(&self) -> f64 {
        (self.hdop() * VDOP_PER_HDOP).min(DOP_MAX)
    }

    pub fn pdop(&self) -> f64 {
        let (h, v) = (self.hdop(), self.vdop());
        (h * h + v * v).sqrt().min(DOP_MAX)
    }

    /// Estimated horizontal / vertical position error, metres.
    pub fn h_error(&self) -> f64 {
        self.hdop() * UERE_M
    }
    pub fn v_error(&self) -> f64 {
        self.vdop() * UERE_M
    }

    /// The satellites in view: the used ones with strong signals, plus a few more low ones that are not tracked.
    pub fn constellation(&self) -> Vec<Satellite> {
        let used = self.used();
        let in_view = SKY.len().min(if used == 0 { NO_FIX_IN_VIEW } else { used + EXTRA_IN_VIEW });
        SKY[..in_view]
            .iter()
            .enumerate()
            .map(|(i, &(prn, elevation, azimuth, snr))| Satellite { prn, elevation, azimuth, snr: (i < used).then_some(snr) })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Satellite {
    pub prn: u32,
    /// Degrees above the horizon.
    pub elevation: u32,
    /// Degrees clockwise from true north.
    pub azimuth: u32,
    /// dB-Hz; None when not tracked (not used in the solution).
    pub snr: Option<u32>,
}

/// Satellites reported when the fix does not say.
pub const DEFAULT_SATELLITES: u32 = 8;
/// Receiver channels: at most this many satellites are used (GSA and GPS_POSITION carry 12 PRNs).
pub const MAX_CHANNELS: usize = 12;
/// Satellites in view without a fix, and in view beyond the used ones.
const NO_FIX_IN_VIEW: usize = 6;
const EXTRA_IN_VIEW: usize = 4;

/// User equivalent range error (typical civilian single-frequency value): accuracy ≈ HDOP × UERE.
pub const UERE_M: f64 = 5.0;
pub const HDOP_MIN: f64 = 0.5;
pub const DOP_MAX: f64 = 99.9;
pub const HDOP_DEFAULT: f64 = 1.0;
/// VDOP is typically ~1.5× HDOP.
pub const VDOP_PER_HDOP: f64 = 1.5;

/// An invented, fixed sky (PRN, elevation, azimuth, SNR) sorted by elevation, highest first. Always the same, so
/// the satellite view does not jump between epochs.
const SKY: [(u32, u32, u32, u32); 16] = [
    (12, 78, 41, 47),
    (25, 66, 233, 46),
    (5, 59, 118, 45),
    (29, 52, 302, 44),
    (2, 47, 175, 43),
    (18, 41, 76, 42),
    (21, 36, 261, 40),
    (15, 31, 349, 39),
    (26, 27, 145, 37),
    (10, 22, 204, 36),
    (31, 18, 19, 34),
    (8, 14, 286, 33),
    (16, 11, 98, 31),
    (23, 8, 322, 29),
    (3, 6, 160, 27),
    (27, 4, 250, 25),
];

/// Unit conversions.
pub const MS_TO_KNOTS: f64 = 3600.0 / 1852.0;
pub const MS_TO_KMH: f64 = 3.6;

/// Broken-down UTC time of a fix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Utc {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millis: u32,
}

const MS_PER_DAY: i64 = 86_400_000;

impl Utc {
    pub fn from_ms(ms: f64) -> Utc {
        let t = ms.round() as i64;
        let days = t.div_euclid(MS_PER_DAY);
        let rem = t.rem_euclid(MS_PER_DAY);
        let (year, month, day) = crate::kernel::time::civil_from_days(days);
        Utc {
            year,
            month,
            day,
            hour: (rem / 3_600_000) as u32,
            minute: (rem / 60_000 % 60) as u32,
            second: (rem / 1000 % 60) as u32,
            millis: (rem % 1000) as u32,
        }
    }
}

/// GPS time: the GPS epoch (1980-01-06) in Unix ms, and the GPS−UTC leap-second offset (18 s since 2017-01-01).
pub const GPS_EPOCH_UNIX_MS: f64 = 315_964_800_000.0;
pub const GPS_LEAP_SECONDS: f64 = 18.0;
const MS_PER_WEEK: f64 = 604_800_000.0;

/// (GPS week, time of week in ms) for a UTC time.
pub fn gps_week_tow(utc_ms: f64) -> (u32, u32) {
    let gps = utc_ms - GPS_EPOCH_UNIX_MS + GPS_LEAP_SECONDS * 1000.0;
    let week = (gps / MS_PER_WEEK).floor();
    (week.max(0.0) as u32, (gps - week * MS_PER_WEEK).round() as u32)
}
