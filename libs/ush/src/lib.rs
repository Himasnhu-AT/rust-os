//! Ferrite user-mode shell logic: parsing (via [fsh::parse::parse_strict]), expansion, redirects,
//! pipelines and the core utilities, written against the small [Sys] trait so the same code runs in
//! the EL0 `sh` program (over the file service) and in host tests (over [fsserver] directly).
//!
//! Honest limits, all enforced with explicit errors rather than approximations:
//! - Utilities are built-ins of this one program. A name that is not a built-in is "command not
//!   found"; real programs are started with `run NAME [ARG...]` / `bg NAME [ARG...]` (the kernel's
//!   built-in program set; at most [spawnargs::MAX_ARGS] arguments of [spawnargs::MAX_BYTES] bytes
//!   in all, and their output goes straight to the console).
//! - A pipeline runs its stages one after another; each stage's stdout is collected in memory
//!   (at most [Shell::pipe_max] bytes, overflow is an error) and becomes the next stage's stdin.
//! - `<`, `>` and `>>` open real files (O_READ, O_TRUNC, O_APPEND). `2>`, `2>&1`, `&`, `$(..)`,
//!   variables and wildcards are errors; the only expansions are `$?` and `$!`.
//! - Reading command lines from the console is the job of the `sh` program (line editing is in the
//!   `lineedit` crate); this crate runs one line at a time, so scripts (`sh FILE`) and the
//!   interactive shell behave the same.
//! - Error messages go to the console, never into a pipe.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

mod cmds;
pub mod path;

use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use fsh::parse::{self, Conn, Item, Pipeline, Redir, SegKind, SimpleCmd, Word};
use fsproto::wire::*;
use psinfo::PsEntry;

/// Negative errno, as in [fsproto::wire].
pub type E = i32;
pub type Res<T> = Result<T, E>;

pub const ESRCH: E = -3;
pub const ECHILD: E = -10;
pub const EAGAIN: E = -11;
pub const ENOMEM: E = -12;
pub const EFAULT: E = -14;
pub const ERANGE: E = -34;
pub const ETIMEDOUT: E = -110;

/// Text for an error code (the file service's codes plus the kernel's process errors).
pub fn errmsg(e: E) -> &'static str {
    match e {
        ESRCH => "no such process",
        ECHILD => "no child processes",
        EAGAIN => "too many processes",
        ENOMEM => "out of memory",
        EFAULT => "bad address",
        ERANGE => "buffer too small",
        ETIMEDOUT => "timed out",
        _ => status_msg(e),
    }
}

/// Everything the shell needs from the system. The EL0 implementation talks to the file service and
/// the kernel; tests implement it over an in-process server.
pub trait Sys {
    type File;
    fn open(&mut self, path: &str, flags: u32) -> Res<Self::File>;
    /// Reads at an offset; 0 bytes means end of file.
    fn read(&mut self, f: &Self::File, off: u64, buf: &mut [u8]) -> Res<usize>;
    /// Writes all of data or fails.
    fn write(&mut self, f: &Self::File, off: u64, data: &[u8]) -> Res<usize>;
    fn close(&mut self, f: Self::File) -> Res<()>;
    fn stat(&mut self, path: &str) -> Res<StatInfo>;
    /// The index-th entry name of a directory (without . and ..), None past the end.
    fn read_dir(&mut self, path: &str, index: u32) -> Res<Option<String>>;
    fn mkdir(&mut self, path: &str) -> Res<()>;
    fn unlink(&mut self, path: &str) -> Res<()>;
    fn rmdir(&mut self, path: &str) -> Res<()>;
    fn rename(&mut self, from: &str, to: &str) -> Res<()>;
    /// Writes to the console (standard output and standard error).
    fn console(&mut self, bytes: &[u8]);
    /// Starts a built-in program with these arguments (already checked against the limits of
    /// [spawnargs]); returns its pid.
    fn spawn(&mut self, name: &str, args: &[String]) -> Res<u64>;
    /// The (uid, gid) the file service says this shell acts as.
    fn whoami(&mut self) -> Res<(u32, u32)>;
    /// Waits for any child: (pid, exit status). ECHILD when there is none.
    fn wait_any(&mut self) -> Res<(u64, i64)>;
    /// Kills a child this process started.
    fn kill(&mut self, pid: u64) -> Res<()>;
    fn ps(&mut self) -> Res<Vec<PsEntry>>;
    fn uptime_ms(&mut self) -> u64;
    fn sleep_ms(&mut self, ms: u64) -> Res<()>;
}

