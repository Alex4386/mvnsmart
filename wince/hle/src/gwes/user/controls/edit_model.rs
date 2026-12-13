//! Text model of the EDIT control (UTF-16 units, selection, lines separated by "\r\n"). Pure; unit-tested.

pub const CR: u16 = 0x0D;
pub const LF: u16 = 0x0A;
/// EM_LIMITTEXT(0) and the default limit.
pub const MAX_LIMIT: usize = 0x7FFF_FFFE;

#[derive(Clone, Debug)]
pub struct EditModel {
    pub text: Vec<u16>,
    /// Anchor of the selection.
    pub anchor: usize,
    /// Caret (the moving end of the selection).
    pub caret: usize,
    pub limit: usize,
    pub multiline: bool,
    pub modified: bool,
}

impl Default for EditModel {
    fn default() -> Self {
        EditModel { text: Vec::new(), anchor: 0, caret: 0, limit: MAX_LIMIT, multiline: false, modified: false }
    }
}

impl EditModel {
    pub fn set_text(&mut self, t: &[u16]) {
        self.text = t.to_vec();
        if self.text.len() > self.limit {
            self.text.truncate(self.limit);
        }
        self.anchor = 0;
        self.caret = 0;
        self.modified = false;
    }
    pub fn string(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }
    pub fn sel(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }
    /// EM_SETSEL: start -1 removes the selection; end -1 (or past the end) means the end of the text.
    pub fn set_sel(&mut self, start: i32, end: i32) {
        let n = self.text.len();
        if start < 0 {
            self.anchor = self.caret;
            return;
        }
        let s = (start as usize).min(n);
        let e = if end < 0 { n } else { (end as usize).min(n) };
        self.anchor = s;
        self.caret = e;
    }
    /// Replaces the selection; text beyond the limit is dropped. Returns false if something was dropped.
    pub fn replace_sel(&mut self, ins: &[u16]) -> bool {
        let (a, b) = self.sel();
        let room = self.limit.saturating_sub(self.text.len() - (b - a));
        let take = ins.len().min(room);
        self.text.splice(a..b, ins[..take].iter().copied());
        self.caret = a + take;
        self.anchor = self.caret;
        if take > 0 || a != b {
            self.modified = true;
        }
        take == ins.len()
    }
    pub fn backspace(&mut self) {
        let (a, b) = self.sel();
        if a == b && a > 0 {
            let step = if a >= 2 && self.text[a - 2] == CR && self.text[a - 1] == LF { 2 } else { 1 };
            self.anchor = a - step;
        }
        self.replace_sel(&[]);
    }
    pub fn delete(&mut self) {
        let (a, b) = self.sel();
        if a == b && a < self.text.len() {
            let step = if self.text[a] == CR && self.text.get(a + 1) == Some(&LF) { 2 } else { 1 };
            self.caret = a + step;
            self.anchor = a;
        }
        self.replace_sel(&[]);
    }
    fn move_to(&mut self, p: usize, extend: bool) {
        self.caret = p.min(self.text.len());
        if !extend {
            self.anchor = self.caret;
        }
    }
    pub fn left(&mut self, extend: bool) {
        let (a, b) = self.sel();
        if !extend && a != b {
            return self.move_to(a, false);
        }
        let c = self.caret;
        let step = if c >= 2 && self.text[c - 2] == CR && self.text[c - 1] == LF { 2 } else { 1 };
        self.move_to(c.saturating_sub(step), extend);
    }
    pub fn right(&mut self, extend: bool) {
        let (a, b) = self.sel();
        if !extend && a != b {
            return self.move_to(b, false);
        }
        let c = self.caret;
        let step = if self.text.get(c) == Some(&CR) && self.text.get(c + 1) == Some(&LF) { 2 } else { 1 };
        self.move_to(c + step, extend);
    }
    /// Start index of every line.
    pub fn line_starts(&self) -> Vec<usize> {
        let mut v = vec![0];
        if !self.multiline {
            return v;
        }
        let mut i = 0;
        while i < self.text.len() {
            if self.text[i] == CR && self.text.get(i + 1) == Some(&LF) {
                v.push(i + 2);
                i += 2;
            } else if self.text[i] == LF {
                v.push(i + 1);
                i += 1;
            } else {
                i += 1;
            }
        }
        v
    }
    pub fn line_count(&self) -> usize {
        self.line_starts().len()
    }
    pub fn line_from_char(&self, ci: usize) -> usize {
        let s = self.line_starts();
        s.iter().rposition(|&st| st <= ci).unwrap_or(0)
    }
    /// (start, end) of a line, end excluding the line break.
    pub fn line_range(&self, line: usize) -> Option<(usize, usize)> {
        let s = self.line_starts();
        let start = *s.get(line)?;
        let mut end = s.get(line + 1).copied().unwrap_or(self.text.len());
        if end > start && self.text.get(end - 1) == Some(&LF) {
            end -= 1;
            if end > start && self.text.get(end - 1) == Some(&CR) {
                end -= 1;
            }
        }
        Some((start, end))
    }
    pub fn line(&self, line: usize) -> &[u16] {
        self.line_range(line).map_or(&[], |(a, b)| &self.text[a..b])
    }
    pub fn home(&mut self, extend: bool) {
        let l = self.line_from_char(self.caret);
        let (a, _) = self.line_range(l).unwrap_or((0, 0));
        self.move_to(a, extend);
    }
    pub fn end(&mut self, extend: bool) {
        let l = self.line_from_char(self.caret);
        let (_, b) = self.line_range(l).unwrap_or((0, self.text.len()));
        self.move_to(b, extend);
    }
    /// Moves the caret `delta` lines keeping the column (in characters).
    pub fn vertical(&mut self, delta: i32, extend: bool) {
        let l = self.line_from_char(self.caret);
        let (a, _) = self.line_range(l).unwrap_or((0, 0));
        let col = self.caret - a;
        let target = (l as i32 + delta).clamp(0, self.line_count() as i32 - 1) as usize;
        let (ta, tb) = self.line_range(target).unwrap_or((0, 0));
        self.move_to((ta + col).min(tb), extend);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn typing_selection_and_limit() {
        let mut m = EditModel { limit: 5, ..Default::default() };
        assert!(m.replace_sel(&w("abc")));
        assert!(!m.replace_sel(&w("defg")));
        assert_eq!(m.string(), "abcde");
        m.set_sel(1, 3);
        assert_eq!(m.sel(), (1, 3));
        m.replace_sel(&w("X"));
        assert_eq!(m.string(), "aXde");
        m.backspace();
        assert_eq!(m.string(), "ade");
        m.set_sel(0, -1);
        assert_eq!(m.sel(), (0, 3));
        m.set_sel(-1, 0);
        assert_eq!(m.sel(), (3, 3));
        m.left(false);
        m.delete();
        assert_eq!(m.string(), "ad");
    }

    #[test]
    fn multiline_lines() {
        let mut m = EditModel { multiline: true, ..Default::default() };
        m.set_text(&w("one\r\ntwo\r\n\r\nfour"));
        assert_eq!(m.line_count(), 4);
        assert_eq!(m.line(1), &w("two")[..]);
        assert_eq!(m.line(2), &[] as &[u16]);
        assert_eq!(m.line_from_char(5), 1);
        m.set_sel(6, 6);
        m.vertical(1, false);
        assert_eq!(m.caret, 10);
        m.vertical(1, false);
        assert_eq!(m.caret, 12);
        m.end(false);
        assert_eq!(m.caret, m.text.len());
        m.home(false);
        m.left(false);
        assert_eq!(m.caret, 10);
        m.backspace();
        assert_eq!(m.string(), "one\r\ntwo\r\nfour");
    }
}
