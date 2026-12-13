//! Export and import directory parsing (pure, over a built image).

use super::ProcName;
use super::constants::*;
use super::pe::{DataDir, cstr, rd16, rd32};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportTarget {
    /// RVA of the exported code or data (bit 0 kept: Thumb entry points have it set).
    Rva(u32),
    /// "DLL.Name" or "DLL.#ordinal".
    Forward(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exports {
    pub dll_name: String,
    pub ordinal_base: u32,
    /// Indexed by ordinal - ordinal_base; None for unused slots.
    pub funcs: Vec<Option<ExportTarget>>,
    /// (name, index into funcs), sorted by name.
    pub names: Vec<(String, u16)>,
}

impl Exports {
    pub fn lookup(&self, p: ProcName) -> Option<&ExportTarget> {
        let idx = match p {
            ProcName::Name(n) => self.names.binary_search_by(|(k, _)| k.as_str().cmp(n)).ok().map(|i| self.names[i].1 as usize)?,
            ProcName::Ordinal(o) => (o as u32).checked_sub(self.ordinal_base)? as usize,
        };
        self.funcs.get(idx)?.as_ref()
    }
}

/// Parses the export directory. A missing or malformed directory yields no exports.
pub fn parse_exports(img: &[u8], dir: DataDir) -> Exports {
    let mut ex = Exports::default();
    if dir.rva == 0 || dir.size == 0 {
        return ex;
    }
    let d = dir.rva as usize;
    let Some(name_rva) = rd32(img, d + 12) else { return ex };
    ex.dll_name = cstr(img, name_rva as usize).unwrap_or_default();
    ex.ordinal_base = rd32(img, d + 16).unwrap_or(0);
    let nfuncs = rd32(img, d + 20).unwrap_or(0).min(0x10000);
    let nnames = rd32(img, d + 24).unwrap_or(0).min(0x10000);
    let (afuncs, anames, aords) =
        (rd32(img, d + 28).unwrap_or(0) as usize, rd32(img, d + 32).unwrap_or(0) as usize, rd32(img, d + 36).unwrap_or(0) as usize);
    let in_dir = |rva: u32| rva >= dir.rva && rva < dir.rva.saturating_add(dir.size);
    for i in 0..nfuncs as usize {
        let t = match rd32(img, afuncs + 4 * i) {
            None | Some(0) => None,
            Some(r) if in_dir(r) => cstr(img, r as usize).map(ExportTarget::Forward),
            Some(r) => Some(ExportTarget::Rva(r)),
        };
        ex.funcs.push(t);
    }
    for i in 0..nnames as usize {
        let (Some(nr), Some(ord)) = (rd32(img, anames + 4 * i), rd16(img, aords + 2 * i)) else { break };
        if let Some(n) = cstr(img, nr as usize) {
            ex.names.push((n, ord));
        }
    }
    ex.names.sort();
    ex
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportRef {
    Name(String),
    Ordinal(u16),
}

impl ImportRef {
    pub fn as_proc(&self) -> ProcName<'_> {
        match self {
            ImportRef::Name(n) => ProcName::Name(n),
            ImportRef::Ordinal(o) => ProcName::Ordinal(*o),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportEntry {
    /// RVA of the IAT slot to patch.
    pub iat_rva: u32,
    pub what: ImportRef,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportDll {
    /// As written in the image (case preserved).
    pub dll: String,
    pub entries: Vec<ImportEntry>,
}

/// Parses the import descriptors. The lookup table is OriginalFirstThunk, or FirstThunk when that is 0.
pub fn parse_imports(img: &[u8], dir: DataDir) -> Result<Vec<ImportDll>, String> {
    let mut out = Vec::new();
    if dir.rva == 0 || dir.size == 0 {
        return Ok(out);
    }
    let mut d = dir.rva as usize;
    loop {
        let w = |o: usize| rd32(img, d + o).ok_or_else(|| format!("import descriptor at 0x{d:X} outside the image"));
        let (oft, name, ft) = (w(0)?, w(12)?, w(16)?);
        if oft == 0 && name == 0 && ft == 0 {
            break;
        }
        let dll = cstr(img, name as usize).ok_or_else(|| format!("import dll name at 0x{name:X} outside the image"))?;
        let lookup = if oft != 0 { oft } else { ft } as usize;
        let mut entries = Vec::new();
        for i in 0.. {
            let v = rd32(img, lookup + 4 * i).ok_or_else(|| format!("import table of {dll} runs outside the image"))?;
            if v == 0 {
                break;
            }
            let what = if v & IMAGE_ORDINAL_FLAG32 != 0 {
                ImportRef::Ordinal(v as u16)
            } else {
                // IMAGE_IMPORT_BY_NAME: u16 hint, then the name.
                ImportRef::Name(cstr(img, v as usize + 2).ok_or_else(|| format!("import name at 0x{v:X} outside the image"))?)
            };
            entries.push(ImportEntry { iat_rva: ft.wrapping_add(4 * i as u32), what });
        }
        out.push(ImportDll { dll, entries });
        d += IMAGE_SIZEOF_IMPORT_DESCRIPTOR as usize;
    }
    Ok(out)
}

/// Splits a forwarder "DLL.Name" / "DLL.#12" into (dll file name with ".dll", proc).
pub fn split_forwarder(s: &str) -> Option<(String, ImportRef)> {
    let (dll, proc_) = s.rsplit_once('.')?;
    let dll = if dll.contains('.') { dll.to_ascii_lowercase() } else { format!("{}.dll", dll.to_ascii_lowercase()) };
    let what = match proc_.strip_prefix('#') {
        Some(n) => ImportRef::Ordinal(n.parse().ok()?),
        None => ImportRef::Name(proc_.to_string()),
    };
    Some((dll, what))
}
