//! The registry: an in-memory tree under the four predefined roots, with open-key handles. Errors are Win32
//! error codes (the Reg* APIs return them directly). Persistence lives in reg_store.rs.

use super::constants::*;
use super::path::eq_ci;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegValue {
    pub name: String,
    pub ty: u32,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegKey {
    pub name: String,
    /// Keyed by lower-case name; enumeration order is alphabetical.
    pub subkeys: BTreeMap<String, RegKey>,
    /// In creation order.
    pub values: Vec<RegValue>,
}

impl RegKey {
    pub fn named(name: &str) -> RegKey {
        RegKey { name: name.to_string(), ..Default::default() }
    }
    pub fn value(&self, name: &str) -> Option<&RegValue> {
        self.values.iter().find(|v| eq_ci(&v.name, name))
    }
}

/// An open key: a root index and the path below it.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyRef {
    pub root: usize,
    pub path: Vec<String>,
}

/// RegQueryInfoKeyW results.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KeyInfo {
    pub subkeys: u32,
    pub max_subkey_len: u32,
    pub values: u32,
    pub max_value_name_len: u32,
    pub max_value_len: u32,
}

pub const ROOT_NAMES: [(&str, &str); 4] = [
    ("HKEY_CLASSES_ROOT", "HKCR"),
    ("HKEY_CURRENT_USER", "HKCU"),
    ("HKEY_LOCAL_MACHINE", "HKLM"),
    ("HKEY_USERS", "HKU"),
];

pub struct Registry {
    pub roots: [RegKey; 4],
    handles: HashMap<u32, KeyRef>,
    /// Open handles whose key was deleted. They stay invalid (ERROR_KEY_DELETED) even if a key with the same path
    /// is created again, as on Windows, until RegCloseKey.
    dead: HashSet<u32>,
    next_handle: u32,
    /// Changed since the last persist.
    pub dirty: bool,
    pub last_flush_ms: f64,
}

impl Default for Registry {
    fn default() -> Self {
        Registry {
            roots: ROOT_NAMES.map(|(n, _)| RegKey::named(n)),
            handles: HashMap::new(),
            dead: HashSet::new(),
            next_handle: REG_HANDLE_BASE,
            dirty: false,
            last_flush_ms: f64::NEG_INFINITY,
        }
    }
}

fn split_sub(sub: &str) -> Vec<String> {
    sub.split('\\').filter(|s| !s.is_empty()).map(str::to_string).collect()
}

impl Registry {
    pub fn resolve_handle(&self, hkey: u32) -> Result<KeyRef, u32> {
        if (HKEY_CLASSES_ROOT..=HKEY_USERS).contains(&hkey) {
            return Ok(KeyRef { root: (hkey - HKEY_CLASSES_ROOT) as usize, path: Vec::new() });
        }
        self.handles.get(&hkey).cloned().ok_or(ERROR_INVALID_HANDLE)
    }

    pub fn key(&self, r: &KeyRef) -> Option<&RegKey> {
        let mut k = self.roots.get(r.root)?;
        for c in &r.path {
            k = k.subkeys.get(&c.to_lowercase())?;
        }
        Some(k)
    }

    pub fn key_mut(&mut self, r: &KeyRef) -> Option<&mut RegKey> {
        let mut k = self.roots.get_mut(r.root)?;
        for c in &r.path {
            k = k.subkeys.get_mut(&c.to_lowercase())?;
        }
        Some(k)
    }

    /// The live key behind a handle (ERROR_KEY_DELETED if it was deleted while open).
    fn base(&self, hkey: u32) -> Result<KeyRef, u32> {
        let r = self.resolve_handle(hkey)?;
        if self.dead.contains(&hkey) || self.key(&r).is_none() {
            return Err(ERROR_KEY_DELETED);
        }
        Ok(r)
    }

    fn alloc_handle(&mut self, r: KeyRef) -> u32 {
        let h = self.next_handle;
        self.next_handle = self.next_handle.wrapping_add(4);
        if self.next_handle >= HKEY_CLASSES_ROOT || self.next_handle < REG_HANDLE_BASE {
            self.next_handle = REG_HANDLE_BASE;
        }
        self.handles.insert(h, r);
        self.dead.remove(&h);
        h
    }

    pub fn open(&mut self, hkey: u32, sub: &str) -> Result<u32, u32> {
        let mut r = self.base(hkey)?;
        r.path.extend(split_sub(sub));
        if self.key(&r).is_none() {
            return Err(ERROR_FILE_NOT_FOUND);
        }
        Ok(self.alloc_handle(r))
    }

    /// Returns (handle, REG_CREATED_NEW_KEY | REG_OPENED_EXISTING_KEY). Creates missing intermediate keys.
    pub fn create(&mut self, hkey: u32, sub: &str) -> Result<(u32, u32), u32> {
        let mut r = self.base(hkey)?;
        let comps = split_sub(sub);
        if comps.iter().any(|c| c.chars().count() > MAX_KEY_NAME) {
            return Err(ERROR_INVALID_PARAMETER);
        }
        r.path.extend(comps);
        let existed = self.key(&r).is_some();
        if !existed {
            let mut k = &mut self.roots[r.root];
            for c in &r.path {
                k = k.subkeys.entry(c.to_lowercase()).or_insert_with(|| RegKey::named(c));
            }
            self.dirty = true;
        }
        let disp = if existed { REG_OPENED_EXISTING_KEY } else { REG_CREATED_NEW_KEY };
        Ok((self.alloc_handle(r), disp))
    }

