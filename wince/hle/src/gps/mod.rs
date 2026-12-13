//! The emulated GPS receiver. The host reports a position fix once per second (`set_fix`); every configured output
//! encodes it for one serial device in its protocol (NMEA 0183, SiRF binary, u-blox UBX), and the GPS Intermediate
//! Driver API (gpsapi.dll, when enabled) reports it to programs that use GPSID instead of a port. Hosts that already
//! have receiver bytes (an NMEA log replay) push them as is with `push_raw`.

pub mod fix;
pub mod gpsid;
pub mod nmea;
pub mod sirf;
pub mod ubx;

#[cfg(test)]
mod tests;

use crate::api::ApiTable;
use crate::emu::Emu;
use crate::fs;
pub use fix::Fix;

/// What a GPS output device speaks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// NMEA 0183 sentences; empty = all (RMC, GGA, GSA, GSV, VTG, ZDA).
    Nmea { sentences: Vec<nmea::Sentence> },
    /// SiRF binary: MID 41 Geodetic Navigation Data.
    Sirf,
    /// u-blox UBX: NAV-POSLLH, NAV-VELNED, NAV-SOL, NAV-TIMEUTC, NAV-PVT.
    Ubx,
}

impl Protocol {
    pub fn is_nmea(&self) -> bool {
        matches!(self, Protocol::Nmea { .. })
    }
}

/// One serial device that carries GPS data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// Stream-driver name as CreateFile sees it, normalized: "COM2:", "GPD0:", ...
    pub device: String,
    pub protocol: Protocol,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GpsConfig {
    /// Empty = every COMn: port carries NMEA.
    pub outputs: Vec<Output>,
    /// Provide gpsapi.dll (the GPS Intermediate Driver). Off by default: a program may prefer GPSID over a port
    /// when it finds the DLL, so only devices that ship GPSID should enable it.
    pub api: bool,
}

/// The stream every COMn: port reads when no outputs are configured.
const ANY_COM_STREAM: &str = "COM*";
static NMEA_ALL: Protocol = Protocol::Nmea { sentences: Vec::new() };

impl GpsConfig {
    /// The GPS stream a serial device reads, or None if it carries no GPS data.
    pub fn stream_for(&self, device: &str) -> Option<String> {
        if self.outputs.is_empty() {
            return fs::path::com_port_name(device).map(|_| ANY_COM_STREAM.to_string());
        }
        self.outputs.iter().find(|o| o.device.eq_ignore_ascii_case(device)).map(|o| o.device.clone())
    }

    /// (stream, protocol) of every output.
    fn targets(&self) -> Vec<(&str, &Protocol)> {
        if self.outputs.is_empty() {
            return vec![(ANY_COM_STREAM, &NMEA_ALL)];
        }
        self.outputs.iter().map(|o| (o.device.as_str(), &o.protocol)).collect()
    }
}

/// Normalizes a device name from the config ("com2", "\\GPD0:", "$device\\GPS1") to "XXXn:".
pub fn normalize_device(name: &str) -> Option<String> {
    fs::path::com_port_name(name).or_else(|| fs::path::device_name(&format!("{}:", name.trim().trim_end_matches(':'))))
}

#[derive(Default)]
pub struct GpsState {
    /// The fix last reported by the host, and the host clock (Platform::now_ms) when it arrived.
    pub last: Option<(Fix, f64)>,
    /// Open GPSID handles (their kernel handle values), to signal on new data.
    pub opens: Vec<u32>,
}

/// Encodes one epoch for a protocol.
pub fn encode(protocol: &Protocol, fix: &Fix) -> Vec<u8> {
    match protocol {
        Protocol::Nmea { sentences } => nmea::epoch(fix, sentences).into_bytes(),
        Protocol::Sirf => sirf::epoch(fix),
        Protocol::Ubx => ubx::epoch(fix),
    }
}

/// The host's report for this second: feeds every output and GPSID.
pub fn set_fix(emu: &mut Emu, fix: Fix) {
    let targets: Vec<(String, Vec<u8>)> = emu.cfg.gps.targets().into_iter().map(|(s, p)| (s.to_string(), encode(p, &fix))).collect();
    for (stream, bytes) in targets {
        fs::serial_push(emu, &stream, &bytes);
    }
    let now = emu.plat.now_ms();
    emu.gps.last = Some((fix, now));
    gpsid::on_new_data(emu);
}

/// Receiver bytes from the host (e.g. a recorded NMEA log), delivered as is to every NMEA output.
pub fn push_raw(emu: &mut Emu, data: &[u8]) {
    let streams: Vec<String> =
        emu.cfg.gps.targets().into_iter().filter(|(_, p)| p.is_nmea()).map(|(s, _)| s.to_string()).collect();
    for s in streams {
        fs::serial_push(emu, &s, data);
    }
}

pub fn register(t: &mut ApiTable) {
    gpsid::register(t);
}
