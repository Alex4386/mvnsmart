//! Command-line parsing for wince-run.

use crate::constants::DEFAULT_SECONDS;
use std::path::PathBuf;

pub const HELP: &str = "\
wince-run: headless Windows CE 5.0 (ARM) runner

USAGE:
  wince-run [OPTIONS] --run <CE-EXE-PATH>
  wince-run [OPTIONS] --profile <FILE>        (mounts and autorun from the profile)
  wince-run                                   (uses ./wince-profile.json)

OPTIONS:
  --mount CEPATH=HOSTDIR   Mount a host directory at a CE path (repeatable), e.g.
                           --mount \"\\Storage Card=D:\\nav\". Mount ids are assigned 0, 1, ... in order.
  --run EXE                CE path of the exe to start, e.g. \"\\Storage Card\\Bin\\App.exe\"
  --args STR               Command line passed to the exe (default: empty)
  --list CEPATH            List a guest directory (after mounting) and exit unless --run is given
  --seconds N              Wall-clock budget in seconds (default 30)
  --max-insns N            Stop after N guest instructions
  --trace-api              Log every HLE API call (slow; needs --log-level debug)
  --trace-from N           Like --trace-api, but only once N guest instructions have run
  --gps-nmea FILE          Feed NMEA sentences from FILE, one epoch per second
  --tap X,Y@SECONDS        Tap the screen at (X,Y) SECONDS after start (repeatable)
  --screen WxH             Screen size (default: the profile's, else 320x240)
  --profile FILE           Device profile JSON: screenWidth/screenHeight, registrySeed,
                           gpsOutputs [{device, protocol: nmea|sirf|ubx, sentences?}], gpsApi,
                           patches [{module, rva|addr, bytes, expect?, name?}] (binary patches),
                           oemInfo (SPI_GETOEMINFO model string),
                           mounts [{cePath, hostDir}] and autorun {exe, args}. hostDir is relative to
                           the profile; a mount without one is asked for on the terminal. Without
                           --profile: wince-profile.json at the root of a --mount folder, else in the
                           current directory when nothing is mounted. --mount/--run/--args override it.
  --frames DIR             Write PNG frames to DIR (the last frame on exit as last.png)
  --frame-every N          Also write every Nth presented frame (default 0 = only on exit)
  --font PATH              TrueType font for text (default C:\\Windows\\Fonts\\malgun.ttf if present,
                           else any .ttf under C:\\Windows\\Fonts, else a built-in box glyph)
  --storage FILE           Persistent key/value store (default: wince-storage.json next to the frames
                           directory, or in the current directory)
  --tz MINUTES             Local time offset from UTC in minutes (default: the host's)
  --log-level LEVEL        debug | info | warn | error (default info)
  -h, --help               Show this help
";

#[derive(Debug, Clone, PartialEq)]
pub struct Tap {
    pub x: i32,
    pub y: i32,
    pub at_s: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub mounts: Vec<(String, PathBuf)>,
    pub run: Option<String>,
    pub args: String,
    pub list: Vec<String>,
    pub seconds: f64,
    pub max_insns: Option<u64>,
    pub trace_api: bool,
    pub trace_from: Option<u64>,
    pub gps_nmea: Option<PathBuf>,
    pub taps: Vec<Tap>,
    pub screen: Option<(u32, u32)>,
    pub profile: Option<PathBuf>,
    pub frames: Option<PathBuf>,
    pub frame_every: u32,
    pub font: Option<PathBuf>,
    pub storage: Option<PathBuf>,
    pub tz: Option<i32>,
    pub log_level: u8,
    pub help: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            mounts: Vec::new(),
            run: None,
            args: String::new(),
            list: Vec::new(),
            seconds: DEFAULT_SECONDS,
            max_insns: None,
            trace_api: false,
            trace_from: None,
            gps_nmea: None,
            taps: Vec::new(),
            screen: None,
            profile: None,
            frames: None,
            frame_every: 0,
            font: None,
            storage: None,
            tz: None,
            log_level: 1,
            help: false,
        }
    }
}

fn num<T: std::str::FromStr>(flag: &str, v: &str) -> Result<T, String> {
    v.trim().parse::<T>().map_err(|_| format!("{flag}: bad number {v:?}"))
}

pub fn parse_tap(v: &str) -> Result<Tap, String> {
    let (xy, at) = v.split_once('@').ok_or_else(|| format!("--tap: expected X,Y@SECONDS, got {v:?}"))?;
    let (x, y) = xy.split_once(',').ok_or_else(|| format!("--tap: expected X,Y@SECONDS, got {v:?}"))?;
    let at_s: f64 = num("--tap", at)?;
    if !at_s.is_finite() || at_s < 0.0 {
        return Err(format!("--tap: bad time {at:?}"));
    }
    Ok(Tap { x: num("--tap", x)?, y: num("--tap", y)?, at_s })
}

