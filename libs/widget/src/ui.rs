//! A small retained-mode widget set (label, button, checkbox, text field) driven by window-protocol
//! input events. The Ui owns the widgets, the focus order and the pointer capture; it reports what
//! happened as [`UiEvent`]s and draws through `gfx`.

use crate::focus::{FocusError, FocusRing};
use crate::hit::{HitItem, hit_test};
use crate::text::TextInput;
use alloc::string::String;
use alloc::vec::Vec;
use gfx::{Canvas, rgb};
use wm::Rect;
use wm::proto::{Event, KeyCode, MOD_ALT, MOD_CTRL, MOD_SHIFT, PointerKind};

pub const MAX_WIDGETS: usize = 256;
/// Pixels between a text field's border and its text.
pub const PAD: i32 = 3;
const CHAR_W: i32 = 8;
const BOX: i32 = 10;

pub type WidgetId = u32;

#[derive(Debug, Clone)]
pub enum Kind {
    Label(String),
    Button(String),
    Check { label: String, checked: bool },
    Text(TextInput),
}

impl Kind {
    fn focusable(&self) -> bool {
        !matches!(self, Kind::Label(_))
    }
}

#[derive(Debug, Clone)]
pub struct Widget {
    pub id: WidgetId,
    pub rect: Rect,
    pub kind: Kind,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEvent {
    Clicked(WidgetId),
    Toggled(WidgetId, bool),
    TextChanged(WidgetId),
    /// Enter pressed in a text field.
    Submitted(WidgetId),
    /// The text field refused an edit (byte limit or control character).
    Rejected(WidgetId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiError {
    DuplicateId,
    Full,
    NoSuchWidget,
}

#[derive(Default)]
pub struct Ui {
    widgets: Vec<Widget>,
    focus: FocusRing,
    pressed: Option<WidgetId>,
}

fn text_cols(r: &Rect) -> usize {
    ((r.w as i64 - 2 * PAD as i64).max(0) / CHAR_W as i64) as usize
}

impl Ui {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, w: Widget) -> Result<(), UiError> {
        if self.widgets.len() >= MAX_WIDGETS {
            return Err(UiError::Full);
        }
        if self.index(w.id).is_some() {
            return Err(UiError::DuplicateId);
        }
        if w.kind.focusable() {
            self.focus.add(w.id).map_err(|_| UiError::DuplicateId)?;
            if !w.enabled {
                self.focus
                    .set_enabled(w.id, false)
                    .map_err(|_| UiError::NoSuchWidget)?;
            }
        }
        self.widgets.push(w);
        Ok(())
    }

    fn index(&self, id: WidgetId) -> Option<usize> {
        self.widgets.iter().position(|w| w.id == id)
    }

    pub fn widget(&self, id: WidgetId) -> Option<&Widget> {
        self.widgets.iter().find(|w| w.id == id)
    }

    pub fn text(&self, id: WidgetId) -> Option<&TextInput> {
        match &self.widget(id)?.kind {
            Kind::Text(t) => Some(t),
            _ => None,
        }
    }

    pub fn focused(&self) -> Option<WidgetId> {
        self.focus.current()
    }

    pub fn remove(&mut self, id: WidgetId) -> Result<(), UiError> {
        let i = self.index(id).ok_or(UiError::NoSuchWidget)?;
        if self.widgets[i].kind.focusable() {
            self.focus.remove(id).map_err(|_| UiError::NoSuchWidget)?;
        }
        if self.pressed == Some(id) {
            self.pressed = None;
        }
        self.widgets.remove(i);
        Ok(())
    }

    pub fn set_rect(&mut self, id: WidgetId, rect: Rect) -> Result<(), UiError> {
        let i = self.index(id).ok_or(UiError::NoSuchWidget)?;
        self.widgets[i].rect = rect;
        if let Kind::Text(t) = &mut self.widgets[i].kind {
            t.ensure_visible(text_cols(&rect));
        }
        Ok(())
    }

    pub fn set_enabled(&mut self, id: WidgetId, enabled: bool) -> Result<(), UiError> {
        let i = self.index(id).ok_or(UiError::NoSuchWidget)?;
        self.widgets[i].enabled = enabled;
        if self.widgets[i].kind.focusable() {
            self.focus
                .set_enabled(id, enabled)
                .map_err(|_| UiError::NoSuchWidget)?;
        }
        if !enabled && self.pressed == Some(id) {
            self.pressed = None;
        }
        Ok(())
    }

    pub fn set_focus(&mut self, id: WidgetId) -> Result<(), FocusError> {
        self.focus.focus(id)
    }

    fn hit(&self, x: i32, y: i32) -> Option<WidgetId> {
        let items: Vec<HitItem> = self
            .widgets
            .iter()
            .map(|w| HitItem {
                id: w.id,
                rect: w.rect,
                clip: None,
                enabled: w.enabled,
            })
            .collect();
        hit_test(&items, x, y)
    }

    /// Routes a window-protocol event; events that are not input are ignored.
    pub fn handle_event(&mut self, ev: &Event) -> Option<UiEvent> {
        match *ev {
            Event::Key {
                key, mods, pressed, ..
            } => self.key(key, mods, pressed),
            Event::Pointer { kind, x, y, .. } => self.pointer(kind, x, y),
            _ => None,
        }
    }

    pub fn pointer(&mut self, kind: PointerKind, x: i32, y: i32) -> Option<UiEvent> {
        match kind {
            PointerKind::Move => None,
            PointerKind::Down => {
                let id = self.hit(x, y)?;
                let i = self.index(id)?;
                if self.widgets[i].kind.focusable() {
                    // The widget is enabled (hit_test reports only enabled items), so focus succeeds.
                    let _ = self.focus.focus(id);
                }
                let rect = self.widgets[i].rect;
                match &mut self.widgets[i].kind {
                    Kind::Button(_) | Kind::Check { .. } => self.pressed = Some(id),
                    Kind::Text(t) => {
                        let col = ((x as i64 - rect.x as i64 - PAD as i64).max(0) / CHAR_W as i64)
                            as usize;
                        let c = t.scroll() + col;
                        t.set_cursor_char(c, false);
                        t.ensure_visible(text_cols(&rect));
                    }
                    Kind::Label(_) => {}
                }
                None
            }
            PointerKind::Up => {
                let pressed = self.pressed.take()?;
                if self.hit(x, y) == Some(pressed) {
                    self.activate(pressed)
                } else {
                    None
                }
            }
        }
    }

    fn activate(&mut self, id: WidgetId) -> Option<UiEvent> {
        let i = self.index(id)?;
        match &mut self.widgets[i].kind {
            Kind::Button(_) => Some(UiEvent::Clicked(id)),
            Kind::Check { checked, .. } => {
                *checked = !*checked;
                Some(UiEvent::Toggled(id, *checked))
            }
            _ => None,
        }
    }

    /// Key release events are ignored. Tab / Shift+Tab move focus; the focused widget gets the rest.
    pub fn key(&mut self, key: KeyCode, mods: u8, pressed: bool) -> Option<UiEvent> {
        if !pressed {
            return None;
        }
        if key == KeyCode::Tab {
            if mods & MOD_SHIFT != 0 {
                self.focus.focus_prev();
            } else {
                self.focus.focus_next();
            }
            return None;
        }
        let id = self.focus.current()?;
        let i = self.index(id)?;
        let shift = mods & MOD_SHIFT != 0;
        let ctrl = mods & MOD_CTRL != 0;
        let rect = self.widgets[i].rect;
        let cols = text_cols(&rect);
        let ev = match &mut self.widgets[i].kind {
            Kind::Button(_) | Kind::Check { .. } => match key {
                KeyCode::Enter | KeyCode::Char(' ') => return self.activate(id),
                _ => return None,
            },
            Kind::Label(_) => return None,
            Kind::Text(t) => {
                let ev = match key {
                    KeyCode::Char(c) if mods & (MOD_CTRL | MOD_ALT) == 0 => {
                        Some(t.insert_char(c).map(|()| true))
                    }
                    KeyCode::Char('a') if ctrl && mods & MOD_ALT == 0 => {
                        t.select_all();
                        None
                    }
                    KeyCode::Char(_) => None,
                    KeyCode::Backspace => Some(Ok(t.backspace())),
                    KeyCode::Delete => Some(Ok(t.delete())),
                    KeyCode::Left if ctrl => {
                        t.word_left(shift);
                        None
                    }
                    KeyCode::Right if ctrl => {
                        t.word_right(shift);
                        None
                    }
                    KeyCode::Left => {
                        t.move_left(shift);
                        None
                    }
                    KeyCode::Right => {
                        t.move_right(shift);
                        None
                    }
                    KeyCode::Home => {
                        t.home(shift);
                        None
                    }
                    KeyCode::End => {
                        t.end(shift);
                        None
                    }
                    KeyCode::Enter => return Some(UiEvent::Submitted(id)),
                    _ => None,
                };
                t.ensure_visible(cols);
                ev
            }
        };
        match ev {
            Some(Ok(true)) => Some(UiEvent::TextChanged(id)),
            Some(Err(_)) => Some(UiEvent::Rejected(id)),
            _ => None,
        }
    }

    /// Draws every widget. Resets the canvas clip rectangle. All coordinate arithmetic saturates,
    /// so widgets at extreme positions or sizes draw (clipped) instead of overflowing.
    pub fn draw<S: AsRef<[u32]> + AsMut<[u32]>>(&self, fb: &mut Canvas<S>) {
        let focus = self.focus.current();
        let add = i32::saturating_add;
        let cols_px = |c: usize| i32::try_from(c).unwrap_or(i32::MAX).saturating_mul(CHAR_W);
        for w in &self.widgets {
            let r = w.rect;
            if r.is_empty() {
                continue;
            }
            let (rw, rh) = (
                i32::try_from(r.w).unwrap_or(i32::MAX),
                i32::try_from(r.h).unwrap_or(i32::MAX),
            );
            fb.set_clip(r.x, r.y, rw, rh);
            let fg = if w.enabled {
                rgb(0xee, 0xee, 0xee)
            } else {
                rgb(0x80, 0x80, 0x80)
            };
            let ring = if focus == Some(w.id) {
                rgb(0x5a, 0x9c, 0xff)
            } else {
                rgb(0x20, 0x24, 0x28)
            };
            let mid = add(r.y, (rh - 8) / 2);
            match &w.kind {
                Kind::Label(s) => {
                    fb.text(r.x, mid, s, fg, 1);
                }
                Kind::Button(s) => {
                    let down = self.pressed == Some(w.id);
                    fb.rect(r.x, r.y, rw, rh, ring);
                    fb.rect(
                        add(r.x, 1),
                        add(r.y, 1),
                        rw - 2,
                        rh - 2,
                        if down {
                            rgb(0x2a, 0x2f, 0x36)
                        } else {
                            rgb(0x44, 0x4b, 0x55)
                        },
                    );
                    let tw = cols_px(s.chars().count());
                    fb.text(add(r.x, rw.saturating_sub(tw) / 2), mid, s, fg, 1);
                }
                Kind::Check { label, checked } => {
                    let by = add(r.y, (rh - BOX) / 2);
                    fb.rect(r.x, by, BOX, BOX, ring);
                    fb.rect(
                        add(r.x, 1),
                        add(by, 1),
                        BOX - 2,
                        BOX - 2,
                        rgb(0x18, 0x1b, 0x1f),
                    );
                    if *checked {
                        fb.rect(add(r.x, 3), add(by, 3), BOX - 6, BOX - 6, fg);
                    }
                    fb.text(add(r.x, BOX + 6), mid, label, fg, 1);
                }
                Kind::Text(t) => {
                    fb.rect(r.x, r.y, rw, rh, ring);
                    fb.rect(
                        add(r.x, 1),
                        add(r.y, 1),
                        rw - 2,
                        rh - 2,
                        rgb(0x10, 0x12, 0x14),
                    );
                    let cols = text_cols(&r);
                    let ty = mid;
                    let tx = add(r.x, PAD);
                    let base = t
                        .text()
                        .char_indices()
                        .nth(t.scroll())
                        .map_or(t.text().len(), |(i, _)| i);
                    if let Some((a, b)) = t.selection() {
                        let ca = t.text()[..a.max(base)]
                            .chars()
                            .count()
                            .saturating_sub(t.scroll());
                        let cb = t.text()[..b.max(base)]
                            .chars()
                            .count()
                            .saturating_sub(t.scroll());
                        fb.rect(
                            add(tx, cols_px(ca)),
                            add(ty, -1),
                            cols_px(cb - ca),
                            10,
                            rgb(0x2f, 0x5f, 0xa8),
                        );
                    }
                    fb.text(tx, ty, t.visible(cols), fg, 1);
                    if focus == Some(w.id) {
                        let cc = t.cursor_char().saturating_sub(t.scroll());
                        fb.rect(
                            add(tx, cols_px(cc)),
                            add(ty, -1),
                            1,
                            10,
                            rgb(0xff, 0xff, 0xff),
                        );
                    }
                }
            }
        }
        fb.reset_clip();
    }
}
