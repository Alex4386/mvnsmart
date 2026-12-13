//! The process handle table: reference-counted objects, never-reused handle values, and the named-object namespace
//! (events, mutexes, semaphores and file mappings share one namespace, as in CE).

use super::KernelObject;
use super::constants::FIRST_HANDLE;
use std::any::Any;
use std::collections::{BTreeMap, HashMap};

struct Entry {
    obj: Box<dyn KernelObject>,
    refs: u32,
    name: Option<String>,
}

#[derive(Default)]
pub struct HandleTable {
    map: BTreeMap<u32, Entry>,
    next: u32,
    names: HashMap<String, u32>,
}

impl HandleTable {
    pub fn alloc(&mut self, obj: Box<dyn KernelObject>) -> u32 {
        if self.next == 0 {
            self.next = FIRST_HANDLE;
        }
        let h = self.next;
        // Step by 4; skip 0 and 0xFFFFFFFF if the counter ever wraps.
        self.next = self.next.wrapping_add(4);
        if self.next < FIRST_HANDLE {
            self.next = FIRST_HANDLE;
        }
        self.map.insert(h, Entry { obj, refs: 1, name: None });
        h
    }

    pub fn get(&self, h: u32) -> Option<&dyn KernelObject> {
        self.map.get(&h).map(|e| e.obj.as_ref())
    }

    pub fn get_mut(&mut self, h: u32) -> Option<&mut dyn KernelObject> {
        self.map.get_mut(&h).map(|e| e.obj.as_mut())
    }

    pub fn downcast<T: KernelObject>(&self, h: u32) -> Option<&T> {
        let o: &dyn Any = self.map.get(&h)?.obj.as_ref();
        o.downcast_ref::<T>()
    }

    pub fn downcast_mut<T: KernelObject>(&mut self, h: u32) -> Option<&mut T> {
        let o: &mut dyn Any = self.map.get_mut(&h)?.obj.as_mut();
        o.downcast_mut::<T>()
    }

    pub fn add_ref(&mut self, h: u32) -> bool {
        match self.map.get_mut(&h) {
            Some(e) => {
                e.refs += 1;
                true
            }
            None => false,
        }
    }

    /// Drops one reference. Returns Err(()) for an invalid handle, Ok(Some(obj)) when the last reference went away.
    #[allow(clippy::result_unit_err)]
    pub fn release(&mut self, h: u32) -> Result<Option<Box<dyn KernelObject>>, ()> {
        let e = self.map.get_mut(&h).ok_or(())?;
        e.refs -= 1;
        if e.refs > 0 {
            return Ok(None);
        }
        let e = self.map.remove(&h).expect("present");
        if let Some(n) = e.name {
            self.names.remove(&n);
        }
        Ok(Some(e.obj))
    }

    /// Named object lookup (names are case-sensitive in CE's object store; we compare as given).
    pub fn by_name(&self, name: &str) -> Option<u32> {
        self.names.get(name).copied()
    }

    pub fn set_name(&mut self, h: u32, name: &str) {
        if let Some(e) = self.map.get_mut(&h) {
            e.name = Some(name.to_string());
            self.names.insert(name.to_string(), h);
        }
    }

    pub fn handles(&self) -> Vec<u32> {
        self.map.keys().copied().collect()
    }
}
