//! Settings: the switches the desktop has.

/// A switch the user can flip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// The Terminal's text cursor blinks.
    BlinkingCursor,
}

/// The switches that exist, in the order the window lists them.
pub const ALL: [(Switch, &str); 1] = [(Switch::BlinkingCursor, "Blinking text cursor")];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub blinking_cursor: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            blinking_cursor: true,
        }
    }
}

impl Settings {
    pub fn get(&self, s: Switch) -> bool {
        match s {
            Switch::BlinkingCursor => self.blinking_cursor,
        }
    }

    pub fn toggle(&mut self, s: Switch) {
        match s {
            Switch::BlinkingCursor => self.blinking_cursor = !self.blinking_cursor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggling() {
        let mut s = Settings::default();
        assert!(s.get(Switch::BlinkingCursor));
        s.toggle(Switch::BlinkingCursor);
        assert!(!s.get(Switch::BlinkingCursor));
        assert_eq!(ALL.len(), 1);
    }
}
