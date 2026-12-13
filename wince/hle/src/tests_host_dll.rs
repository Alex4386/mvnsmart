//! Host DLLs from the device profile (image and plugin forms) and the device manager hosting a stream driver from a
//! plugin DLL: RegisterDevice -> XXX_Init, CreateFileW -> XXX_Open, DeviceIoControl -> XXX_IOControl, ...

use crate::config_json::parse_config;
use crate::host_dll::{GuestMem, HOST_CALL_ARGS, HostCallResult, HostDllKind, HostDlls, base64_decode, base64_encode};
use crate::kernel::tests::util::{api, host_thread, map, ret};
use crate::mem;
use crate::testing::fake_emu;
use std::cell::RefCell;
use std::rc::Rc;

const SCRATCH: u32 = 0x0003_0000;
const ID: [u8; 16] = *b"0123456789abcdef";
const IOCTL_GET_ID: u32 = 1;
const ERROR_NOT_SUPPORTED: u32 = 50;
const ERROR_MOD_NOT_FOUND: u32 = 126;
const ERROR_PROC_NOT_FOUND: u32 = 127;
const GENERIC_READ_WRITE: u32 = 0xC000_0000;
const OPEN_EXISTING: u32 = 3;
const INVALID_HANDLE_VALUE: u32 = 0xFFFF_FFFF;

/// A device-identity stream driver implemented on the host, recording the calls it gets.
struct OemDev {
    calls: Rc<RefCell<Vec<String>>>,
}

impl HostDlls for OemDev {
    fn call(&mut self, dll: &str, name: &str, args: &[u32; HOST_CALL_ARGS], mem: &mut dyn GuestMem) -> Option<HostCallResult> {
        assert_eq!(dll, "oemdev.dll");
        self.calls.borrow_mut().push(name.to_string());
        let ok = |ret| Some(HostCallResult { ret, last_error: None });
        match name {
            "OEM_Init" => ok(0x100),
            "OEM_Open" => {
                assert_eq!(args[0], 0x100, "Open gets Init's context");
                ok(0x200)
            }
            "OEM_IOControl" => {
                assert_eq!(args[0], 0x200, "IOControl gets Open's context");
                if args[1] != IOCTL_GET_ID {
                    return Some(HostCallResult { ret: 0, last_error: Some(ERROR_NOT_SUPPORTED) });
                }
                assert!(mem.write(args[4], &ID[..(args[5] as usize).min(16)]));
                assert!(mem.write(args[6], &16u32.to_le_bytes()));
                ok(1)
            }
            "OEM_Close" | "OEM_Deinit" => ok(1),
            _ => None,
        }
    }
}

fn wide(emu: &mut crate::Emu, addr: u32, s: &str) -> u32 {
    let b: Vec<u8> = s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    mem::write(emu, addr, &b);
    addr
}

const PLUGIN: &str = r#"{"hostDlls":[{"name":"OemDev","data":{"x":1},"exports":{
    "OEM_Init":"() => 0x100","OEM_Open":"","OEM_IOControl":"","OEM_Close":"","OEM_Deinit":"","OEM_Extra":""}}]}"#;

