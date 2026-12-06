//! Terminal scrollback and the line being typed.
use alloc::string::String;
use alloc::vec::Vec;

/// Most scrollback lines kept.
pub const MAX_LINES: usize = 1000;

/// What the Terminal window shows: wrapped scrollback lines (with an error flag), the prompt and
/// the input being edited.
#[derive(Debug, Clone, Default)]
pub struct TermBuf {
    pub lines: Vec<(String, bool)>,
    pub prompt: String,
    pub input: String,
}

impl TermBuf {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// Appends text, expanding tabs and wrapping at `cols` characters (a zero width is treated as
    /// one column, so the call always terminates). Only the last [`MAX_LINES`] lines are kept.
    pub fn push_text(&mut self, text: &str, err: bool, cols: usize) {
        let cols = cols.max(1);
        for raw in text.split('\n') {
            let line: String = raw.replace('\r', "").replace('\t', "    ");
            let chars: Vec<char> = line.chars().collect();
            if chars.is_empty() {
                self.lines.push((String::new(), err));
            }
            for part in chars.chunks(cols) {
                self.lines.push((part.iter().collect(), err));
            }
        }
        if self.lines.len() > MAX_LINES {
            self.lines.drain(..self.lines.len() - MAX_LINES);
        }
    }
}
