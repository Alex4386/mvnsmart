//! Device profiles: an EmulatorConfig JSON document (screen size, registry seed, GPS ports) describing the device
//! an app expects. Given with --profile, or found as wince-profile.json at the root of a mounted folder.

use crate::constants::PROFILE_FILE;
use std::path::{Path, PathBuf};
use wince_hle::Config;
use wince_hle::config_json::parse_config;

/// The profile to use: `explicit`, else the first mount root that has PROFILE_FILE. None when there is neither.
pub fn load(explicit: Option<&Path>, mounts: &[(String, PathBuf)]) -> Result<Option<(PathBuf, Config)>, String> {
    let path = match explicit {
        Some(p) => p.to_path_buf(),
        None => match mounts.iter().map(|(_, dir)| dir.join(PROFILE_FILE)).find(|p| p.is_file()) {
            Some(p) => p,
            None => return Ok(None),
        },
    };
    let bytes = std::fs::read(&path).map_err(|e| format!("profile {}: {e}", path.display()))?;
    let cfg = parse_config(&bytes).map_err(|e| format!("profile {}: {e}", path.display()))?;
    Ok(Some((path, cfg)))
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
        let (path, cfg) = load(None, &mounts).unwrap().unwrap();
        assert_eq!(path, b.join(PROFILE_FILE));
        assert_eq!((cfg.screen_width, cfg.screen_height, cfg.registry_seed.len()), (320, 240, 1));
        assert!(load(None, &mounts[..1]).unwrap().is_none());
        std::fs::write(a.join("bad.json"), b"{").unwrap();
        assert!(load(Some(&a.join("bad.json")), &mounts).is_err());
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }
}
