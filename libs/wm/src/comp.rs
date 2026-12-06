//! Compositor state machine: windows, z-order, focus, input routing, damage and repainting.
//!
//! Clients are identified by an opaque `ClientId` that the transport (IPC badge) supplies; every
//! request is checked against the window's owner, so one client can neither touch nor see another
//! client's windows. A client only ever gets its own surface: drawing is bounds-checked by
//! `gfx::Canvas` and cannot reach the framebuffer or any other surface.

use crate::geom::{Rect, Region};
use crate::proto::{BTN_ALL, Event, KeyCode, MAX_TITLE, PointerKind, Reply, Request, WmError};
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;
use gfx::{Canvas, rgb};

pub type ClientId = u32;
pub type WindowId = u32;

/// Title bar height; the client surface starts directly below it.
pub const TITLE_H: u32 = 16;
/// Width of the close box at the right end of the title bar.
pub const CLOSE_W: u32 = 16;
pub const MAX_DIM: u32 = 4096;
pub const MAX_PIXELS: u64 = 1 << 22;
pub const MAX_SCREEN: u32 = 16384;
pub const MIN_SCREEN: u32 = 32;
pub const MAX_WINDOWS: usize = 64;
pub const MAX_PER_CLIENT: usize = 8;
/// Events buffered per client; a client that stops reading loses the newest events (counted)
/// instead of blocking the compositor.
pub const MAX_QUEUE: usize = 64;
const DAMAGE_CAP: usize = 16;
const CURSOR_BOX: u32 = 18;

const DESKTOP: u32 = rgb(0x2b, 0x3a, 0x4a);
const TITLE_ACTIVE: u32 = rgb(0x3d, 0x6c, 0xb5);
const TITLE_IDLE: u32 = rgb(0x55, 0x5b, 0x63);
const TITLE_TEXT: u32 = rgb(0xff, 0xff, 0xff);
const CLOSE_BG: u32 = rgb(0xb0, 0x3a, 0x3a);

/// Which part of a window a point is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Title,
    Close,
    Client,
}

struct Window {
    id: WindowId,
    owner: ClientId,
    x: i32,
    y: i32,
    surface: Canvas<Vec<u32>>,
    title: String,
}

impl Window {
    fn sw(&self) -> u32 {
        self.surface.w as u32
    }
    fn sh(&self) -> u32 {
        self.surface.h as u32
    }
    fn frame(&self) -> Rect {
        Rect::new(self.x, self.y, self.sw(), self.sh() + TITLE_H)
    }
    fn title_rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.sw(), TITLE_H)
    }
    fn close_rect(&self) -> Rect {
        let w = self.sw().min(CLOSE_W);
        Rect::new(self.x + (self.sw() - w) as i32, self.y, w, TITLE_H)
    }
    fn client_rect(&self) -> Rect {
        // y + TITLE_H cannot overflow: windows are only placed with y within the screen.
        Rect::new(self.x, self.y + TITLE_H as i32, self.sw(), self.sh())
    }
}

/// Read-only description of a window for tests and debugging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub owner: ClientId,
    pub frame: Rect,
    pub client: Rect,
    pub title: String,
}

#[derive(Clone, Copy)]
enum Grab {
    /// Dragging a window by its title bar; offsets are pointer minus window origin.
    Move { id: WindowId, dx: i32, dy: i32 },
    /// A button went down in a client area: that window gets pointer events until all buttons are up.
    Client { id: WindowId },
}

struct Queue {
    client: ClientId,
    events: VecDeque<Event>,
    dropped: u32,
}

pub struct Compositor {
    screen: Rect,
    /// Bottom to top.
    windows: Vec<Window>,
    focus: Option<WindowId>,
    damage: Region,
    next_id: WindowId,
    queues: Vec<Queue>,
    ptr: (i32, i32),
    buttons: u8,
    grab: Option<Grab>,
    created: usize,
}

