//! PE32 parsing, image building (sections laid out at their RVAs), base relocations and page protections.
//! Everything here is pure: it works on byte slices and never touches the emulator.

use super::constants::*;
use wince_core::abi::{PAGE_SIZE, PTE_EXEC, PTE_PRESENT, PTE_WRITE};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DataDir {
    pub rva: u32,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub va: u32,
    pub vsize: u32,
    pub raw_off: u32,
    pub raw_size: u32,
    pub chars: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeFile {
    pub machine: u16,
    pub characteristics: u16,
    pub image_base: u32,
    pub size_of_image: u32,
    pub size_of_headers: u32,
    pub entry_rva: u32,
    pub section_alignment: u32,
    pub file_alignment: u32,
    pub stack_reserve: u32,
    pub sections: Vec<Section>,
    pub dirs: [DataDir; IMAGE_NUMBEROF_DIRECTORY_ENTRIES],
}

impl PeFile {
    pub fn is_dll(&self) -> bool {
        self.characteristics & IMAGE_FILE_DLL != 0
    }
    pub fn dir(&self, i: usize) -> DataDir {
        self.dirs[i]
    }
    /// True if the image can be loaded at a base other than its preferred one.
    pub fn relocatable(&self) -> bool {
        self.characteristics & IMAGE_FILE_RELOCS_STRIPPED == 0 && self.dirs[IMAGE_DIRECTORY_ENTRY_BASERELOC].size != 0
    }
    /// SizeOfImage rounded up to whole pages.
    pub fn mapped_size(&self) -> u32 {
        align_up(self.size_of_image, PAGE_SIZE)
    }
}

pub fn align_up(v: u32, a: u32) -> u32 {
    if a <= 1 { v } else { v.div_ceil(a).wrapping_mul(a) }
}

pub fn rd16(b: &[u8], off: usize) -> Option<u16> {
    b.get(off..off.checked_add(2)?).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

pub fn rd32(b: &[u8], off: usize) -> Option<u32> {
    b.get(off..off.checked_add(4)?).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn wr32(b: &mut [u8], off: usize, v: u32) -> bool {
    match off.checked_add(4).and_then(|e| b.get_mut(off..e)) {
        Some(s) => {
            s.copy_from_slice(&v.to_le_bytes());
            true
        }
        None => false,
    }
}

fn wr16(b: &mut [u8], off: usize, v: u16) -> bool {
    match off.checked_add(2).and_then(|e| b.get_mut(off..e)) {
        Some(s) => {
            s.copy_from_slice(&v.to_le_bytes());
            true
        }
        None => false,
    }
}

/// NUL-terminated byte string at `off` (Latin-1; export and import names are ASCII).
pub fn cstr(b: &[u8], off: usize) -> Option<String> {
    let rest = b.get(off..)?;
    let end = rest.iter().position(|&c| c == 0)?;
    Some(rest[..end].iter().map(|&c| c as char).collect())
}

/// Parses the DOS, NT, optional and section headers of a PE32 image for an ARM CE machine.
pub fn parse(b: &[u8]) -> Result<PeFile, String> {
    if rd16(b, 0) != Some(IMAGE_DOS_SIGNATURE) {
        return Err("not an MZ executable".into());
    }
    let pe = rd32(b, 0x3C).ok_or("truncated DOS header")? as usize;
    if rd32(b, pe) != Some(IMAGE_NT_SIGNATURE) {
        return Err("missing PE signature".into());
    }
    let fh = pe + 4;
    let machine = rd16(b, fh).ok_or("truncated file header")?;
    if !matches!(machine, IMAGE_FILE_MACHINE_ARM | IMAGE_FILE_MACHINE_THUMB | IMAGE_FILE_MACHINE_ARMNT) {
        return Err(format!("unsupported machine type 0x{machine:04X} (need ARM/Thumb)"));
    }
    let nsec = rd16(b, fh + 2).ok_or("truncated file header")? as usize;
    let opt_size = rd16(b, fh + 16).ok_or("truncated file header")? as usize;
    let characteristics = rd16(b, fh + 18).ok_or("truncated file header")?;
    let oh = fh + IMAGE_SIZEOF_FILE_HEADER;
    let magic = rd16(b, oh).ok_or("truncated optional header")?;
    if magic != IMAGE_NT_OPTIONAL_HDR32_MAGIC {
        return Err(format!("unsupported optional header magic 0x{magic:X} (need PE32)"));
    }
    let f = |o: usize| rd32(b, oh + o).ok_or_else(|| "truncated optional header".to_string());
    let entry_rva = f(16)?;
    let image_base = f(28)?;
    let section_alignment = f(32)?;
    let file_alignment = f(36)?;
    let size_of_image = f(56)?;
    let size_of_headers = f(60)?;
    let stack_reserve = f(72)?;
    let ndirs = (f(92)? as usize).min(IMAGE_NUMBEROF_DIRECTORY_ENTRIES);
    let mut dirs = [DataDir::default(); IMAGE_NUMBEROF_DIRECTORY_ENTRIES];
    for (i, d) in dirs.iter_mut().enumerate().take(ndirs) {
        if 96 + i * 8 + 8 > opt_size {
            break;
        }
        *d = DataDir { rva: f(96 + i * 8)?, size: f(100 + i * 8)? };
    }
    if size_of_image == 0 || size_of_image > 0x1000_0000 {
        return Err(format!("bad SizeOfImage 0x{size_of_image:X}"));
    }
    let mut sections = Vec::with_capacity(nsec);
    let sh = oh + opt_size;
    for i in 0..nsec {
        let s = sh + i * IMAGE_SIZEOF_SECTION_HEADER;
        let raw = b.get(s..s + IMAGE_SIZEOF_SECTION_HEADER).ok_or("truncated section table")?;
        let name: String = raw[..8].iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
        let w = |o: usize| u32::from_le_bytes([raw[o], raw[o + 1], raw[o + 2], raw[o + 3]]);
        sections.push(Section { name, vsize: w(8), va: w(12), raw_size: w(16), raw_off: w(20), chars: w(36) });
    }
    Ok(PeFile {
        machine,
        characteristics,
        image_base,
        size_of_image,
        size_of_headers,
        entry_rva,
        section_alignment,
        file_alignment,
        stack_reserve,
        sections,
        dirs,
    })
}

/// Lays the file out as it appears in memory: headers at 0, each section at its RVA, the rest zero.
pub fn build_image(b: &[u8], pe: &PeFile) -> Result<Vec<u8>, String> {
    let size = pe.mapped_size() as usize;
    let mut img = vec![0u8; size];
    let hdr = (pe.size_of_headers as usize).min(b.len()).min(size);
    img[..hdr].copy_from_slice(&b[..hdr]);
    for s in &pe.sections {
        let virt = if s.vsize == 0 { s.raw_size } else { s.vsize };
        let va = s.va as usize;
        if va.checked_add(virt as usize).is_none_or(|e| e > size) {
            return Err(format!("section {} [0x{:X}+0x{:X}] lies outside the image", s.name, s.va, virt));
        }
        if s.raw_size == 0 || s.raw_off == 0 {
            continue;
        }
        let n = (s.raw_size.min(align_up(virt, pe.section_alignment.max(1))) as usize).min(size - va);
        let start = s.raw_off as usize;
        let avail = b.len().saturating_sub(start).min(n);
        img[va..va + avail].copy_from_slice(&b[start..start + avail]);
    }
    Ok(img)
}

/// Result of applying base relocations.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RelocStats {
    pub applied: u32,
    /// (type, rva) of entries we do not know how to apply.
    pub unsupported: Vec<(u16, u32)>,
}

/// Applies the base relocation table for a move from the preferred base to `new_base`.
pub fn apply_relocations(img: &mut [u8], pe: &PeFile, new_base: u32) -> Result<RelocStats, String> {
    let delta = new_base.wrapping_sub(pe.image_base);
    let mut st = RelocStats::default();
    if delta == 0 {
        return Ok(st);
    }
    if !pe.relocatable() {
        return Err(format!("image has no relocations and cannot move from 0x{:08X} to 0x{new_base:08X}", pe.image_base));
    }
    let dir = pe.dir(IMAGE_DIRECTORY_ENTRY_BASERELOC);
    let hdr = IMAGE_SIZEOF_BASE_RELOCATION as u64;
    // u64 offsets: a malformed SizeOfBlock must not wrap around (usize is 32-bit on wasm32) and loop forever.
    let mut off = dir.rva as u64;
    let end = dir.rva as u64 + dir.size as u64;
    while off + hdr <= end {
        let o = off as usize;
        let page = rd32(img, o).ok_or("relocation block outside the image")?;
        let block = rd32(img, o + 4).ok_or("relocation block outside the image")? as u64;
        if block < hdr {
            break;
        }
        let block_end = (off + block).min(end) as usize;
        let mut e = o + hdr as usize;
        while e + 2 <= block_end {
            let v = rd16(img, e).ok_or("relocation entry outside the image")?;
            let (ty, rva) = (v >> 12, page.wrapping_add((v & 0xFFF) as u32));
            let at = rva as usize;
            let ok = match ty {
                IMAGE_REL_BASED_ABSOLUTE => true,
                IMAGE_REL_BASED_HIGHLOW => rd32(img, at).is_some_and(|w| wr32(img, at, w.wrapping_add(delta))),
                IMAGE_REL_BASED_HIGH => rd16(img, at).is_some_and(|h| {
                    let v = ((h as u32) << 16).wrapping_add(delta);
                    wr16(img, at, (v >> 16) as u16)
                }),
                IMAGE_REL_BASED_LOW => rd16(img, at).is_some_and(|l| wr16(img, at, (l as u32).wrapping_add(delta) as u16)),
                IMAGE_REL_BASED_HIGHADJ => {
                    // Occupies two slots: the next one holds the signed low half of the 32-bit value. The high
                    // half is rounded (+0x8000) so that high:low still adds up after the move (PE/COFF spec).
                    e += 2;
                    if e + 2 > block_end {
                        return Err(format!("HIGHADJ relocation at rva 0x{rva:X} lacks its second slot"));
                    }
                    let lo = rd16(img, e).ok_or("relocation entry outside the image")? as i16 as i32 as u32;
                    rd16(img, at).is_some_and(|h| {
                        let v = ((h as u32) << 16).wrapping_add(lo).wrapping_add(delta).wrapping_add(0x8000);
                        wr16(img, at, (v >> 16) as u16)
                    })
                }
                _ => {
                    st.unsupported.push((ty, rva));
                    true
                }
            };
            if !ok {
                return Err(format!("relocation at rva 0x{rva:X} lies outside the image"));
            }
            if matches!(ty, IMAGE_REL_BASED_HIGH | IMAGE_REL_BASED_LOW | IMAGE_REL_BASED_HIGHLOW | IMAGE_REL_BASED_HIGHADJ) {
                st.applied += 1;
            }
            e += 2;
        }
        off += block;
    }
    Ok(st)
}

/// PTE flags for every page of the mapped image: headers and gaps read-only, code PRESENT|EXEC without WRITE,
/// writable sections PRESENT|WRITE. Pages shared by several sections get the union.
pub fn page_protections(pe: &PeFile) -> Vec<u32> {
    let pages = (pe.mapped_size() / PAGE_SIZE) as usize;
    let mut prot = vec![PTE_PRESENT; pages];
    for s in &pe.sections {
        let virt = if s.vsize == 0 { s.raw_size } else { s.vsize };
        if virt == 0 {
            continue;
        }
        let mut f = PTE_PRESENT;
        if s.chars & IMAGE_SCN_MEM_WRITE != 0 {
            f |= PTE_WRITE;
        }
        if s.chars & (IMAGE_SCN_MEM_EXECUTE | IMAGE_SCN_CNT_CODE) != 0 {
            f |= PTE_EXEC;
        }
        let first = (s.va / PAGE_SIZE) as usize;
        let last = (align_up(s.va.saturating_add(virt), PAGE_SIZE) / PAGE_SIZE) as usize;
        for p in prot.iter_mut().take(last.min(pages)).skip(first) {
            *p |= f;
        }
    }
    prot
}
