//! Keyboard focus order: a ring of widget ids with enabled flags.

use alloc::vec::Vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusError {
    Duplicate,
    NoSuchId,
    Disabled,
}

#[derive(Debug, Default)]
pub struct FocusRing {
    items: Vec<(u32, bool)>,
    cur: Option<usize>,
}

impl FocusRing {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn current(&self) -> Option<u32> {
        self.cur.map(|i| self.items[i].0)
    }

    fn pos(&self, id: u32) -> Option<usize> {
        self.items.iter().position(|e| e.0 == id)
    }

    /// Appends an enabled widget to the end of the tab order.
    pub fn add(&mut self, id: u32) -> Result<(), FocusError> {
        if self.pos(id).is_some() {
            return Err(FocusError::Duplicate);
        }
        self.items.push((id, true));
        Ok(())
    }

    /// Removes a widget; if it had focus, focus moves to the next enabled widget in order
    /// (wrapping), or is cleared when none is left.
    pub fn remove(&mut self, id: u32) -> Result<(), FocusError> {
        let i = self.pos(id).ok_or(FocusError::NoSuchId)?;
        let had = self.cur == Some(i);
        self.items.remove(i);
        match self.cur {
            Some(c) if c > i => self.cur = Some(c - 1),
            Some(_) if had => {
                self.cur = None;
                self.cur = self.scan(i, true, self.items.len());
            }
            _ => {}
        }
        Ok(())
    }

    /// Enables or disables a widget. Disabling the focused one moves focus on like `remove`.
    pub fn set_enabled(&mut self, id: u32, enabled: bool) -> Result<(), FocusError> {
        let i = self.pos(id).ok_or(FocusError::NoSuchId)?;
        self.items[i].1 = enabled;
        if !enabled && self.cur == Some(i) {
            self.cur = None;
            self.cur = self.scan((i + 1) % self.items.len(), true, self.items.len() - 1);
        }
        Ok(())
    }

    /// Gives focus to `id` directly (for example on a click).
    pub fn focus(&mut self, id: u32) -> Result<(), FocusError> {
        let i = self.pos(id).ok_or(FocusError::NoSuchId)?;
        if !self.items[i].1 {
            return Err(FocusError::Disabled);
        }
        self.cur = Some(i);
        Ok(())
    }

    pub fn clear(&mut self) {
        self.cur = None;
    }

    /// Looks at `count` slots starting at `start` (wrapping) in the given direction and returns
    /// the first enabled one.
    fn scan(&self, start: usize, forward: bool, count: usize) -> Option<usize> {
        let n = self.items.len();
        if n == 0 {
            return None;
        }
        (0..count.min(n))
            .map(|k| {
                if forward {
                    (start + k) % n
                } else {
                    (start + n - k % n) % n
                }
            })
            .find(|&i| self.items[i].1)
    }

    /// Moves to the next enabled widget, wrapping. With no focus it picks the first enabled one.
    pub fn focus_next(&mut self) -> Option<u32> {
        let n = self.items.len();
        let start = self.cur.map_or(0, |c| (c + 1) % n);
        self.cur = self.scan(start, true, n).or(self.cur);
        self.current()
    }

    /// Moves to the previous enabled widget, wrapping. With no focus it picks the last enabled one.
    pub fn focus_prev(&mut self) -> Option<u32> {
        let n = self.items.len();
        let start = self.cur.map_or(n.wrapping_sub(1), |c| (c + n - 1) % n);
        self.cur = if n == 0 {
            None
        } else {
            self.scan(start, false, n).or(self.cur)
        };
        self.current()
    }
}