impl Compositor {
    pub fn new(w: u32, h: u32) -> Result<Self, WmError> {
        if !(MIN_SCREEN..=MAX_SCREEN).contains(&w) || !(MIN_SCREEN..=MAX_SCREEN).contains(&h) {
            return Err(WmError::BadSize);
        }
        let screen = Rect::new(0, 0, w, h);
        let mut damage = Region::new(screen, DAMAGE_CAP);
        damage.add(screen);
        Ok(Compositor {
            screen,
            windows: Vec::new(),
            focus: None,
            damage,
            next_id: 1,
            queues: Vec::new(),
            ptr: (0, 0),
            buttons: 0,
            grab: None,
            created: 0,
        })
    }

    pub fn screen(&self) -> Rect {
        self.screen
    }

    pub fn focused(&self) -> Option<WindowId> {
        self.focus
    }

    /// Window ids bottom to top.
    pub fn z_order(&self) -> Vec<WindowId> {
        self.windows.iter().map(|w| w.id).collect()
    }

    pub fn pointer_pos(&self) -> (i32, i32) {
        self.ptr
    }

    pub fn damage(&self) -> &Region {
        &self.damage
    }

    pub fn window_info(&self, id: WindowId) -> Option<WindowInfo> {
        let w = self.windows.get(self.index(id)?)?;
        Some(WindowInfo {
            owner: w.owner,
            frame: w.frame(),
            client: w.client_rect(),
            title: w.title.clone(),
        })
    }