/// Size of one copy/read chunk.
pub(crate) const CHUNK: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
enum OutErr {
    PipeFull,
    Errno(E),
}

enum Dest<F> {
    Console,
    Pipe(Vec<u8>),
    File { f: F, off: u64 },
}

/// An expanded command: its words and its redirects (operator, target).
type Stage = (Vec<String>, Vec<(Redir, String)>);

/// Shell state that persists across lines.
pub struct Shell {
    pub cwd: String,
    /// Exit status of the last pipeline (`$?`).
    pub status: i32,
    /// Pid of the last `bg` job (`$!`).
    pub last_bg: Option<u64>,
    /// Set by `exit`.
    pub exit: Option<i32>,
    /// Largest amount of data held in memory for one pipe, redirected input or script.
    pub pipe_max: usize,
    /// Deepest nesting of `sh FILE`.
    pub max_depth: u32,
    pub(crate) children: Vec<u64>,
    reaped: Vec<(u64, i64)>,
    pub(crate) depth: u32,
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    pub fn new() -> Shell {
        Shell {
            cwd: String::from("/"),
            status: 0,
            last_bg: None,
            exit: None,
            pipe_max: 64 * 1024,
            max_depth: 4,
            children: Vec::new(),
            reaped: Vec::new(),
            depth: 0,
        }
    }

    /// Children started and not yet waited for.
    pub fn live_children(&self) -> usize {
        self.children.len()
    }

    fn err<S: Sys>(sys: &mut S, who: &str, msg: &str) {
        sys.console(format!("{who}: {msg}\n").as_bytes());
    }

    /// Runs a script: one command line per line; stops at `exit`. Returns the status of the last
    /// command (or the exit code).
    pub fn run_script<S: Sys>(&mut self, sys: &mut S, name: &str, text: &str) -> i32 {
        let mut status = self.status;
        for (n, line) in text.lines().enumerate() {
            status = self.run_line_at(sys, Some((name, n + 1)), line);
            if self.exit.is_some() {
                break;
            }
        }
        status
    }

    /// Runs one command line and returns its status (also stored in `self.status`).
    pub fn run_line<S: Sys>(&mut self, sys: &mut S, line: &str) -> i32 {
        self.run_line_at(sys, None, line)
    }

    fn run_line_at<S: Sys>(&mut self, sys: &mut S, at: Option<(&str, usize)>, line: &str) -> i32 {
        let items = match parse::parse_strict(line) {
            Ok(i) => i,
            Err(e) => {
                let loc = at.map(|(f, n)| format!("{f}:{n}: ")).unwrap_or_default();
                Self::err(sys, "sh", &format!("{loc}syntax error: {e}"));
                self.status = 2;
                return 2;
            }
        };
        self.run_items(sys, &items)
    }

    fn run_items<S: Sys>(&mut self, sys: &mut S, items: &[Item]) -> i32 {
        for (i, item) in items.iter().enumerate() {
            let run = match i.checked_sub(1).map(|p| items[p].conn) {
                None | Some(Conn::Semi) => true,
                Some(Conn::And) => self.status == 0,
                Some(Conn::Or) => self.status != 0,
            };
            if run {
                self.status = self.run_pipeline(sys, &item.pipe);
                if self.exit.is_some() {
                    break;
                }
            }
        }
        self.status
    }

    fn expand(&self, w: &Word) -> Result<String, String> {
        let mut out = String::new();
        for seg in &w.0 {
            if seg.kind == SegKind::Single {
                out.push_str(&seg.text);
                continue;
            }
            let plain = seg.kind == SegKind::Plain;
            let mut it = seg.text.chars();
            while let Some(c) = it.next() {
                match c {
                    '$' => match it.next() {
                        Some('?') => out.push_str(&self.status.to_string()),
                        Some('!') => match self.last_bg {
                            Some(p) => out.push_str(&p.to_string()),
                            None => return Err("$!: no background job has been started".into()),
                        },
                        other => {
                            let what: String = other.into_iter().collect();
                            return Err(format!(
                                "unsupported expansion '${what}' (only $? and $! exist; quote a literal $ with single quotes)"
                            ));
                        }
                    },
                    '*' | '?' | '[' if plain => {
                        return Err(format!(
                            "wildcard '{c}' is not supported (quote it to use it literally)"
                        ));
                    }
                    '(' | ')' if plain => {
                        return Err(format!(
                            "'{c}' is not supported (quote it to use it literally)"
                        ));
                    }
                    '`' => {
                        return Err("command substitution with backticks is not supported".into());
                    }
                    c => out.push(c),
                }
            }
        }
        Ok(out)
    }

