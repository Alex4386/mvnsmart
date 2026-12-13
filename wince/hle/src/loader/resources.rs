//! Resource directory walking (type -> name -> first language), over any byte source addressed by RVA.

use super::ResId;
use super::constants::*;

/// Reads little-endian words of an image by RVA.
pub trait ResSource {
    fn r16(&mut self, rva: u32) -> Option<u16>;
    fn r32(&mut self, rva: u32) -> Option<u32>;
}

/// A built image in host memory.
pub struct SliceSource<'a>(pub &'a [u8]);

impl ResSource for SliceSource<'_> {
    fn r16(&mut self, rva: u32) -> Option<u16> {
        super::pe::rd16(self.0, rva as usize)
    }
    fn r32(&mut self, rva: u32) -> Option<u32> {
        super::pe::rd32(self.0, rva as usize)
    }
}

/// Why a lookup failed (selects the Win32 error code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResError {
    NoResources,
    TypeNotFound,
    NameNotFound,
}

impl ResError {
    pub fn code(self) -> u32 {
        match self {
            ResError::NoResources => ERROR_RESOURCE_DATA_NOT_FOUND,
            ResError::TypeNotFound => ERROR_RESOURCE_TYPE_NOT_FOUND,
            ResError::NameNotFound => ERROR_RESOURCE_NAME_NOT_FOUND,
        }
    }
}

/// An IMAGE_RESOURCE_DATA_ENTRY: where it is and what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResEntry {
    /// RVA of the IMAGE_RESOURCE_DATA_ENTRY itself (our HRSRC is base + this).
    pub entry_rva: u32,
    /// RVA of the data.
    pub data_rva: u32,
    pub size: u32,
}

/// Reads an IMAGE_RESOURCE_DIR_STRING_U at `rva`.
fn dir_string(src: &mut dyn ResSource, rva: u32) -> Option<String> {
    let len = src.r16(rva)? as u32;
    let mut units = Vec::with_capacity(len as usize);
    for i in 0..len {
        units.push(src.r16(rva + 2 + 2 * i)?);
    }
    Some(String::from_utf16_lossy(&units))
}

fn eq_ignore_case(a: &str, b: &str) -> bool {
    a.chars().flat_map(char::to_lowercase).eq(b.chars().flat_map(char::to_lowercase))
}

/// Finds the entry matching `id` in the directory at `dir_rva` (root-relative offsets are resolved against
/// `root`). Returns the entry's OffsetToData field.
fn find_in_dir(src: &mut dyn ResSource, root: u32, dir_rva: u32, id: Option<&ResId>) -> Option<u32> {
    let named = src.r16(dir_rva + 12)? as u32;
    let ids = src.r16(dir_rva + 14)? as u32;
    let first = dir_rva + IMAGE_SIZEOF_RESOURCE_DIRECTORY;
    for i in 0..named + ids {
        let e = first + i * IMAGE_SIZEOF_RESOURCE_DIRECTORY_ENTRY;
        let name = src.r32(e)?;
        let data = src.r32(e + 4)?;
        let hit = match id {
            None => true,
            Some(ResId::Id(n)) => name & IMAGE_RESOURCE_NAME_IS_STRING == 0 && name == *n as u32,
            Some(ResId::Name(s)) => {
                name & IMAGE_RESOURCE_NAME_IS_STRING != 0
                    && dir_string(src, root + (name & !IMAGE_RESOURCE_NAME_IS_STRING)).is_some_and(|n| eq_ignore_case(&n, s))
            }
        };
        if hit {
            return Some(data);
        }
    }
    None
}

/// Walks type -> name -> first language of the resource tree rooted at `root_rva`.
pub fn find(src: &mut dyn ResSource, root_rva: u32, ty: &ResId, name: &ResId) -> Result<ResEntry, ResError> {
    if root_rva == 0 {
        return Err(ResError::NoResources);
    }
    let sub = |d: u32| (d & IMAGE_RESOURCE_DATA_IS_DIRECTORY != 0).then(|| root_rva + (d & !IMAGE_RESOURCE_DATA_IS_DIRECTORY));
    let t = find_in_dir(src, root_rva, root_rva, Some(ty)).and_then(sub).ok_or(ResError::TypeNotFound)?;
    let n = find_in_dir(src, root_rva, t, Some(name)).ok_or(ResError::NameNotFound)?;
    // A name entry normally points at a language directory; tolerate a direct data entry.
    let leaf = match sub(n) {
        Some(langs) => find_in_dir(src, root_rva, langs, None).ok_or(ResError::NameNotFound)?,
        None => n,
    };
    if leaf & IMAGE_RESOURCE_DATA_IS_DIRECTORY != 0 {
        return Err(ResError::NameNotFound);
    }
    let entry_rva = root_rva + leaf;
    let data_rva = src.r32(entry_rva).ok_or(ResError::NameNotFound)?;
    let size = src.r32(entry_rva + 4).ok_or(ResError::NameNotFound)?;
    Ok(ResEntry { entry_rva, data_rva, size })
}

/// Interprets a resource name string the way FindResourceW does: "#123" is the id 123.
pub fn parse_res_name(s: &str) -> ResId {
    if let Some(n) = s.strip_prefix('#').and_then(|d| d.parse::<u16>().ok()) {
        return ResId::Id(n);
    }
    ResId::Name(s.to_string())
}