pub fn parse_screen(v: &str) -> Result<(u32, u32), String> {
    let (w, h) = v.split_once(['x', 'X']).ok_or_else(|| format!("--screen: expected WxH, got {v:?}"))?;
    let (w, h): (u32, u32) = (num("--screen", w)?, num("--screen", h)?);
    if w == 0 || h == 0 || w > 4096 || h > 4096 {
        return Err(format!("--screen: bad size {v:?}"));
    }
    Ok((w, h))
}

pub fn parse_mount(v: &str) -> Result<(String, PathBuf), String> {
    let (ce, host) = v.split_once('=').ok_or_else(|| format!("--mount: expected CEPATH=HOSTDIR, got {v:?}"))?;
    if ce.is_empty() || host.is_empty() {
        return Err(format!("--mount: expected CEPATH=HOSTDIR, got {v:?}"));
    }
    Ok((ce.to_string(), PathBuf::from(host)))
}

fn level(v: &str) -> Result<u8, String> {
    match v.to_ascii_lowercase().as_str() {
        "debug" => Ok(0),
        "info" => Ok(1),
        "warn" => Ok(2),
        "error" => Ok(3),
        _ => Err(format!("--log-level: unknown level {v:?}")),
    }
}

/// Parses argv (without the program name).
pub fn parse(args: &[String]) -> Result<Options, String> {
    let mut o = Options::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        // Accept both "--flag value" and "--flag=value".
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (a.as_str(), None),
        };
        let mut val = || -> Result<String, String> {
            match &inline {
                Some(v) => Ok(v.clone()),
                None => it.next().cloned().ok_or_else(|| format!("{flag}: missing value")),
            }
        };
        match flag {
            "-h" | "--help" => o.help = true,
            "--mount" => o.mounts.push(parse_mount(&val()?)?),
            "--run" => o.run = Some(val()?),
            "--args" => o.args = val()?,
            "--list" => o.list.push(val()?),
            "--seconds" => {
                o.seconds = num(flag, &val()?)?;
                if !(o.seconds.is_finite() && o.seconds > 0.0) {
                    return Err("--seconds: must be > 0".into());
                }
            }
            "--max-insns" => o.max_insns = Some(num(flag, &val()?)?),
            "--trace-api" => o.trace_api = true,
            "--trace-from" => o.trace_from = Some(num(flag, &val()?)?),
            "--gps-nmea" => o.gps_nmea = Some(PathBuf::from(val()?)),
            "--tap" => o.taps.push(parse_tap(&val()?)?),
            "--screen" => o.screen = Some(parse_screen(&val()?)?),
            "--profile" => o.profile = Some(PathBuf::from(val()?)),
            "--frames" => o.frames = Some(PathBuf::from(val()?)),
            "--frame-every" => o.frame_every = num(flag, &val()?)?,
            "--font" => o.font = Some(PathBuf::from(val()?)),
            "--storage" => o.storage = Some(PathBuf::from(val()?)),
            "--tz" => o.tz = Some(num(flag, &val()?)?),
            "--log-level" => o.log_level = level(&val()?)?,
            _ => return Err(format!("unknown option {a:?} (try --help)")),
        }
    }
    o.taps.sort_by(|a, b| a.at_s.total_cmp(&b.at_s));
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Options, String> {
        parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn full() {
        let o = p(&[
            "--mount", r"\Storage Card=D:\nav", "--run", r"\Storage Card\Bin\a.exe", "--args", "-x", "--seconds", "5",
            "--max-insns", "1000", "--trace-api", "--tap", "10,20@3.5", "--tap=1,2@1", "--screen", "800x480",
            "--frames", "out", "--frame-every", "10", "--tz", "540", "--log-level", "warn",
        ])
        .unwrap();
        assert_eq!(o.mounts, vec![(r"\Storage Card".to_string(), PathBuf::from(r"D:\nav"))]);
        assert_eq!(o.run.as_deref(), Some(r"\Storage Card\Bin\a.exe"));
        assert_eq!((o.args.as_str(), o.seconds, o.max_insns, o.trace_api), ("-x", 5.0, Some(1000), true));
        assert_eq!(o.taps, vec![Tap { x: 1, y: 2, at_s: 1.0 }, Tap { x: 10, y: 20, at_s: 3.5 }]);
        assert_eq!((o.screen, o.frame_every, o.tz, o.log_level), (Some((800, 480)), 10, Some(540), 2));
    }

    #[test]
    fn errors() {
        assert!(p(&[]).is_ok(), "the profile may supply what to run");
        assert!(p(&["--help"]).unwrap().help);
        assert!(p(&["--run"]).is_err());
        assert!(p(&["--run", "x", "--bogus"]).is_err());
        assert!(p(&["--run", "x", "--tap", "1,2"]).is_err());
        assert!(p(&["--run", "x", "--screen", "0x5"]).is_err());
        assert!(p(&["--run", "x", "--mount", "nohost"]).is_err());
        assert!(p(&["--run", "x", "--seconds", "-1"]).is_err());
    }
}