    fn expand_cmd(&self, c: &SimpleCmd) -> Result<Stage, String> {
        let mut args = Vec::new();
        for w in &c.words {
            args.push(self.expand(w)?);
        }
        let mut redirs = Vec::new();
        for (r, w) in &c.redirs {
            match r {
                Redir::In | Redir::Out | Redir::Append => {}
                _ => {
                    return Err(
                        "redirecting standard error is not supported (errors go to the console)"
                            .into(),
                    );
                }
            }
            let target = self.expand(w.as_ref().ok_or("missing redirection target")?)?;
            if target.is_empty() {
                return Err("empty redirection target".into());
            }
            redirs.push((*r, target));
        }
        if args.is_empty() {
            return Err("a redirection needs a command".into());
        }
        if args[0].is_empty() {
            return Err("empty command name".into());
        }
        Ok((args, redirs))
    }

    fn run_pipeline<S: Sys>(&mut self, sys: &mut S, p: &Pipeline) -> i32 {
        // expand everything first: a bad word stops the whole pipeline before anything runs
        let mut stages = Vec::new();
        for c in &p.cmds {
            match self.expand_cmd(c) {
                Ok(s) => stages.push(s),
                Err(e) => {
                    Self::err(sys, "sh", &e);
                    return 2;
                }
            }
        }
        let mut stdin: Vec<u8> = Vec::new();
        let mut status = 0;
        let n = stages.len();
        for (i, (args, redirs)) in stages.into_iter().enumerate() {
            let (st, next) =
                self.run_stage(sys, &args, &redirs, core::mem::take(&mut stdin), i + 1 == n);
            status = st;
            stdin = next.unwrap_or_default();
            if self.exit.is_some() {
                break;
            }
        }
        status
    }

    /// Runs one stage. Returns its status and, if its stdout was collected for a pipe, that data.
    fn run_stage<S: Sys>(
        &mut self,
        sys: &mut S,
        args: &[String],
        redirs: &[(Redir, String)],
        mut stdin: Vec<u8>,
        last: bool,
    ) -> (i32, Option<Vec<u8>>) {
        let name = args[0].as_str();
        let mut dest: Dest<S::File> = if last {
            Dest::Console
        } else {
            Dest::Pipe(Vec::new())
        };
        // redirects in order; every output redirect creates/truncates its file even when a later one
        // replaces it as the destination
        for (r, target) in redirs {
            let path = match path::resolve(&self.cwd, target) {
                Ok(p) => p,
                Err(e) => {
                    Self::err(sys, "sh", &format!("{target}: {}", errmsg(e)));
                    return (1, None);
                }
            };
            if *r == Redir::In {
                match read_all(sys, &path, self.pipe_max) {
                    Ok(d) => stdin = d,
                    Err(e) => {
                        Self::err(sys, "sh", &format!("{target}: {}", e.text(self.pipe_max)));
                        return (1, None);
                    }
                }
                continue;
            }
            let flags = O_WRITE
                | O_CREATE
                | if *r == Redir::Append {
                    O_APPEND
                } else {
                    O_TRUNC
                };
            match sys.open(&path, flags) {
                Ok(f) => {
                    if let Dest::File { f: old, .. } =
                        core::mem::replace(&mut dest, Dest::File { f, off: 0 })
                    {
                        let _ = sys.close(old);
                    }
                }
                Err(e) => {
                    if let Dest::File { f: old, .. } = dest {
                        let _ = sys.close(old);
                    }
                    Self::err(sys, "sh", &format!("{target}: {}", errmsg(e)));
                    return (1, None);
                }
            }
        }
        let pipe_max = self.pipe_max;
        let mut cx = Cx {
            sys,
            sh: self,
            stdin: &stdin,
            dest,
            pipe_max,
            out_err: None,
        };
        let mut status = cmds::dispatch(&mut cx, name, &args[1..]);
        let Cx {
            sys, dest, out_err, ..
        } = cx;
        let mut collected = None;
        match dest {
            Dest::Console => {}
            Dest::Pipe(buf) => collected = Some(buf),
            Dest::File { f, .. } => {
                if let Err(e) = sys.close(f) {
                    Self::err(sys, name, &format!("closing output: {}", errmsg(e)));
                    status = 1;
                }
            }
        }
        match out_err {
            None => {}
            Some(OutErr::PipeFull) => {
                Self::err(
                    sys,
                    name,
                    &format!("output does not fit the pipe buffer ({pipe_max} bytes)"),
                );
                status = 1;
            }
            Some(OutErr::Errno(e)) => {
                Self::err(sys, name, &format!("write error: {}", errmsg(e)));
                status = 1;
            }
        }
        (status, collected)
    }

