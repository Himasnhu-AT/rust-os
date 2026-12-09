//! Text editor: a buffer of lines with a cursor, plus loading and saving through file requests.
use crate::xfer::{Loader, MAX_FILE, Saver, Step, XferError};
use alloc::{format, string::String, vec, vec::Vec};
use deskproto::{FsRep, FsReq};

/// Longest line in characters (the window scrolls sideways).
pub const MAX_LINE: usize = 400;

#[derive(Debug)]
enum Io {
    Idle,
    Loading(Loader),
    Saving(Saver),
}

#[derive(Debug)]
pub struct Editor {
    lines: Vec<String>,
    /// Cursor line and column (in characters).
    pub row: usize,
    pub col: usize,
    /// First visible line and column.
    pub top: usize,
    pub left: usize,
    pub path: String,
    pub dirty: bool,
    pub status: String,
    io: Io,
}

fn byte_at(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(i, _)| i)
}

/// Why text cannot be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextError {
    NotUtf8,
    /// A control character other than newline and tab (for example NUL or CR).
    Control,
    LineTooLong,
}

impl TextError {
    pub fn message(&self) -> &'static str {
        match self {
            TextError::NotUtf8 => "not a UTF-8 text file",
            TextError::Control => "not a plain text file (it has control characters)",
            TextError::LineTooLong => "a line is longer than the editor takes",
        }
    }
}

impl Editor {
    /// An empty document that will be saved as `path`.
    pub fn new(path: &str) -> Editor {
        Editor {
            lines: vec![String::new()],
            row: 0,
            col: 0,
            top: 0,
            left: 0,
            path: path.into(),
            dirty: false,
            status: format!("New file {path}"),
            io: Io::Idle,
        }
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The whole text; lines are joined with newlines (a final newline is an empty last line).
    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn busy(&self) -> bool {
        !matches!(self.io, Io::Idle)
    }

    /// Replaces the document with `bytes`, which must be plain UTF-8 text.
    pub fn set_text(&mut self, bytes: &[u8]) -> Result<(), TextError> {
        let s = core::str::from_utf8(bytes).map_err(|_| TextError::NotUtf8)?;
        if s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
            return Err(TextError::Control);
        }
        let lines: Vec<String> = s.split('\n').map(String::from).collect();
        if lines.iter().any(|l| l.chars().count() > MAX_LINE) {
            return Err(TextError::LineTooLong);
        }
        self.lines = lines;
        (self.row, self.col, self.top, self.left) = (0, 0, 0, 0);
        self.dirty = false;
        Ok(())
    }

    /// Starts loading `path`; the first request is returned. Unsaved changes are the caller's to ask about.
    pub fn open(&mut self, path: &str) -> FsReq {
        self.path = path.into();
        let (l, r) = Loader::start(path);
        self.io = Io::Loading(l);
        self.status = format!("Loading {path}...");
        r
    }

    /// Starts saving to the current path.
    pub fn save(&mut self) -> Result<FsReq, XferError> {
        if self.busy() {
            self.status = "Busy".into();
            return Err(XferError::Protocol);
        }
        let (s, r) = Saver::start(&self.path, self.text().into_bytes()).inspect_err(|e| {
            self.status = e.message();
        })?;
        self.io = Io::Saving(s);
        self.status = format!("Saving {}...", self.path);
        Ok(r)
    }

    /// Handles the file service's reply; returns the next request of the transfer, if any.
    pub fn reply(&mut self, rep: FsRep) -> Option<FsReq> {
        match core::mem::replace(&mut self.io, Io::Idle) {
            Io::Idle => None,
            Io::Loading(mut l) => match l.reply(rep) {
                Step::Request(r) => {
                    self.io = Io::Loading(l);
                    Some(r)
                }
                Step::Done(bytes) => {
                    self.status = match self.set_text(&bytes) {
                        Ok(()) => format!("Loaded {} ({} bytes)", self.path, bytes.len()),
                        Err(e) => {
                            self.lines = vec![String::new()];
                            format!("{}: {}", self.path, e.message())
                        }
                    };
                    None
                }
                Step::Failed(e) => {
                    self.status = format!("{}: {}", self.path, e.message());
                    None
                }
            },
            Io::Saving(mut s) => match s.reply(rep) {
                Step::Request(r) => {
                    self.io = Io::Saving(s);
                    Some(r)
                }
                Step::Done(()) => {
                    self.dirty = false;
                    self.status = format!("Saved {}", self.path);
                    None
                }
                Step::Failed(e) => {
                    self.status = format!("Not saved: {}", e.message());
                    None
                }
            },
        }
    }

