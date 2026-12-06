//! Window protocol messages. Every decoder is strict: unknown opcodes, truncated or trailing bytes,
//! over-long, non-UTF-8 or control-character titles, invalid key codes and out-of-domain flag values
//! are errors, never panics or silent repairs. Integers are little-endian.

pub const MAX_MSG: usize = 128;
/// Longest window title in bytes.
pub const MAX_TITLE: usize = 48;

pub const MOD_SHIFT: u8 = 1;
pub const MOD_CTRL: u8 = 2;
pub const MOD_ALT: u8 = 4;
const MOD_ALL: u8 = 7;
/// Pointer button bits (left, right, middle).
pub const BTN_ALL: u8 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireError {
    BadOp,
    Truncated,
    Trailing,
    TooLong,
    /// Title is not UTF-8 or contains a control character.
    BadString,
    BadKey,
    /// A boolean byte other than 0 or 1, or a modifier/button mask with unknown bits.
    BadFlag,
    /// An enumeration byte with no meaning.
    BadValue,
    NoSpace,
}

/// Why the compositor refused a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WmError {
    NoSuchWindow = 1,
    /// The window belongs to another client.
    NotOwner = 2,
    BadSize = 3,
    /// Damage rectangle not inside the window surface.
    BadRect = 4,
    TooManyWindows = 5,
    NoMemory = 6,
    /// Requested position would leave the window's title bar off screen.
    OffScreen = 7,
    /// Title longer than `MAX_TITLE` or containing a control character.
    BadTitle = 8,
}

impl WmError {
    pub fn from_u8(v: u8) -> Result<Self, WireError> {
        Ok(match v {
            1 => WmError::NoSuchWindow,
            2 => WmError::NotOwner,
            3 => WmError::BadSize,
            4 => WmError::BadRect,
            5 => WmError::TooManyWindows,
            6 => WmError::NoMemory,
            7 => WmError::OffScreen,
            8 => WmError::BadTitle,
            _ => return Err(WireError::BadValue),
        })
    }
}

impl core::fmt::Display for WmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            WmError::NoSuchWindow => "no such window",
            WmError::NotOwner => "window belongs to another client",
            WmError::BadSize => "window size out of range",
            WmError::BadRect => "rectangle outside the window surface",
            WmError::TooManyWindows => "too many windows",
            WmError::NoMemory => "out of memory",
            WmError::OffScreen => "position leaves the title bar off screen",
            WmError::BadTitle => "title too long or contains a control character",
        })
    }
}

/// A keyboard key: a printable Unicode scalar or one of the named keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCode {
    /// Printable character (never a control character).
    Char(char),
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Tab,
    Enter,
    Escape,
}

const SPECIAL_BASE: u32 = 0x11_0000;

impl KeyCode {
    pub fn to_u32(self) -> Result<u32, WireError> {
        Ok(match self {
            KeyCode::Char(c) if c.is_control() => return Err(WireError::BadKey),
            KeyCode::Char(c) => c as u32,
            KeyCode::Backspace => SPECIAL_BASE,
            KeyCode::Delete => SPECIAL_BASE + 1,
            KeyCode::Left => SPECIAL_BASE + 2,
            KeyCode::Right => SPECIAL_BASE + 3,
            KeyCode::Up => SPECIAL_BASE + 4,
            KeyCode::Down => SPECIAL_BASE + 5,
            KeyCode::Home => SPECIAL_BASE + 6,
            KeyCode::End => SPECIAL_BASE + 7,
            KeyCode::Tab => SPECIAL_BASE + 8,
            KeyCode::Enter => SPECIAL_BASE + 9,
            KeyCode::Escape => SPECIAL_BASE + 10,
        })
    }