    /// Waits until the child `pid` has exited; other children that exit meanwhile are remembered.
    /// ESRCH if it is not a child of this shell.
    pub(crate) fn wait_for<S: Sys>(&mut self, sys: &mut S, pid: u64) -> Res<i64> {
        if let Some(i) = self.reaped.iter().position(|r| r.0 == pid) {
            return Ok(self.reaped.remove(i).1);
        }
        if !self.children.contains(&pid) {
            return Err(ESRCH);
        }
        loop {
            let (p, code) = sys.wait_any()?;
            self.children.retain(|c| *c != p);
            if p == pid {
                return Ok(code);
            }
            self.reaped.push((p, code));
        }
    }
}

pub(crate) enum ReadErr {
    Errno(E),
    TooBig,
    NotUtf8,
}

impl ReadErr {
    pub(crate) fn text(&self, max: usize) -> String {
        match self {
            ReadErr::Errno(e) => errmsg(*e).into(),
            ReadErr::TooBig => format!("larger than the {max}-byte limit"),
            ReadErr::NotUtf8 => "not valid UTF-8".into(),
        }
    }
}

/// Reads a whole file, failing if it is longer than max bytes.
pub(crate) fn read_all<S: Sys>(sys: &mut S, path: &str, max: usize) -> Result<Vec<u8>, ReadErr> {
    let f = sys.open(path, O_READ).map_err(ReadErr::Errno)?;
    let mut data = Vec::new();
    let mut buf = vec![0u8; CHUNK];
    let res = loop {
        match sys.read(&f, data.len() as u64, &mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if data.len() + n > max {
                    break Err(ReadErr::TooBig);
                }
                data.extend_from_slice(&buf[..n]);
            }
            Err(e) => break Err(ReadErr::Errno(e)),
        }
    };
    let closed = sys.close(f);
    res?;
    closed.map_err(ReadErr::Errno)?;
    Ok(data)
}

/// What a command sees: the system, the shell state, its standard input and its standard output.
pub struct Cx<'a, S: Sys> {
    pub sys: &'a mut S,
    pub sh: &'a mut Shell,
    pub stdin: &'a [u8],
    dest: Dest<S::File>,
    pipe_max: usize,
    out_err: Option<OutErr>,
}

impl<S: Sys> Cx<'_, S> {
    /// Writes to standard output. Returns false (and the command should stop) after a failure; the
    /// failure is reported once when the command ends.
    pub fn put(&mut self, b: &[u8]) -> bool {
        if self.out_err.is_some() {
            return false;
        }
        match &mut self.dest {
            Dest::Console => self.sys.console(b),
            Dest::Pipe(buf) => {
                if buf.len() + b.len() > self.pipe_max {
                    self.out_err = Some(OutErr::PipeFull);
                    return false;
                }
                buf.extend_from_slice(b);
            }
            Dest::File { f, off } => match self.sys.write(f, *off, b) {
                Ok(n) if n == b.len() => *off += n as u64,
                Ok(_) => {
                    self.out_err = Some(OutErr::Errno(EPROTO));
                    return false;
                }
                Err(e) => {
                    self.out_err = Some(OutErr::Errno(e));
                    return false;
                }
            },
        }
        true
    }

    pub fn put_str(&mut self, s: &str) -> bool {
        self.put(s.as_bytes())
    }

    /// Prints "who: msg" on the console.
    pub fn err(&mut self, who: &str, msg: &str) {
        Shell::err(self.sys, who, msg);
    }

    /// Prints "who: path: reason".
    pub fn err_path(&mut self, who: &str, path: &str, e: E) {
        self.err(who, &format!("{path}: {}", errmsg(e)));
    }
}
