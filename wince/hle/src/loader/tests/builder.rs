//! Builds small synthetic PE32 images for the loader tests.

use crate::loader::constants::*;

pub struct Sec {
    pub name: &'static str,
    pub rva: u32,
    pub data: Vec<u8>,
    pub chars: u32,
}

pub struct PeSpec {
    pub machine: u16,
    pub characteristics: u16,
    pub image_base: u32,
    pub entry_rva: u32,
    pub size_of_image: u32,
    pub sections: Vec<Sec>,
    /// (directory index, rva, size)
    pub dirs: Vec<(usize, u32, u32)>,
}

const FILE_ALIGN: u32 = 0x200;
const SECT_ALIGN: u32 = 0x1000;
const E_LFANEW: usize = 0x80;
const OPT_HDR_SIZE: usize = 96 + 16 * 8;
const HEADERS_SIZE: u32 = 0x400;
/// IMAGE_SUBSYSTEM_WINDOWS_CE_GUI (winnt.h).
const SUBSYSTEM_WINDOWS_CE_GUI: u16 = 9;

fn put16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
pub fn put_str(b: &mut [u8], o: usize, s: &str) {
    b[o..o + s.len()].copy_from_slice(s.as_bytes());
    b[o + s.len()] = 0;
}
/// IMAGE_RESOURCE_DIR_STRING_U
pub fn put_res_str(b: &mut [u8], o: usize, s: &str) {
    let u: Vec<u16> = s.encode_utf16().collect();
    put16(b, o, u.len() as u16);
    for (i, c) in u.iter().enumerate() {
        put16(b, o + 2 + 2 * i, *c);
    }
}

pub fn build(spec: &PeSpec) -> Vec<u8> {
    let mut f = vec![0u8; HEADERS_SIZE as usize];
    put16(&mut f, 0, IMAGE_DOS_SIGNATURE);
    put32(&mut f, 0x3C, E_LFANEW as u32);
    put32(&mut f, E_LFANEW, IMAGE_NT_SIGNATURE);
    let fh = E_LFANEW + 4;
    put16(&mut f, fh, spec.machine);
    put16(&mut f, fh + 2, spec.sections.len() as u16);
    put16(&mut f, fh + 16, OPT_HDR_SIZE as u16);
    put16(&mut f, fh + 18, spec.characteristics);
    let oh = fh + IMAGE_SIZEOF_FILE_HEADER;
    put16(&mut f, oh, IMAGE_NT_OPTIONAL_HDR32_MAGIC);
    put32(&mut f, oh + 16, spec.entry_rva);
    put32(&mut f, oh + 28, spec.image_base);
    put32(&mut f, oh + 32, SECT_ALIGN);
    put32(&mut f, oh + 36, FILE_ALIGN);
    put16(&mut f, oh + 40, 4);
    put16(&mut f, oh + 48, 5);
    put32(&mut f, oh + 56, spec.size_of_image);
    put32(&mut f, oh + 60, HEADERS_SIZE);
    put16(&mut f, oh + 68, SUBSYSTEM_WINDOWS_CE_GUI);
    put32(&mut f, oh + 72, 0x10_0000);
    put32(&mut f, oh + 92, IMAGE_NUMBEROF_DIRECTORY_ENTRIES as u32);
    for &(i, rva, size) in &spec.dirs {
        put32(&mut f, oh + 96 + i * 8, rva);
        put32(&mut f, oh + 100 + i * 8, size);
    }
    let mut sh = oh + OPT_HDR_SIZE;
    for s in &spec.sections {
        let raw_off = f.len() as u32;
        let raw_size = (s.data.len() as u32).div_ceil(FILE_ALIGN) * FILE_ALIGN;
        f[sh..sh + s.name.len()].copy_from_slice(s.name.as_bytes());
        put32(&mut f, sh + 8, s.data.len() as u32);
        put32(&mut f, sh + 12, s.rva);
        put32(&mut f, sh + 16, raw_size);
        put32(&mut f, sh + 20, raw_off);
        put32(&mut f, sh + 36, s.chars);
        sh += IMAGE_SIZEOF_SECTION_HEADER;
        f.extend_from_slice(&s.data);
        f.resize((raw_off + raw_size) as usize, 0);
    }
    f
}