    pub fn from_u32(v: u32) -> Result<Self, WireError> {
        Ok(match v {
            SPECIAL_BASE => KeyCode::Backspace,
            0x11_0001 => KeyCode::Delete,
            0x11_0002 => KeyCode::Left,
            0x11_0003 => KeyCode::Right,
            0x11_0004 => KeyCode::Up,
            0x11_0005 => KeyCode::Down,
            0x11_0006 => KeyCode::Home,
            0x11_0007 => KeyCode::End,
            0x11_0008 => KeyCode::Tab,
            0x11_0009 => KeyCode::Enter,
            0x11_000a => KeyCode::Escape,
            _ => match char::from_u32(v) {
                Some(c) if !c.is_control() => KeyCode::Char(c),
                _ => return Err(WireError::BadKey),
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Move = 0,
    Down = 1,
    Up = 2,
}

/// Client to compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request<'a> {
    Create {
        w: u32,
        h: u32,
        title: &'a str,
    },
    Resize {
        id: u32,
        w: u32,
        h: u32,
    },
    /// Rectangle in surface coordinates that the client has redrawn.
    Damage {
        id: u32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    },
    Raise {
        id: u32,
    },
    Lower {
        id: u32,
    },
    Close {
        id: u32,
    },
    SetTitle {
        id: u32,
        title: &'a str,
    },
    Move {
        id: u32,
        x: i32,
        y: i32,
    },
}

/// Compositor to client, in answer to a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Ok,
    Created { id: u32 },
    Err(WmError),
}

/// Compositor to client, unsolicited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Key {
        id: u32,
        key: KeyCode,
        mods: u8,
        pressed: bool,
    },
    /// Coordinates are relative to the window's client area (may be negative while a button is held).
    Pointer {
        id: u32,
        kind: PointerKind,
        x: i32,
        y: i32,
        buttons: u8,
    },
    Focus {
        id: u32,
        gained: bool,
    },
    CloseRequested {
        id: u32,
    },
}

struct W<'b> {
    b: &'b mut [u8],
    n: usize,
}

impl W<'_> {
    fn put(&mut self, d: &[u8]) -> Result<(), WireError> {
        let end = self.n.checked_add(d.len()).ok_or(WireError::NoSpace)?;
        self.b
            .get_mut(self.n..end)
            .ok_or(WireError::NoSpace)?
            .copy_from_slice(d);
        self.n = end;
        Ok(())
    }
    fn u8(&mut self, v: u8) -> Result<(), WireError> {
        self.put(&[v])
    }
    fn u32(&mut self, v: u32) -> Result<(), WireError> {
        self.put(&v.to_le_bytes())
    }
    fn i32(&mut self, v: i32) -> Result<(), WireError> {
        self.put(&v.to_le_bytes())
    }
    fn title(&mut self, t: &str) -> Result<(), WireError> {
        check_title(t)?;
        self.u8(t.len() as u8)?; // <= MAX_TITLE < 256 after check_title
        self.put(t.as_bytes())
    }
}

struct Rd<'a> {
    b: &'a [u8],
    n: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], WireError> {
        let end = self.n.checked_add(len).ok_or(WireError::Truncated)?;
        let s = self.b.get(self.n..end).ok_or(WireError::Truncated)?;
        self.n = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, WireError> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, WireError> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn i32(&mut self) -> Result<i32, WireError> {
        Ok(self.u32()? as i32)
    }
    fn bool(&mut self) -> Result<bool, WireError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(WireError::BadFlag),
        }
    }
    fn title(&mut self) -> Result<&'a str, WireError> {
        let len = self.u8()? as usize;
        if len > MAX_TITLE {
            return Err(WireError::TooLong);
        }
        let s = core::str::from_utf8(self.take(len)?).map_err(|_| WireError::BadString)?;
        check_title(s)?;
        Ok(s)
    }
    fn finish(&self) -> Result<(), WireError> {
        if self.n == self.b.len() {
            Ok(())
        } else {
            Err(WireError::Trailing)
        }
    }
}

fn check_title(t: &str) -> Result<(), WireError> {
    if t.len() > MAX_TITLE {
        return Err(WireError::TooLong);
    }
    if t.chars().any(char::is_control) {
        return Err(WireError::BadString);
    }
    Ok(())
}

fn check_mask(v: u8, all: u8) -> Result<u8, WireError> {
    if v & !all != 0 {
        Err(WireError::BadFlag)
    } else {
        Ok(v)
    }
}

impl<'a> Request<'a> {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, WireError> {
        let mut w = W { b: out, n: 0 };
        match *self {
            Request::Create { w: cw, h, title } => {
                w.u8(1)?;
                w.u32(cw)?;
                w.u32(h)?;
                w.title(title)?;
            }
            Request::Resize { id, w: nw, h } => {
                w.u8(2)?;
                w.u32(id)?;
                w.u32(nw)?;
                w.u32(h)?;
            }
            Request::Damage { id, x, y, w: dw, h } => {
                w.u8(3)?;
                for v in [id, x, y, dw, h] {
                    w.u32(v)?;
                }
            }
            Request::Raise { id } => {
                w.u8(4)?;
                w.u32(id)?;
            }
            Request::Lower { id } => {
                w.u8(5)?;
                w.u32(id)?;
            }
            Request::Close { id } => {
                w.u8(6)?;
                w.u32(id)?;
            }
            Request::SetTitle { id, title } => {
                w.u8(7)?;
                w.u32(id)?;
                w.title(title)?;
            }
            Request::Move { id, x, y } => {
                w.u8(8)?;
                w.u32(id)?;
                w.i32(x)?;
                w.i32(y)?;
            }
        }
        Ok(w.n)
    }

