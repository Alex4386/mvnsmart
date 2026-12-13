//! Item model shared by LISTBOX and COMBOBOX. Pure; unit-tested.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub text: String,
    pub data: u32,
    pub selected: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ListModel {
    pub items: Vec<Item>,
    pub cur: Option<usize>,
    pub top: usize,
    pub caret: usize,
    pub sorted: bool,
    pub multi: bool,
}

fn key(s: &str) -> String {
    s.to_lowercase()
}

impl ListModel {
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// LB_ADDSTRING: appended, or inserted in order when sorted. Returns the index.
    pub fn add(&mut self, text: String, data: u32) -> usize {
        let idx = if self.sorted {
            let k = key(&text);
            self.items.iter().position(|i| key(&i.text) > k).unwrap_or(self.items.len())
        } else {
            self.items.len()
        };
        self.insert_at(idx, text, data);
        idx
    }
    /// LB_INSERTSTRING: -1 = at the end. None if the index is out of range.
    pub fn insert(&mut self, idx: i32, text: String, data: u32) -> Option<usize> {
        let i = if idx < 0 { self.items.len() } else { idx as usize };
        if i > self.items.len() {
            return None;
        }
        self.insert_at(i, text, data);
        Some(i)
    }
    fn insert_at(&mut self, i: usize, text: String, data: u32) {
        self.items.insert(i, Item { text, data, selected: false });
        if let Some(c) = self.cur {
            if c >= i {
                self.cur = Some(c + 1);
            }
        }
    }
    /// LB_DELETESTRING. Returns the remaining count.
    pub fn delete(&mut self, i: usize) -> Option<usize> {
        if i >= self.items.len() {
            return None;
        }
        self.items.remove(i);
        self.cur = match self.cur {
            Some(c) if c == i => None,
            Some(c) if c > i => Some(c - 1),
            c => c,
        };
        if self.top >= self.items.len() {
            self.top = self.items.len().saturating_sub(1);
        }
        Some(self.items.len())
    }
    pub fn reset(&mut self) {
        self.items.clear();
        self.cur = None;
        self.top = 0;
        self.caret = 0;
    }
    /// LB_FINDSTRING(EXACT): case-insensitive prefix (or whole-string) search starting after `start` and wrapping.
    pub fn find(&self, start: i32, s: &str, exact: bool) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        let k = key(s);
        let first = if start < 0 || start as usize >= n { 0 } else { start as usize + 1 };
        (0..n).map(|o| (first + o) % n).find(|&i| {
            let t = key(&self.items[i].text);
            if exact { t == k } else { t.starts_with(&k) }
        })
    }
    /// LB_SETCURSEL: -1 clears. False if out of range.
    pub fn set_cur(&mut self, idx: i32) -> bool {
        if idx < 0 {
            self.cur = None;
            if !self.multi {
                self.items.iter_mut().for_each(|i| i.selected = false);
            }
            return true;
        }
        let i = idx as usize;
        if i >= self.items.len() {
            return false;
        }
        if !self.multi {
            self.items.iter_mut().for_each(|it| it.selected = false);
            self.items[i].selected = true;
        }
        self.cur = Some(i);
        self.caret = i;
        true
    }
    /// Scrolls so `i` is visible with `rows` rows shown.
    pub fn ensure_visible(&mut self, i: usize, rows: usize) {
        let rows = rows.max(1);
        if i < self.top {
            self.top = i;
        } else if i >= self.top + rows {
            self.top = i + 1 - rows;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorted_insert_find_delete() {
        let mut m = ListModel { sorted: true, ..Default::default() };
        m.add("pear".into(), 1);
        m.add("Apple".into(), 2);
        m.add("banana".into(), 3);
        let names: Vec<_> = m.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(names, ["Apple", "banana", "pear"]);
        assert_eq!(m.find(-1, "BAN", false), Some(1));
        assert_eq!(m.find(-1, "ban", true), None);
        assert_eq!(m.find(1, "a", false), Some(0));
        assert!(m.set_cur(2));
        assert_eq!(m.insert(0, "zz".into(), 0), Some(0));
        assert_eq!(m.cur, Some(3));
        assert_eq!(m.delete(3), Some(3));
        assert_eq!(m.cur, None);
        assert!(!m.set_cur(7));
        assert_eq!(m.insert(9, "x".into(), 0), None);
    }
}
