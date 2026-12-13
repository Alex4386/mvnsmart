use super::emu::emu;
use crate::api::ApiTable;
use crate::gwes::gdi::api_dc::device_caps;
use crate::gwes::gdi::constants::*;

/// Every API in the "gwes/gdi" section of docs/api-ownership.md is registered by gdi::register, and nothing else.
#[test]
fn registers_every_owned_api() {
    let doc = include_str!("../../../../../docs/api-ownership.md");
    let section = doc.split("## gwes/gdi").nth(1).expect("section").split("\n## ").next().unwrap();
    let owned: Vec<(String, String)> = section
        .lines()
        .filter_map(|l| l.strip_prefix("- `"))
        .map(|l| {
            let id = l.split('`').next().unwrap();
            let (dll, name) = id.split_once('!').unwrap();
            (dll.to_string(), name.to_string())
        })
        .collect();
    assert_eq!(owned.len(), 80);
    let mut t = ApiTable::default();
    crate::gwes::gdi::register(&mut t);
    for (dll, name) in &owned {
        assert!(t.get(dll, name).is_some(), "{dll}!{name} not registered");
    }
    assert_eq!(t.len(), owned.len(), "registers APIs outside the gdi section");
}

#[test]
fn device_caps_of_the_display() {
    let (emu, _) = emu();
    assert_eq!(device_caps(&emu, HORZRES), 480);
    assert_eq!(device_caps(&emu, VERTRES), 272);
    assert_eq!(device_caps(&emu, BITSPIXEL), 16);
    assert_eq!(device_caps(&emu, PLANES), 1);
    assert_eq!(device_caps(&emu, LOGPIXELSX), 96);
    assert_eq!(device_caps(&emu, TECHNOLOGY), DT_RASDISPLAY as i32);
    assert_eq!(device_caps(&emu, NUMCOLORS), -1);
    assert_ne!(device_caps(&emu, RASTERCAPS) as u32 & RC_STRETCHBLT, 0);
    assert_eq!(device_caps(&emu, HORZSIZE), 127);
}