    pub fn decode(b: &'a [u8]) -> Result<Self, WireError> {
        let mut r = Rd { b, n: 0 };
        let m = match r.u8()? {
            1 => Request::Create {
                w: r.u32()?,
                h: r.u32()?,
                title: r.title()?,
            },
            2 => Request::Resize {
                id: r.u32()?,
                w: r.u32()?,
                h: r.u32()?,
            },
            3 => Request::Damage {
                id: r.u32()?,
                x: r.u32()?,
                y: r.u32()?,
                w: r.u32()?,
                h: r.u32()?,
            },
            4 => Request::Raise { id: r.u32()? },
            5 => Request::Lower { id: r.u32()? },
            6 => Request::Close { id: r.u32()? },
            7 => Request::SetTitle {
                id: r.u32()?,
                title: r.title()?,
            },
            8 => Request::Move {
                id: r.u32()?,
                x: r.i32()?,
                y: r.i32()?,
            },
            _ => return Err(WireError::BadOp),
        };
        r.finish()?;
        Ok(m)
    }
}

impl Reply {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, WireError> {
        let mut w = W { b: out, n: 0 };
        match *self {
            Reply::Ok => w.u8(0x80)?,
            Reply::Created { id } => {
                w.u8(0x81)?;
                w.u32(id)?;
            }
            Reply::Err(e) => {
                w.u8(0x82)?;
                w.u8(e as u8)?;
            }
        }
        Ok(w.n)
    }

    pub fn decode(b: &[u8]) -> Result<Self, WireError> {
        let mut r = Rd { b, n: 0 };
        let m = match r.u8()? {
            0x80 => Reply::Ok,
            0x81 => Reply::Created { id: r.u32()? },
            0x82 => Reply::Err(WmError::from_u8(r.u8()?)?),
            _ => return Err(WireError::BadOp),
        };
        r.finish()?;
        Ok(m)
    }
}

impl Event {
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, WireError> {
        let mut w = W { b: out, n: 0 };
        match *self {
            Event::Key {
                id,
                key,
                mods,
                pressed,
            } => {
                check_mask(mods, MOD_ALL)?;
                w.u8(0x90)?;
                w.u32(id)?;
                w.u32(key.to_u32()?)?;
                w.u8(mods)?;
                w.u8(pressed as u8)?;
            }
            Event::Pointer {
                id,
                kind,
                x,
                y,
                buttons,
            } => {
                check_mask(buttons, BTN_ALL)?;
                w.u8(0x91)?;
                w.u32(id)?;
                w.u8(kind as u8)?;
                w.i32(x)?;
                w.i32(y)?;
                w.u8(buttons)?;
            }
            Event::Focus { id, gained } => {
                w.u8(0x92)?;
                w.u32(id)?;
                w.u8(gained as u8)?;
            }
            Event::CloseRequested { id } => {
                w.u8(0x93)?;
                w.u32(id)?;
            }
        }
        Ok(w.n)
    }

    pub fn decode(b: &[u8]) -> Result<Self, WireError> {
        let mut r = Rd { b, n: 0 };
        let m = match r.u8()? {
            0x90 => Event::Key {
                id: r.u32()?,
                key: KeyCode::from_u32(r.u32()?)?,
                mods: check_mask(r.u8()?, MOD_ALL)?,
                pressed: r.bool()?,
            },
            0x91 => Event::Pointer {
                id: r.u32()?,
                kind: match r.u8()? {
                    0 => PointerKind::Move,
                    1 => PointerKind::Down,
                    2 => PointerKind::Up,
                    _ => return Err(WireError::BadValue),
                },
                x: r.i32()?,
                y: r.i32()?,
                buttons: check_mask(r.u8()?, BTN_ALL)?,
            },
            0x92 => Event::Focus {
                id: r.u32()?,
                gained: r.bool()?,
            },
            0x93 => Event::CloseRequested { id: r.u32()? },
            _ => return Err(WireError::BadOp),
        };
        r.finish()?;
        Ok(m)
    }
}