    fn total_bytes(&self) -> usize {
        self.lines.iter().map(|l| l.len() + 1).sum::<usize>() - 1
    }

    fn edited(&mut self) {
        self.dirty = true;
    }

    /// Types a character; control characters and a full buffer or line are refused.
    pub fn type_char(&mut self, c: char) -> bool {
        if c.is_control()
            || self.busy()
            || self.total_bytes() + c.len_utf8() > MAX_FILE
            || self.lines[self.row].chars().count() >= MAX_LINE
        {
            return false;
        }
        let at = byte_at(&self.lines[self.row], self.col);
        self.lines[self.row].insert(at, c);
        self.col += 1;
        self.edited();
        true
    }

    /// Tab inserts spaces up to the next multiple of four columns.
    pub fn tab(&mut self) {
        for _ in 0..4 - self.col % 4 {
            self.type_char(' ');
        }
    }

    pub fn newline(&mut self) {
        if self.busy() || self.total_bytes() + 1 > MAX_FILE {
            return;
        }
        let at = byte_at(&self.lines[self.row], self.col);
        let rest = self.lines[self.row].split_off(at);
        self.lines.insert(self.row + 1, rest);
        self.row += 1;
        self.col = 0;
        self.edited();
    }

    pub fn backspace(&mut self) {
        if self.busy() {
            return;
        }
        if self.col > 0 {
            let at = byte_at(&self.lines[self.row], self.col - 1);
            self.lines[self.row].remove(at);
            self.col -= 1;
            self.edited();
        } else if self.row > 0 {
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
            if self.col + line.chars().count() > MAX_LINE {
                // joining would make a line the editor cannot hold: undo
                self.lines.insert(self.row + 1, line);
                self.row += 1;
                self.col = 0;
                return;
            }
            self.lines[self.row].push_str(&line);
            self.edited();
        }
    }

    pub fn delete(&mut self) {
        if self.busy() {
            return;
        }
        let len = self.lines[self.row].chars().count();
        if self.col < len {
            let at = byte_at(&self.lines[self.row], self.col);
            self.lines[self.row].remove(at);
            self.edited();
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
            self.backspace();
        }
    }

    pub fn left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
        }
    }

    pub fn right(&mut self) {
        if self.col < self.lines[self.row].chars().count() {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    fn clamp_col(&mut self) {
        self.col = self.col.min(self.lines[self.row].chars().count());
    }

    pub fn up(&mut self) {
        self.row = self.row.saturating_sub(1);
        self.clamp_col();
    }

    pub fn down(&mut self) {
        self.row = (self.row + 1).min(self.lines.len() - 1);
        self.clamp_col();
    }

    pub fn home(&mut self) {
        self.col = 0;
    }

    pub fn end(&mut self) {
        self.col = self.lines[self.row].chars().count();
    }

    pub fn page(&mut self, rows: usize, down: bool) {
        self.row = if down {
            (self.row + rows).min(self.lines.len() - 1)
        } else {
            self.row.saturating_sub(rows)
        };
        self.clamp_col();
    }

    /// The first visible line and column of a window of `rows` by `cols` characters that keeps
    /// the cursor inside it.
    pub fn view(&self, rows: usize, cols: usize) -> (usize, usize) {
        let (rows, cols) = (rows.max(1), cols.max(1));
        let top = if self.row < self.top {
            self.row
        } else if self.row >= self.top + rows {
            self.row + 1 - rows
        } else {
            self.top
        };
        let left = if self.col < self.left {
            self.col
        } else if self.col >= self.left + cols {
            self.col + 1 - cols
        } else {
            self.left
        };
        (top, left)
    }

    /// Scrolls so the cursor is inside a window of `rows` by `cols` characters.
    pub fn scroll_to_cursor(&mut self, rows: usize, cols: usize) {
        (self.top, self.left) = self.view(rows, cols);
    }
}
