//! Single-line text input model: UTF-8 buffer, caret, selection, byte-length limit.
//!
//! The caret and selection always sit on `char` boundaries. Movement is by Unicode scalar value, not
//! by grapheme cluster: a base letter followed by a combining mark is two caret steps. Control
//! characters (including newline and tab) are rejected, never stripped. An edit that would exceed the
//! byte limit is refused whole and leaves the buffer unchanged.

use alloc::string::String;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextError {
    /// The edit would make the text longer than the byte limit.
    TooLong,
    /// The input contains a control character.
    InvalidChar,
}

#[derive(Debug, Clone)]
pub struct TextInput {
    text: String,
    cursor: usize,
    anchor: usize,
    max_bytes: usize,
    scroll: usize,
}

fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

impl TextInput {
    pub fn new(max_bytes: usize) -> Self {
        TextInput {
            text: String::new(),
            cursor: 0,
            anchor: 0,
            max_bytes,
            scroll: 0,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Caret position as a byte offset.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// Selected byte range, if the selection is not empty.
    pub fn selection(&self) -> Option<(usize, usize)> {
        (self.cursor != self.anchor)
            .then(|| (self.cursor.min(self.anchor), self.cursor.max(self.anchor)))
    }

    pub fn selected_text(&self) -> Option<&str> {
        self.selection().map(|(a, b)| &self.text[a..b])
    }

    /// Caret position counted in characters.
    pub fn cursor_char(&self) -> usize {
        self.text[..self.cursor].chars().count()
    }

    /// First visible character index of the scrolled view.
    pub fn scroll(&self) -> usize {
        self.scroll
    }

    fn prev_boundary(&self, i: usize) -> usize {
        self.text[..i]
            .char_indices()
            .next_back()
            .map_or(0, |(j, _)| j)
    }

    fn next_boundary(&self, i: usize) -> usize {
        self.text[i..]
            .chars()
            .next()
            .map_or(self.text.len(), |c| i + c.len_utf8())
    }

    fn valid(s: &str) -> bool {
        !s.chars().any(char::is_control)
    }

    /// Replaces the whole text; the caret goes to the end.
    pub fn set_text(&mut self, s: &str) -> Result<(), TextError> {
        if !Self::valid(s) {
            return Err(TextError::InvalidChar);
        }
        if s.len() > self.max_bytes {
            return Err(TextError::TooLong);
        }
        self.text.clear();
        self.text.push_str(s);
        self.cursor = s.len();
        self.anchor = s.len();
        self.scroll = 0;
        Ok(())
    }

    /// Inserts at the caret, replacing the selection. All-or-nothing.
    pub fn insert_str(&mut self, s: &str) -> Result<(), TextError> {
        if !Self::valid(s) {
            return Err(TextError::InvalidChar);
        }
        let (a, b) = self.selection().unwrap_or((self.cursor, self.cursor));
        let new_len = self.text.len() - (b - a) + s.len();
        if new_len > self.max_bytes {
            return Err(TextError::TooLong);
        }
        self.text.replace_range(a..b, s);
        self.cursor = a + s.len();
        self.anchor = self.cursor;
        Ok(())
    }

    pub fn insert_char(&mut self, c: char) -> Result<(), TextError> {
        let mut b = [0u8; 4];
        self.insert_str(c.encode_utf8(&mut b))
    }

    fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            return false;
        };
        self.text.replace_range(a..b, "");
        self.cursor = a;
        self.anchor = a;
        true
    }