    pub fn close(&mut self, hkey: u32) -> Result<(), u32> {
        if (HKEY_CLASSES_ROOT..=HKEY_USERS).contains(&hkey) {
            return Ok(());
        }
        self.dead.remove(&hkey);
        self.handles.remove(&hkey).map(|_| ()).ok_or(ERROR_INVALID_HANDLE)
    }

    pub fn query(&self, hkey: u32, name: &str) -> Result<&RegValue, u32> {
        let r = self.base(hkey)?;
        self.key(&r).unwrap().value(name).ok_or(ERROR_FILE_NOT_FOUND)
    }

    pub fn set(&mut self, hkey: u32, name: &str, ty: u32, data: &[u8]) -> Result<(), u32> {
        let r = self.base(hkey)?;
        let k = self.key_mut(&r).unwrap();
        match k.values.iter_mut().find(|v| eq_ci(&v.name, name)) {
            Some(v) => {
                v.ty = ty;
                v.data = data.to_vec();
            }
            None => k.values.push(RegValue { name: name.to_string(), ty, data: data.to_vec() }),
        }
        self.dirty = true;
        Ok(())
    }

    /// Deletes a subkey and everything below it (CE's RegDeleteKey is recursive). An empty `sub` deletes `hkey`.
    pub fn delete_key(&mut self, hkey: u32, sub: &str) -> Result<(), u32> {
        let mut r = self.base(hkey)?;
        r.path.extend(split_sub(sub));
        let Some(last) = r.path.pop() else { return Err(ERROR_ACCESS_DENIED) };
        let parent = self.key_mut(&r).ok_or(ERROR_FILE_NOT_FOUND)?;
        parent.subkeys.remove(&last.to_lowercase()).ok_or(ERROR_FILE_NOT_FOUND)?;
        r.path.push(last);
        // Every open handle on the deleted key or below it is now stale.
        let doomed: Vec<u32> = self
            .handles
            .iter()
            .filter(|(_, k)| k.root == r.root && super::path::has_prefix(&k.path, &r.path))
            .map(|(&h, _)| h)
            .collect();
        self.dead.extend(doomed);
        self.dirty = true;
        Ok(())
    }

    pub fn delete_value(&mut self, hkey: u32, name: &str) -> Result<(), u32> {
        let r = self.base(hkey)?;
        let k = self.key_mut(&r).unwrap();
        let before = k.values.len();
        k.values.retain(|v| !eq_ci(&v.name, name));
        if k.values.len() == before {
            return Err(ERROR_FILE_NOT_FOUND);
        }
        self.dirty = true;
        Ok(())
    }

    pub fn enum_key(&self, hkey: u32, index: u32) -> Result<&str, u32> {
        let r = self.base(hkey)?;
        let k = self.key(&r).unwrap();
        k.subkeys.values().nth(index as usize).map(|s| s.name.as_str()).ok_or(ERROR_NO_MORE_ITEMS)
    }

    pub fn enum_value(&self, hkey: u32, index: u32) -> Result<&RegValue, u32> {
        let r = self.base(hkey)?;
        self.key(&r).unwrap().values.get(index as usize).ok_or(ERROR_NO_MORE_ITEMS)
    }

    pub fn info(&self, hkey: u32) -> Result<KeyInfo, u32> {
        let r = self.base(hkey)?;
        let k = self.key(&r).unwrap();
        Ok(KeyInfo {
            subkeys: k.subkeys.len() as u32,
            max_subkey_len: k.subkeys.values().map(|s| s.name.encode_utf16().count() as u32).max().unwrap_or(0),
            values: k.values.len() as u32,
            max_value_name_len: k.values.iter().map(|v| v.name.encode_utf16().count() as u32).max().unwrap_or(0),
            max_value_len: k.values.iter().map(|v| v.data.len() as u32).max().unwrap_or(0),
        })
    }

    /// Parses "HKEY_LOCAL_MACHINE\\SOFTWARE\\X" (or "HKLM\\...") into a KeyRef.
    pub fn parse_path(full: &str) -> Option<KeyRef> {
        let mut comps = split_sub(&full.replace('/', "\\"));
        if comps.is_empty() {
            return None;
        }
        let root_name = comps.remove(0);
        let root = ROOT_NAMES.iter().position(|(l, s)| eq_ci(l, &root_name) || eq_ci(s, &root_name))?;
        Some(KeyRef { root, path: comps })
    }

    /// Path-based read (fs::registry_get).
    pub fn get_path(&self, full: &str, name: &str) -> Option<(u32, Vec<u8>)> {
        let r = Self::parse_path(full)?;
        self.key(&r)?.value(name).map(|v| (v.ty, v.data.clone()))
    }

    /// Path-based write (fs::registry_set), creating keys as needed.
    pub fn set_path(&mut self, full: &str, name: &str, ty: u32, data: &[u8]) -> bool {
        let Some(r) = Self::parse_path(full) else { return false };
        let root = HKEY_CLASSES_ROOT + r.root as u32;
        let Ok((h, _)) = self.create(root, &r.path.join("\\")) else { return false };
        let ok = self.set(h, name, ty, data).is_ok();
        let _ = self.close(h);
        ok
    }
}
