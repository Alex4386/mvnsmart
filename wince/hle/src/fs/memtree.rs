//! The writable in-memory object store that backs every path not under a host mount.

use super::path::eq_ci;

pub const ROOT: usize = 0;

pub struct MemNode {
    pub name: String,
    pub is_dir: bool,
    /// Settable FILE_ATTRIBUTE_* bits (directory/archive are derived).
    pub attrs: u32,
    pub data: Vec<u8>,
    pub children: Vec<usize>,
    pub parent: usize,
    pub ctime_ms: f64,
    pub mtime_ms: f64,
    pub atime_ms: f64,
    /// Open VfsFile tokens on this node.
    pub open: u32,
    /// False once deleted; the slot is freed when the last open token closes.
    pub linked: bool,
}

pub struct MemTree {
    nodes: Vec<Option<MemNode>>,
    free: Vec<usize>,
}

impl Default for MemTree {
    fn default() -> Self {
        let root = MemNode {
            name: String::new(),
            is_dir: true,
            attrs: 0,
            data: Vec::new(),
            children: Vec::new(),
            parent: ROOT,
            ctime_ms: 0.0,
            mtime_ms: 0.0,
            atime_ms: 0.0,
            open: 0,
            linked: true,
        };
        MemTree { nodes: vec![Some(root)], free: Vec::new() }
    }
}

impl MemTree {
    pub fn get(&self, id: usize) -> Option<&MemNode> {
        self.nodes.get(id).and_then(|n| n.as_ref())
    }

    pub fn get_mut(&mut self, id: usize) -> Option<&mut MemNode> {
        self.nodes.get_mut(id).and_then(|n| n.as_mut())
    }

    pub fn child(&self, dir: usize, name: &str) -> Option<usize> {
        let d = self.get(dir)?;
        d.children.iter().copied().find(|&c| self.get(c).is_some_and(|n| eq_ci(&n.name, name)))
    }

    pub fn lookup(&self, comps: &[String]) -> Option<usize> {
        let mut cur = ROOT;
        for c in comps {
            if !self.get(cur)?.is_dir {
                return None;
            }
            cur = self.child(cur, c)?;
        }
        Some(cur)
    }

    pub fn create(&mut self, parent: usize, name: &str, is_dir: bool, now_ms: f64) -> usize {
        let node = MemNode {
            name: name.to_string(),
            is_dir,
            attrs: 0,
            data: Vec::new(),
            children: Vec::new(),
            parent,
            ctime_ms: now_ms,
            mtime_ms: now_ms,
            atime_ms: now_ms,
            open: 0,
            linked: true,
        };
        let id = match self.free.pop() {
            Some(id) => {
                self.nodes[id] = Some(node);
                id
            }
            None => {
                self.nodes.push(Some(node));
                self.nodes.len() - 1
            }
        };
        if let Some(p) = self.get_mut(parent) {
            p.children.push(id);
            p.mtime_ms = now_ms;
        }
        id
    }

    /// Removes a node from its directory. Its storage lives on while VfsFile tokens refer to it.
    pub fn unlink(&mut self, id: usize) {
        let Some(n) = self.get_mut(id) else { return };
        n.linked = false;
        let (parent, open) = (n.parent, n.open);
        if let Some(p) = self.get_mut(parent) {
            p.children.retain(|&c| c != id);
        }
        if open == 0 {
            self.release(id);
        }
    }

    fn release(&mut self, id: usize) {
        if let Some(n) = self.nodes[id].take() {
            for c in n.children {
                self.release(c);
            }
            self.free.push(id);
        }
    }

    /// Moves a node to another directory under a new name.
    pub fn relink(&mut self, id: usize, new_parent: usize, new_name: &str) {
        let Some(n) = self.get(id) else { return };
        let old_parent = n.parent;
        if let Some(p) = self.get_mut(old_parent) {
            p.children.retain(|&c| c != id);
        }
        if let Some(p) = self.get_mut(new_parent) {
            p.children.push(id);
        }
        let n = self.get_mut(id).unwrap();
        n.parent = new_parent;
        n.name = new_name.to_string();
    }

    /// True if `anc` is `id` or one of its ancestors.
    pub fn is_ancestor(&self, anc: usize, mut id: usize) -> bool {
        loop {
            if id == anc {
                return true;
            }
            if id == ROOT {
                return false;
            }
            match self.get(id) {
                Some(n) => id = n.parent,
                None => return false,
            }
        }
    }

    pub fn open_ref(&mut self, id: usize) {
        if let Some(n) = self.get_mut(id) {
            n.open += 1;
        }
    }

    pub fn close_ref(&mut self, id: usize) {
        let Some(n) = self.get_mut(id) else { return };
        n.open = n.open.saturating_sub(1);
        if n.open == 0 && !n.linked {
            self.release(id);
        }
    }

    /// Bytes held by file contents (for GetStoreInformation).
    pub fn used_bytes(&self) -> u64 {
        self.nodes.iter().flatten().map(|n| n.data.len() as u64).sum()
    }
}