    /// Deletes the selection, or the character before the caret. Returns whether anything changed.
    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        let p = self.prev_boundary(self.cursor);
        self.text.replace_range(p..self.cursor, "");
        self.cursor = p;
        self.anchor = p;
        true
    }

    /// Deletes the selection, or the character after the caret.
    pub fn delete(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor == self.text.len() {
            return false;
        }
        let n = self.next_boundary(self.cursor);
        self.text.replace_range(self.cursor..n, "");
        true
    }

    fn move_to(&mut self, pos: usize, extend: bool) {
        self.cursor = pos;
        if !extend {
            self.anchor = pos;
        }
    }

    /// Left: collapses a selection to its start, otherwise steps one character back.
    pub fn move_left(&mut self, extend: bool) {
        match (self.selection(), extend) {
            (Some((a, _)), false) => self.move_to(a, false),
            _ => {
                let p = self.prev_boundary(self.cursor);
                self.move_to(p, extend)
            }
        }
    }

    pub fn move_right(&mut self, extend: bool) {
        match (self.selection(), extend) {
            (Some((_, b)), false) => self.move_to(b, false),
            _ => {
                let p = self.next_boundary(self.cursor);
                self.move_to(p, extend)
            }
        }
    }

    pub fn home(&mut self, extend: bool) {
        self.move_to(0, extend);
    }

    pub fn end(&mut self, extend: bool) {
        self.move_to(self.text.len(), extend);
    }

    /// Start of the previous word (skips spaces, then one run of letters/digits or one run of symbols).
    pub fn word_left(&mut self, extend: bool) {
        let mut i = self.cursor;
        while i > 0 {
            let p = self.prev_boundary(i);
            if class(self.text[p..i].chars().next().unwrap_or(' ')) != 0 {
                break;
            }
            i = p;
        }
        if i > 0 {
            let p = self.prev_boundary(i);
            let k = class(self.text[p..i].chars().next().unwrap_or(' '));
            while i > 0 {
                let p = self.prev_boundary(i);
                if class(self.text[p..i].chars().next().unwrap_or(' ')) != k {
                    break;
                }
                i = p;
            }
        }
        self.move_to(i, extend);
    }

    /// End of the next word.
    pub fn word_right(&mut self, extend: bool) {
        let len = self.text.len();
        let mut i = self.cursor;
        while i < len {
            let n = self.next_boundary(i);
            if class(self.text[i..n].chars().next().unwrap_or(' ')) != 0 {
                break;
            }
            i = n;
        }
        if i < len {
            let k = class(self.text[i..].chars().next().unwrap_or(' '));
            while i < len {
                let n = self.next_boundary(i);
                if class(self.text[i..n].chars().next().unwrap_or(' ')) != k {
                    break;
                }
                i = n;
            }
        }
        self.move_to(i, extend);
    }

    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    /// Puts the caret before character number `n` (clamped to the end).
    pub fn set_cursor_char(&mut self, n: usize, extend: bool) {
        let pos = self
            .text
            .char_indices()
            .nth(n)
            .map_or(self.text.len(), |(i, _)| i);
        self.move_to(pos, extend);
    }

    /// Scrolls the view so the caret is inside `cols` visible columns (the caret may sit one column
    /// past the last character). `cols == 0` shows nothing and scrolls to the caret.
    pub fn ensure_visible(&mut self, cols: usize) {
        let c = self.cursor_char();
        let total = self.text.chars().count();
        if cols == 0 {
            self.scroll = c;
            return;
        }
        if c < self.scroll {
            self.scroll = c;
        } else if c >= self.scroll + cols {
            self.scroll = c + 1 - cols;
        }
        // Never leave blank space on the right while text is hidden on the left.
        if total + 1 < self.scroll + cols {
            self.scroll = (total + 1).saturating_sub(cols);
        }
        self.scroll = self.scroll.min(total);
    }

    /// The text visible in `cols` columns from the scroll position.
    pub fn visible(&self, cols: usize) -> &str {
        let start = self
            .text
            .char_indices()
            .nth(self.scroll)
            .map_or(self.text.len(), |(i, _)| i);
        let rest = &self.text[start..];
        let end = rest.char_indices().nth(cols).map_or(rest.len(), |(i, _)| i);
        &rest[..end]
    }
}