#[test]
fn parses_both_forms() {
    let cfg = parse_config(PLUGIN.as_bytes()).unwrap();
    assert_eq!(cfg.host_dlls.len(), 1);
    assert_eq!(cfg.host_dlls[0].name, "oemdev.dll");
    let HostDllKind::Plugin(names) = &cfg.host_dlls[0].kind else { panic!() };
    assert!(names.contains(&"OEM_IOControl".to_string()) && names.len() == 6);
    let img = base64_encode(b"MZ\x90\x00rest");
    let cfg = parse_config(format!(r#"{{"hostDlls":[{{"name":"oem.dll","image":"{img}"}},{{"name":"x","exports":["A","B"]}}]}}"#).as_bytes()).unwrap();
    assert_eq!(cfg.host_dlls[0].kind, HostDllKind::Image(b"MZ\x90\x00rest".to_vec()));
    assert_eq!(cfg.host_dlls[1].name, "x.dll");
    for bad in [
        r#"{"hostDlls":[{"name":"coredll.dll","exports":[]}]}"#,
        r#"{"hostDlls":[{"name":"a.dll"}]}"#,
        r#"{"hostDlls":[{"name":"a.dll","image":"TVo=","exports":[]}]}"#,
        r#"{"hostDlls":[{"name":"a.dll","image":"AAAA"}]}"#,
        r#"{"hostDlls":[{"name":"\\Windows\\a.dll","exports":[]}]}"#,
        r#"{"hostDlls":[{"name":"a.dll","exports":[]},{"name":"A","exports":[]}]}"#,
    ] {
        assert!(parse_config(bad.as_bytes()).is_err(), "{bad}");
    }
    assert_eq!(base64_decode(&base64_encode(&ID)).unwrap(), ID);
    assert_eq!(base64_encode(b"ab"), "YWI=");
}

#[test]
fn image_dlls_are_placed_in_windows() {
    let img = base64_encode(b"MZ-not-really-a-pe");
    let (mut emu, _) = fake_emu(parse_config(format!(r#"{{"hostDlls":[{{"name":"oem.dll","image":"{img}"}}]}}"#).as_bytes()).unwrap());
    assert_eq!(crate::fs::read_all(&mut emu, "\\Windows\\oem.dll").unwrap(), b"MZ-not-really-a-pe");
}

#[test]
fn stream_driver_from_a_plugin_dll() {
    let (mut emu, _) = fake_emu(parse_config(PLUGIN.as_bytes()).unwrap());
    let calls = Rc::new(RefCell::new(Vec::new()));
    emu.set_host_dlls(Box::new(OemDev { calls: calls.clone() }));
    host_thread(&mut emu);
    map(&mut emu, SCRATCH, 0x1000);
    let pfx = wide(&mut emu, SCRATCH, "OEM");
    let lib = wide(&mut emu, SCRATCH + 0x20, "oemdev.dll");
    let dev = wide(&mut emu, SCRATCH + 0x60, "OEM1:");
    let (out, ret_len) = (SCRATCH + 0x100, SCRATCH + 0x200);

    // The plugin DLL loads like any DLL and exports what the profile declares.
    let h = ret(api(&mut emu, "LoadLibraryW", &[lib]));
    assert_ne!(h, 0);
    let name = wide(&mut emu, SCRATCH + 0x300, "OEM_Extra");
    assert_ne!(ret(api(&mut emu, "GetProcAddressW", &[h, name])), 0);
    let name = wide(&mut emu, SCRATCH + 0x300, "OEM_Nope");
    assert_eq!(ret(api(&mut emu, "GetProcAddressW", &[h, name])), 0);

    let reg = ret(api(&mut emu, "RegisterDevice", &[pfx, 1, lib, 0]));
    assert_ne!(reg, 0);
    // The name is taken now.
    assert_eq!(ret(api(&mut emu, "RegisterDevice", &[pfx, 1, lib, 0])), 0);
    let f = ret(api(&mut emu, "CreateFileW", &[dev, GENERIC_READ_WRITE, 0, 0, OPEN_EXISTING, 0, 0]));
    assert!(f != 0 && f != INVALID_HANDLE_VALUE);
    assert_eq!(ret(api(&mut emu, "DeviceIoControl", &[f, IOCTL_GET_ID, 0, 0, out, 16, ret_len, 0])), 1);
    assert_eq!(mem::read(&mut emu, out, 16), ID);
    assert_eq!(mem::r32(&mut emu, ret_len), 16);
    // A failing IOCTL passes the plugin's last error through.
    assert_eq!(ret(api(&mut emu, "DeviceIoControl", &[f, 7, 0, 0, out, 16, ret_len, 0])), 0);
    assert_eq!(ret(api(&mut emu, "GetLastError", &[])), ERROR_NOT_SUPPORTED);
    // No Read export: ReadFile fails cleanly.
    assert_eq!(ret(api(&mut emu, "ReadFile", &[f, out, 4, ret_len, 0])), 0);
    assert_eq!(ret(api(&mut emu, "CloseHandle", &[f])), 1);
    assert_eq!(ret(api(&mut emu, "DeregisterDevice", &[reg])), 1);
    assert_eq!(
        *calls.borrow(),
        ["OEM_Init", "OEM_Open", "OEM_IOControl", "OEM_IOControl", "OEM_Close", "OEM_Deinit"].map(String::from).to_vec()
    );
    // Gone: the name no longer opens, the handle no longer deregisters.
    assert_eq!(ret(api(&mut emu, "CreateFileW", &[dev, GENERIC_READ_WRITE, 0, 0, OPEN_EXISTING, 0, 0])), INVALID_HANDLE_VALUE);
    assert_eq!(ret(api(&mut emu, "DeregisterDevice", &[reg])), 0);
}

#[test]
fn missing_drivers_and_providers_fail_cleanly() {
    let (mut emu, _) = fake_emu(parse_config(PLUGIN.as_bytes()).unwrap());
    host_thread(&mut emu);
    map(&mut emu, SCRATCH, 0x1000);
    let pfx = wide(&mut emu, SCRATCH, "XYZ");
    let lib = wide(&mut emu, SCRATCH + 0x20, "nothere.dll");
    assert_eq!(ret(api(&mut emu, "RegisterDevice", &[pfx, 0, lib, 0])), 0);
    assert_eq!(ret(api(&mut emu, "GetLastError", &[])), ERROR_MOD_NOT_FOUND);
    // A plugin DLL without a provider: Init fails, so does the registration.
    let pfx = wide(&mut emu, SCRATCH, "OEM");
    let lib = wide(&mut emu, SCRATCH + 0x20, "oemdev.dll");
    assert_eq!(ret(api(&mut emu, "RegisterDevice", &[pfx, 1, lib, 0])), 0);
    assert_eq!(ret(api(&mut emu, "GetLastError", &[])), ERROR_PROC_NOT_FOUND);
    // DeviceIoControl on something that is not a stream driver.
    assert_eq!(ret(api(&mut emu, "DeviceIoControl", &[0x1234, 1, 0, 0, 0, 0, 0, 0])), 0);
    assert_eq!(ret(api(&mut emu, "GetLastError", &[])), ERROR_NOT_SUPPORTED);
}