pub const CODE: u32 = IMAGE_SCN_CNT_CODE | IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_MEM_READ;
pub const DATA: u32 = IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ | IMAGE_SCN_MEM_WRITE;
pub const RDATA: u32 = IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ;
/// IMAGE_FILE_EXECUTABLE_IMAGE | IMAGE_FILE_32BIT_MACHINE (winnt.h).
const EXEC_32: u16 = 0x0002 | 0x0100;

pub const TEST_BASE: u32 = 0x0010_0000;
/// Ordinal no export table knows.
pub const BOGUS_ORDINAL: u16 = 0xFFFE;
/// coredll ordinal of LoadLibraryW and commctrl ordinal of InitCommonControls.
pub const ORD_LOADLIBRARYW: u16 = 528;
pub const ORD_INITCOMMONCONTROLS: u16 = 1;

/// The test DLL: .text, .data (imports of coredll by ordinal and by name and of commctrl, a relocated pointer, an
/// export table with a forwarder), .rsrc (named and numbered resources), .reloc.
pub fn test_dll() -> Vec<u8> {
    let text: Vec<u8> = (0..0x200u32).map(|i| i as u8).collect();
    let mut d = vec![0u8; 0x700];
    put32(&mut d, 0x000, TEST_BASE + 0x1010);
    put32(&mut d, 0x004, TEST_BASE + 0x2000);
    put32(&mut d, 0x008, 0x1234_5678);
    // Import descriptors at 0x2100: coredll, commctrl, terminator.
    put32(&mut d, 0x100, 0x2200);
    put32(&mut d, 0x10C, 0x2420);
    put32(&mut d, 0x110, 0x2300);
    put32(&mut d, 0x114, 0x2240);
    put32(&mut d, 0x120, 0x2440);
    put32(&mut d, 0x124, 0x2340);
    let core_ilt = [IMAGE_ORDINAL_FLAG32 | ORD_LOADLIBRARYW as u32, 0x2400, IMAGE_ORDINAL_FLAG32 | BOGUS_ORDINAL as u32];
    for (i, v) in core_ilt.iter().enumerate() {
        put32(&mut d, 0x200 + 4 * i, *v);
        put32(&mut d, 0x300 + 4 * i, *v);
    }
    put32(&mut d, 0x240, IMAGE_ORDINAL_FLAG32 | ORD_INITCOMMONCONTROLS as u32);
    put32(&mut d, 0x340, IMAGE_ORDINAL_FLAG32 | ORD_INITCOMMONCONTROLS as u32);
    put_str(&mut d, 0x402, "Sleep");
    put_str(&mut d, 0x420, "COREDLL.dll");
    put_str(&mut d, 0x440, "commctrl.dll");
    // Export directory at 0x2500 (size 0x200).
    put32(&mut d, 0x50C, 0x2580);
    put32(&mut d, 0x510, 1);
    put32(&mut d, 0x514, 3);
    put32(&mut d, 0x518, 2);
    put32(&mut d, 0x51C, 0x2600);
    put32(&mut d, 0x520, 0x2620);
    put32(&mut d, 0x524, 0x2640);
    put_str(&mut d, 0x580, "test.dll");
    put32(&mut d, 0x600, 0x1001);
    put32(&mut d, 0x604, 0x1100);
    put32(&mut d, 0x608, 0x2660);
    put32(&mut d, 0x620, 0x2680);
    put32(&mut d, 0x624, 0x2690);
    put16(&mut d, 0x640, 0);
    put16(&mut d, 0x642, 2);
    put_str(&mut d, 0x660, "COREDLL.LoadLibraryW");
    put_str(&mut d, 0x680, "Alpha");
    put_str(&mut d, 0x690, "Beta");

    let mut r = vec![0u8; 0x220];
    let dir = |r: &mut Vec<u8>, o: usize, named: u16, ids: u16| {
        put16(r, o + 12, named);
        put16(r, o + 14, ids);
    };
    dir(&mut r, 0x00, 1, 1);
    put32(&mut r, 0x10, IMAGE_RESOURCE_NAME_IS_STRING | 0x100);
    put32(&mut r, 0x14, IMAGE_RESOURCE_DATA_IS_DIRECTORY | 0x30);
    put32(&mut r, 0x18, 10);
    put32(&mut r, 0x1C, IMAGE_RESOURCE_DATA_IS_DIRECTORY | 0x60);
    dir(&mut r, 0x30, 1, 0);
    put32(&mut r, 0x40, IMAGE_RESOURCE_NAME_IS_STRING | 0x110);
    put32(&mut r, 0x44, IMAGE_RESOURCE_DATA_IS_DIRECTORY | 0x90);
    dir(&mut r, 0x60, 0, 1);
    put32(&mut r, 0x70, 101);
    put32(&mut r, 0x74, IMAGE_RESOURCE_DATA_IS_DIRECTORY | 0xB0);
    dir(&mut r, 0x90, 0, 1);
    put32(&mut r, 0xA0, 0x412);
    put32(&mut r, 0xA4, 0xD0);
    dir(&mut r, 0xB0, 0, 1);
    put32(&mut r, 0xC0, 0x412);
    put32(&mut r, 0xC4, 0xE0);
    put32(&mut r, 0xD0, 0x3200);
    put32(&mut r, 0xD4, 3);
    put32(&mut r, 0xE0, 0x3210);
    put32(&mut r, 0xE4, 5);
    put_res_str(&mut r, 0x100, "CUSTOM");
    put_res_str(&mut r, 0x110, "Thing");
    put_str(&mut r, 0x200, "abc");
    put_str(&mut r, 0x210, "hello");

    let mut rel = vec![0u8; 0x10];
    put32(&mut rel, 0, 0x2000);
    put32(&mut rel, 4, 0x10);
    put16(&mut rel, 8, IMAGE_REL_BASED_HIGHLOW << 12);
    put16(&mut rel, 10, (IMAGE_REL_BASED_HIGHLOW << 12) | 0x004);
    put16(&mut rel, 12, (7 << 12) | 0x00C);
    put16(&mut rel, 14, IMAGE_REL_BASED_ABSOLUTE << 12);

    build(&PeSpec {
        machine: IMAGE_FILE_MACHINE_THUMB,
        characteristics: IMAGE_FILE_DLL | EXEC_32,
        image_base: TEST_BASE,
        entry_rva: 0x1001,
        size_of_image: 0x5000,
        sections: vec![
            Sec { name: ".text", rva: 0x1000, data: text, chars: CODE },
            Sec { name: ".data", rva: 0x2000, data: d, chars: DATA },
            Sec { name: ".rsrc", rva: 0x3000, data: r, chars: RDATA },
            Sec { name: ".reloc", rva: 0x4000, data: rel, chars: RDATA | IMAGE_SCN_MEM_DISCARDABLE },
        ],
        dirs: vec![
            (IMAGE_DIRECTORY_ENTRY_EXPORT, 0x2500, 0x200),
            (IMAGE_DIRECTORY_ENTRY_IMPORT, 0x2100, 3 * IMAGE_SIZEOF_IMPORT_DESCRIPTOR),
            (IMAGE_DIRECTORY_ENTRY_RESOURCE, 0x3000, 0x220),
            (IMAGE_DIRECTORY_ENTRY_BASERELOC, 0x4000, 0x10),
        ],
    })
}

/// An exe without relocations that wants 0x00010000, with one .text section and no imports.
pub fn test_exe() -> Vec<u8> {
    build(&PeSpec {
        machine: IMAGE_FILE_MACHINE_ARM,
        characteristics: IMAGE_FILE_RELOCS_STRIPPED | EXEC_32,
        image_base: IMAGE_MIN_ADDR,
        entry_rva: 0x1000,
        size_of_image: 0x2000,
        sections: vec![Sec { name: ".text", rva: 0x1000, data: vec![0xAA; 0x80], chars: CODE }],
        dirs: vec![],
    })
}
