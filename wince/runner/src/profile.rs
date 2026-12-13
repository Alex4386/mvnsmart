//! Device profiles (see wince_hle::device_profile): given with --profile, else found as wince-profile.json at the
//! root of a --mount folder, else in the current directory when nothing is mounted. The profile's mounts are added
//! (a --mount for the same CE path wins), a mount without hostDir is asked for on the terminal, and its autorun exe
//! runs when --run is not given.

use crate::constants::PROFILE_FILE;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use wince_hle::device_profile::{DeviceProfile, parse_profile};

pub struct Loaded {
    pub path: PathBuf,
    pub profile: DeviceProfile,
}

/// The profile to use, if any.
pub fn find(explicit: Option<&Path>, mounts: &[(String, PathBuf)]) -> Result<Option<Loaded>, String> {
    let path = match explicit {
        Some(p) => p.to_path_buf(),
        None => {
            let found = mounts.iter().map(|(_, dir)| dir.join(PROFILE_FILE)).find(|p| p.is_file());
            match found {
                Some(p) => p,
                None if mounts.is_empty() && Path::new(PROFILE_FILE).is_file() => PathBuf::from(PROFILE_FILE),
                None => return Ok(None),
            }
        }
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("profile {}: {e}", path.display()))?;
    let profile = parse_profile(&bytes).map_err(|e| format!("profile {}: {e}", path.display()))?;
    Ok(Some(Loaded { path, profile }))
}

/// --mount entries plus the profile's mounts that --mount does not cover. `ask` supplies a host folder for a profile
/// mount without hostDir (None = the user gave none).
pub fn resolve_mounts(
    loaded: Option<&Loaded>,
    cli: &[(String, PathBuf)],
    mut ask: impl FnMut(&str) -> Option<PathBuf>,
) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = cli.to_vec();
    let Some(l) = loaded else { return Ok(out) };
    let base = l.path.parent().map(Path::to_path_buf).unwrap_or_default();
    for m in &l.profile.mounts {
        if out.iter().any(|(ce, _)| ce.eq_ignore_ascii_case(&m.ce_path)) {
            continue;
        }
        let dir = match &m.host_dir {
            Some(h) => base.join(h),
            None => ask(&m.ce_path).ok_or_else(|| {
                format!("profile mount {} has no hostDir: pass --mount \"{}=DIR\"", m.ce_path, m.ce_path)
            })?,
        };
        out.push((m.ce_path.clone(), dir));
    }
    Ok(out)
}

/// Asks for a host folder on the terminal. None when stdin is not a terminal or the answer is empty.
pub fn ask_on_terminal(ce_path: &str) -> Option<PathBuf> {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return None;
    }
    eprint!("Host folder to mount at {ce_path}: ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    stdin.lock().read_line(&mut line).ok()?;
    let answer = line.trim().trim_matches('"').trim();
    (!answer.is_empty()).then(|| PathBuf::from(answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("wince-profile-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn finds_profile_in_mount_root() {
        let a = temp_dir("a");
        let b = temp_dir("b");
        std::fs::write(
            b.join(PROFILE_FILE),
            br#"{"screenWidth":320,"screenHeight":240,"registrySeed":[{"key":"HKEY_LOCAL_MACHINE\\X","value":"V","type":"REG_SZ","data":"d"}]}"#,
        )
        .unwrap();
        let mounts = vec![(r"\A".to_string(), a.clone()), (r"\B".to_string(), b.clone())];
        let l = find(None, &mounts).unwrap().unwrap();
        assert_eq!(l.path, b.join(PROFILE_FILE));
        let c = &l.profile.config;
        assert_eq!((c.screen_width, c.screen_height, c.registry_seed.len()), (320, 240, 1));
        assert!(find(None, &mounts[..1]).unwrap().is_none());
        std::fs::write(a.join("bad.json"), b"{").unwrap();
        assert!(find(Some(&a.join("bad.json")), &mounts).is_err());
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn profile_mounts_resolve_relative_to_the_profile_and_ask_when_missing() {
        let d = temp_dir("m");
        let p = d.join("dev.profile.json");
        std::fs::write(
            &p,
            br#"{"mounts":[{"cePath":"\\Storage Card","hostDir":"card"},{"cePath":"\\SDMMC"},{"cePath":"\\Cli"}],
                "autorun":{"exe":"\\Storage Card\\App.exe","args":"-x"}}"#,
        )
        .unwrap();
        let l = find(Some(&p), &[]).unwrap().unwrap();
        let cli = vec![(r"\cli".to_string(), PathBuf::from("given"))];
        let mut asked = Vec::new();
        let m = resolve_mounts(Some(&l), &cli, |ce| {
            asked.push(ce.to_string());
            Some(PathBuf::from("answer"))
        })
        .unwrap();
        assert_eq!(asked, vec![r"\SDMMC".to_string()]);
        assert_eq!(m[0], (r"\cli".to_string(), PathBuf::from("given")));
        assert_eq!(m[1], (r"\Storage Card".to_string(), d.join("card")));
        assert_eq!(m[2], (r"\SDMMC".to_string(), PathBuf::from("answer")));
        assert!(resolve_mounts(Some(&l), &cli, |_| None).is_err());
        assert_eq!(l.profile.autorun.as_ref().map(|a| a.args.as_str()), Some("-x"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