    fn index(&self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| w.id == id)
    }

    fn owned_index(&self, client: ClientId, id: WindowId) -> Result<usize, WmError> {
        let i = self.index(id).ok_or(WmError::NoSuchWindow)?;
        if self.windows[i].owner != client {
            return Err(WmError::NotOwner);
        }
        Ok(i)
    }

    /// Applies one decoded request from `client`.
    pub fn handle(&mut self, client: ClientId, req: &Request<'_>) -> Result<Reply, WmError> {
        match *req {
            Request::Create { w, h, title } => self
                .create(client, w, h, title)
                .map(|id| Reply::Created { id }),
            Request::Resize { id, w, h } => self.resize(client, id, w, h).map(|()| Reply::Ok),
            Request::Damage { id, x, y, w, h } => self
                .client_damage(client, id, (x, y, w, h))
                .map(|()| Reply::Ok),
            Request::Raise { id } => {
                let i = self.owned_index(client, id)?;
                self.raise_index(i);
                Ok(Reply::Ok)
            }
            Request::Lower { id } => {
                let i = self.owned_index(client, id)?;
                let w = self.windows.remove(i);
                self.damage.add(w.frame());
                self.windows.insert(0, w);
                Ok(Reply::Ok)
            }
            Request::Close { id } => {
                let i = self.owned_index(client, id)?;
                self.remove_index(i);
                Ok(Reply::Ok)
            }
            Request::SetTitle { id, title } => {
                let i = self.owned_index(client, id)?;
                check_title(title)?;
                self.windows[i].title = String::from(title);
                self.damage.add(self.windows[i].title_rect());
                Ok(Reply::Ok)
            }
            Request::Move { id, x, y } => {
                let i = self.owned_index(client, id)?;
                if !self.pos_ok(x, y, self.windows[i].sw()) {
                    return Err(WmError::OffScreen);
                }
                self.set_pos(i, x, y);
                Ok(Reply::Ok)
            }
        }
    }

    /// Creates a window, places it (cascaded), raises it and gives it the focus.
    pub fn create(
        &mut self,
        client: ClientId,
        w: u32,
        h: u32,
        title: &str,
    ) -> Result<WindowId, WmError> {
        check_size(w, h)?;
        check_title(title)?;
        if self.windows.len() >= MAX_WINDOWS
            || self.windows.iter().filter(|x| x.owner == client).count() >= MAX_PER_CLIENT
        {
            return Err(WmError::TooManyWindows);
        }
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or(WmError::TooManyWindows)?;
        let surface = new_surface(w, h)?;
        let step = (self.created % 8) as i32 * 24;
        self.created = self.created.wrapping_add(1);
        let (x, y) = self.clamp_pos(8 + step as i64, 8 + step as i64, w);
        self.windows.push(Window {
            id,
            owner: client,
            x,
            y,
            surface,
            title: String::from(title),
        });
        let frame = self.windows[self.windows.len() - 1].frame();
        self.damage.add(frame);
        self.queue_mut(client);
        self.set_focus(Some(id));
        Ok(id)
    }

    fn resize(&mut self, client: ClientId, id: WindowId, w: u32, h: u32) -> Result<(), WmError> {
        let i = self.owned_index(client, id)?;
        check_size(w, h)?;
        let surface = new_surface(w, h)?;
        let old = self.windows[i].frame();
        self.windows[i].surface = surface;
        // A narrower window must keep its title bar reachable at the old origin.
        let (x, y) = self.clamp_pos(self.windows[i].x as i64, self.windows[i].y as i64, w);
        self.windows[i].x = x;
        self.windows[i].y = y;
        let new = self.windows[i].frame();
        self.damage.add(old);
        self.damage.add(new);
        Ok(())
    }

    fn client_damage(
        &mut self,
        client: ClientId,
        id: WindowId,
        raw: (u32, u32, u32, u32),
    ) -> Result<(), WmError> {
        let i = self.owned_index(client, id)?;
        let (x, y, w, h) = raw;
        let (sw, sh) = (self.windows[i].sw() as u64, self.windows[i].sh() as u64);
        if x as u64 + w as u64 > sw || y as u64 + h as u64 > sh {
            return Err(WmError::BadRect);
        }
        if w == 0 || h == 0 {
            return Ok(());
        }
        let c = self.windows[i].client_rect();
        // In range: x,y,w,h are inside the surface, whose size is at most MAX_DIM.
        if let Some(r) = c.translated(x as i32, y as i32) {
            self.damage.add(Rect::new(r.x, r.y, w, h));
        }
        Ok(())
    }

    /// The pixel surface of a window, for its owner only.
    pub fn surface_mut(
        &mut self,
        client: ClientId,
        id: WindowId,
    ) -> Result<&mut Canvas<Vec<u32>>, WmError> {
        let i = self.owned_index(client, id)?;
        Ok(&mut self.windows[i].surface)
    }

    /// Removes every window of a client (it exited or its endpoint closed) and its event queue.
    pub fn disconnect(&mut self, client: ClientId) {
        while let Some(i) = self.windows.iter().position(|w| w.owner == client) {
            self.remove_index(i);
        }
        self.queues.retain(|q| q.client != client);
    }

    fn remove_index(&mut self, i: usize) {
        let w = self.windows.remove(i);
        self.damage.add(w.frame());
        match self.grab {
            Some(Grab::Move { id, .. } | Grab::Client { id }) if id == w.id => self.grab = None,
            _ => {}
        }
        if self.focus == Some(w.id) {
            self.focus = None;
            let top = self.windows.last().map(|t| t.id);
            self.set_focus(top);
        }
    }

    fn raise_index(&mut self, i: usize) {
        let w = self.windows.remove(i);
        self.damage.add(w.frame());
        self.windows.push(w);
    }

    fn set_focus(&mut self, new: Option<WindowId>) {
        if self.focus == new {
            return;
        }
        if let Some(old) = self.focus.take()
            && let Some(i) = self.index(old)
        {
            let owner = self.windows[i].owner;
            self.damage.add(self.windows[i].title_rect());
            self.push_event(
                owner,
                Event::Focus {
                    id: old,
                    gained: false,
                },
            );
        }
        if let Some(id) = new
            && let Some(i) = self.index(id)
        {
            self.focus = Some(id);
            let owner = self.windows[i].owner;
            self.damage.add(self.windows[i].title_rect());
            self.push_event(owner, Event::Focus { id, gained: true });
        }
    }

    /// A window's title bar must stay reachable: at least the close-box width on screen
    /// horizontally and the whole title bar vertically.
    fn pos_ok(&self, x: i32, y: i32, sw: u32) -> bool {
        let keep = sw.min(CLOSE_W) as i64;
        let (x, y) = (x as i64, y as i64);
        x >= keep - sw as i64
            && x <= self.screen.w as i64 - keep
            && y >= 0
            && y <= self.screen.h as i64 - TITLE_H as i64
    }

    /// Nearest position to (x, y) for a window of surface width `sw` that satisfies `pos_ok`.
    fn clamp_pos(&self, x: i64, y: i64, sw: u32) -> (i32, i32) {
        let keep = sw.min(CLOSE_W) as i64;
        let nx = x.clamp(keep - sw as i64, self.screen.w as i64 - keep);
        let ny = y.clamp(0, self.screen.h as i64 - TITLE_H as i64);
        // Both are inside the screen-sized range, so they fit in i32.
        (nx as i32, ny as i32)
    }

    fn set_pos(&mut self, i: usize, x: i32, y: i32) {
        if self.windows[i].x == x && self.windows[i].y == y {
            return;
        }
        self.damage.add(self.windows[i].frame());
        self.windows[i].x = x;
        self.windows[i].y = y;
        self.damage.add(self.windows[i].frame());
    }

    fn queue_mut(&mut self, client: ClientId) -> &mut Queue {
        if let Some(i) = self.queues.iter().position(|q| q.client == client) {
            return &mut self.queues[i];
        }
        self.queues.push(Queue {
            client,
            events: VecDeque::new(),
            dropped: 0,
        });
        let n = self.queues.len() - 1;
        &mut self.queues[n]
    }

    fn push_event(&mut self, client: ClientId, ev: Event) {
        let q = self.queue_mut(client);
        // Coalesce consecutive pointer moves for the same window: only the latest position matters.
        if let Event::Pointer {
            id,
            kind: PointerKind::Move,
            ..
        } = ev
            && let Some(last) = q.events.back_mut()
            && let Event::Pointer {
                id: lid,
                kind: PointerKind::Move,
                ..
            } = *last
            && lid == id
        {
            *last = ev;
            return;
        }
        if q.events.len() >= MAX_QUEUE {
            q.dropped = q.dropped.saturating_add(1);
            return;
        }
        q.events.push_back(ev);
    }

    /// Next pending event for `client`.
    pub fn pop_event(&mut self, client: ClientId) -> Option<Event> {
        let i = self.queues.iter().position(|q| q.client == client)?;
        self.queues[i].events.pop_front()
    }

    /// Events lost to a full queue since the client connected.
    pub fn dropped_events(&self, client: ClientId) -> u32 {
        self.queues
            .iter()
            .find(|q| q.client == client)
            .map_or(0, |q| q.dropped)
    }

    /// Keyboard input goes to the focused window's owner only. Returns false when nothing has focus.
    pub fn key(&mut self, key: KeyCode, mods: u8, pressed: bool) -> bool {
        let Some(id) = self.focus else { return false };
        let Some(i) = self.index(id) else {
            return false;
        };
        let owner = self.windows[i].owner;
        self.push_event(
            owner,
            Event::Key {
                id,
                key,
                mods,
                pressed,
            },
        );
        true
    }

    fn hit(&self, x: i32, y: i32) -> Option<(usize, Part)> {
        let i = self
            .windows
            .iter()
            .rposition(|w| w.frame().contains_point(x, y))?;
        let w = &self.windows[i];
        let part = if w.close_rect().contains_point(x, y) {
            Part::Close
        } else if w.title_rect().contains_point(x, y) {
            Part::Title
        } else {
            Part::Client
        };
        Some((i, part))
    }

    /// The topmost window under a screen point.
    pub fn window_at(&self, x: i32, y: i32) -> Option<(WindowId, Part)> {
        self.hit(x, y).map(|(i, p)| (self.windows[i].id, p))
    }

    fn damage_cursor(&mut self) {
        self.damage
            .add(Rect::new(self.ptr.0, self.ptr.1, CURSOR_BOX, CURSOR_BOX));
    }

    fn send_pointer(&mut self, i: usize, kind: PointerKind, buttons: u8) {
        let w = &self.windows[i];
        let c = w.client_rect();
        let lx = (self.ptr.0 as i64 - c.left()).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        let ly = (self.ptr.1 as i64 - c.top()).clamp(i32::MIN as i64, i32::MAX as i64) as i32;
        let (id, owner) = (w.id, w.owner);
        self.push_event(
            owner,
            Event::Pointer {
                id,
                kind,
                x: lx,
                y: ly,
                buttons,
            },
        );
    }

    /// Absolute pointer position (clamped to the screen) and the full button mask.
    ///
    /// A press raises and focuses the window under the pointer; a press on a title bar starts a
    /// drag, a press in a client area captures the pointer for that window until all buttons are up.
    pub fn pointer(&mut self, x: i32, y: i32, buttons: u8) {
        let buttons = buttons & BTN_ALL;
        self.damage_cursor();
        self.ptr = (
            x.clamp(0, self.screen.w as i32 - 1),
            y.clamp(0, self.screen.h as i32 - 1),
        );
        self.damage_cursor();
        let pressed = buttons & !self.buttons;
        let released = self.buttons & !buttons;
        self.buttons = buttons;

        if let Some(g) = self.grab {
            match g {
                Grab::Move { id, dx, dy } => {
                    if let Some(i) = self.index(id) {
                        let sw = self.windows[i].sw();
                        let (nx, ny) = self.clamp_pos(
                            self.ptr.0 as i64 - dx as i64,
                            self.ptr.1 as i64 - dy as i64,
                            sw,
                        );
                        self.set_pos(i, nx, ny);
                    }
                }
                Grab::Client { id } => {
                    if let Some(i) = self.index(id) {
                        if pressed != 0 {
                            self.send_pointer(i, PointerKind::Down, buttons);
                        }
                        if released != 0 {
                            self.send_pointer(i, PointerKind::Up, buttons);
                        }
                        if pressed == 0 && released == 0 {
                            self.send_pointer(i, PointerKind::Move, buttons);
                        }
                    }
                }
            }
            if buttons == 0 {
                self.grab = None;
            }
            return;
        }

        let target = self.hit(self.ptr.0, self.ptr.1);
        if pressed != 0 {
            let Some((i, part)) = target else { return };
            let id = self.windows[i].id;
            match part {
                Part::Close => {
                    self.set_focus(Some(id));
                    self.raise_top(id);
                    let owner = self.windows[self.windows.len() - 1].owner;
                    self.push_event(owner, Event::CloseRequested { id });
                }
                Part::Title => {
                    self.set_focus(Some(id));
                    let i = self.raise_top(id);
                    if pressed & 1 != 0 {
                        let (wx, wy) = (self.windows[i].x, self.windows[i].y);
                        self.grab = Some(Grab::Move {
                            id,
                            dx: self.ptr.0.saturating_sub(wx),
                            dy: self.ptr.1.saturating_sub(wy),
                        });
                    }
                }
                Part::Client => {
                    self.set_focus(Some(id));
                    let i = self.raise_top(id);
                    self.grab = Some(Grab::Client { id });
                    self.send_pointer(i, PointerKind::Down, buttons);
                }
            }
        } else if let Some((i, Part::Client)) = target {
            self.send_pointer(i, PointerKind::Move, buttons);
        }
    }

    /// Raises window `id` to the top and returns its (new) index.
    fn raise_top(&mut self, id: WindowId) -> usize {
        let i = self.index(id).expect("window exists");
        if i + 1 != self.windows.len() {
            self.raise_index(i);
        }
        self.windows.len() - 1
    }

    /// Repaints the damaged region into `fb` (which must match the screen size) and clears the
    /// damage. Returns the number of pixels repainted.
    pub fn render<S: AsRef<[u32]> + AsMut<[u32]>>(
        &mut self,
        fb: &mut Canvas<S>,
    ) -> Result<u64, WmError> {
        if fb.w as i64 != self.screen.w as i64 || fb.h as i64 != self.screen.h as i64 {
            return Err(WmError::BadSize);
        }
        let rects = self.damage.take();
        let mut n = 0;
        for r in &rects {
            self.paint(fb, r);
            n += r.area();
        }
        fb.reset_clip();
        Ok(n)
    }

    /// Marks the whole screen damaged (for example after the display was re-attached).
    pub fn damage_all(&mut self) {
        self.damage.add(self.screen);
    }

    fn paint<S: AsRef<[u32]> + AsMut<[u32]>>(&self, fb: &mut Canvas<S>, r: &Rect) {
        // r is inside the screen, whose size is at most MAX_SCREEN, so these casts are exact.
        fb.set_clip(r.x, r.y, r.w as i32, r.h as i32);
        fb.rect(r.x, r.y, r.w as i32, r.h as i32, DESKTOP);
        for w in &self.windows {
            if w.frame().intersect(r).is_none() {
                continue;
            }
            let active = self.focus == Some(w.id);
            let t = w.title_rect();
            fb.rect(
                t.x,
                t.y,
                t.w as i32,
                t.h as i32,
                if active { TITLE_ACTIVE } else { TITLE_IDLE },
            );
            let cols = (t.w.saturating_sub(CLOSE_W + 8) / 8) as usize;
            let shown: String = w.title.chars().take(cols).collect();
            fb.text(t.x + 4, t.y + 4, &shown, TITLE_TEXT, 1);
            let c = w.close_rect();
            if c.w == CLOSE_W {
                fb.rect(c.x, c.y, c.w as i32, c.h as i32, CLOSE_BG);
                fb.text(c.x + 4, c.y + 4, "x", TITLE_TEXT, 1);
            }
            let cr = w.client_rect();
            if let Some(vis) = cr.intersect(r) {
                for yy in vis.y as i64..vis.bottom() {
                    for xx in vis.x as i64..vis.right() {
                        // Inside the client rect, so the surface read is in bounds.
                        let (sx, sy) = ((xx - cr.left()) as i32, (yy - cr.top()) as i32);
                        if let Some(p) = w.surface.get(sx, sy) {
                            fb.put(xx as i32, yy as i32, p, 255);
                        }
                    }
                }
            }
        }
        gfx::cursor(fb, self.ptr.0, self.ptr.1);
    }
}

fn check_title(t: &str) -> Result<(), WmError> {
    if t.len() > MAX_TITLE || t.chars().any(char::is_control) {
        return Err(WmError::BadTitle);
    }
    Ok(())
}

fn check_size(w: u32, h: u32) -> Result<(), WmError> {
    if w == 0 || h == 0 || w > MAX_DIM || h > MAX_DIM || w as u64 * h as u64 > MAX_PIXELS {
        return Err(WmError::BadSize);
    }
    Ok(())
}

fn new_surface(w: u32, h: u32) -> Result<Canvas<Vec<u32>>, WmError> {
    let n = w as usize * h as usize;
    let mut px: Vec<u32> = Vec::new();
    px.try_reserve_exact(n).map_err(|_| WmError::NoMemory)?;
    px.resize(n, 0);
    Canvas::from_buffer(px, w as i32, h as i32, w as usize).map_err(|_| WmError::BadSize)
}
