//! The Terminal's session: the shell acting as the signed-in user, and the key handling behind the
//! Terminal window (line editing, history, completion, running a command line).
//!
//! The kernel owns the hardware and the desktop; this crate owns what happens between a typed key
//! and the text in the scrollback, so it is tested on the host: who the shell acts as, which files
//! that user may touch, what the prompt says, and that a session leaves nothing behind for the
//! next user.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};
use authd::userdb::UserDb;
use deskui::{Key, Mods, TermBuf};
use fsh::vfs::Vfs;
use fsh::{Host, Shell};
use perm::Cred;

/// Longest command line that can be typed.
pub const MAX_INPUT: usize = 400;

/// What a key press asks of the desktop beyond changing the terminal text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    None,
    /// The shell ended (`exit` or `logout`): the session is over.
    Logout,
}

/// The shell of one signed-in user.
pub struct Terminal {
    shell: Shell,
    hist_pos: Option<usize>,
}

/// The file system as the system boots it: the default tree, with the accounts of `db` installed
/// (passwd, group, 0600 shadow owned by the login service, a private home for every account that
/// can sign in).
pub fn boot_vfs(db: &UserDb) -> Result<Vfs, fsh::vfs::Errno> {
    let mut shell = Shell::new();
    let homes: Vec<(String, u32, u32)> = db
        .users()
        .iter()
        .filter(|u| u.hash.is_some() && u.home != "/" && u.home != "/root")
        .map(|u| (u.home.clone(), u.uid, u.gid))
        .collect();
    let owner = db.user("authd").map(|u| (u.uid, u.gid)).unwrap_or((0, 0));
    shell.install_accounts(
        &db.to_passwd(),
        &db.to_group(),
        &db.to_shadow(),
        owner,
        &homes,
    )?;
    Ok(core::mem::replace(&mut shell.vfs, Vfs::new()))
}

impl Terminal {
    /// Starts `name`'s shell on the shared file system, in their home directory.
    pub fn open(vfs: Vfs, name: &str, cred: Cred, home: &str) -> Terminal {
        let mut shell = Shell::new();
        shell.vfs = vfs;
        shell.sign_in(name, cred, home);
        Terminal {
            shell,
            hist_pos: None,
        }
    }

    /// Ends the session and hands the file system back for the next one. The credential is
    /// dropped with the shell; the next `open` starts from clean state.
    pub fn close(mut self) -> Vfs {
        self.shell.sign_out();
        core::mem::replace(&mut self.shell.vfs, Vfs::new())
    }

    pub fn shell(&self) -> &Shell {
        &self.shell
    }

    pub fn shell_mut(&mut self) -> &mut Shell {
        &mut self.shell
    }

    pub fn prompt(&self) -> String {
        self.shell.prompt()
    }

    /// Sets the prompt of `term` to the shell's.
    pub fn sync(&self, term: &mut TermBuf) {
        term.prompt = self.shell.prompt();
    }

    /// The greeting printed when the session starts.
    pub fn greeting(&self, version: &str) -> String {
        format!(
            "Ferrite OS {version} - fsh with {} commands. Type 'help'.",
            fsh::command_names().len()
        )
    }

    /// Handles one key press for the Terminal whose text is `term` (`cols` characters wide). `host`
    /// is what commands see of the machine.
    pub fn key(
        &mut self,
        term: &mut TermBuf,
        cols: usize,
        key: Key,
        mods: Mods,
        host: &mut dyn Host,
    ) -> Effect {
        let mut effect = Effect::None;
        match key {
            Key::Enter => {
                let cmd = core::mem::take(&mut term.input);
                self.hist_pos = None;
                let prompt = self.shell.prompt();
                term.push_text(&format!("{prompt}{cmd}"), false, cols);
                effect = self.run(term, cols, &cmd, host);
            }
            Key::Backspace => {
                term.input.pop();
            }
            Key::Tab => self.complete(term, cols),
            Key::Up => self.history(term, true),
            Key::Down => self.history(term, false),
            Key::Escape => {}
            Key::Left | Key::Right | Key::Home | Key::End | Key::Delete => {}
            Key::PageUp | Key::PageDown => {}
            Key::Char(c) if mods.ctrl => match c.to_ascii_lowercase() {
                'l' => term.clear(),
                'c' => {
                    let line = format!("{}{}^C", self.shell.prompt(), term.input);
                    term.push_text(&line, false, cols);
                    term.input.clear();
                }
                'u' => term.input.clear(),
                _ => {}
            },
            Key::Char(c) => {
                if !c.is_control() && term.input.len() < MAX_INPUT {
                    term.input.push(c);
                }
            }
        }
        self.sync(term);
        effect
    }

    fn history(&mut self, term: &mut TermBuf, up: bool) {
        let n = self.shell.history.len();
        if n == 0 {
            return;
        }
        let pos = match (self.hist_pos, up) {
            (None, true) => Some(n - 1),
            (Some(p), true) => Some(p.saturating_sub(1)),
            (Some(p), false) if p + 1 < n => Some(p + 1),
            _ => None,
        };
        self.hist_pos = pos;
        term.input = pos
            .map(|p| self.shell.history[p].clone())
            .unwrap_or_default();
    }

    fn complete(&mut self, term: &mut TermBuf, cols: usize) {
        let (start, cands) = self.shell.complete(&term.input);
        match cands.len() {
            0 => {}
            1 => {
                term.input.truncate(start);
                term.input.push_str(&cands[0]);
                if !cands[0].ends_with('/') {
                    term.input.push(' ');
                }
            }
            _ => {
                // extend to the longest common prefix, then list the candidates
                let first: Vec<char> = cands[0].chars().collect();
                let mut common = first.len();
                for c in &cands[1..] {
                    common = common.min(
                        first
                            .iter()
                            .zip(c.chars())
                            .take_while(|(a, b)| **a == *b)
                            .count(),
                    );
                }
                let prefix: String = first[..common].iter().collect();
                let listing = cands.join("  ");
                let line = format!("{}{}", self.shell.prompt(), term.input);
                term.push_text(&line, false, cols);
                term.push_text(&listing, false, cols);
                term.input.truncate(start);
                term.input.push_str(&prefix);
            }
        }
    }

    fn run(&mut self, term: &mut TermBuf, cols: usize, cmd: &str, host: &mut dyn Host) -> Effect {
        if cmd.trim().is_empty() {
            return Effect::None;
        }
        self.shell.env.insert("COLUMNS".into(), format!("{cols}"));
        let out = self.shell.exec_line(host, cmd);
        if out.clear {
            term.clear();
        }
        let (o, e) = (
            String::from_utf8_lossy(&out.out).into_owned(),
            String::from_utf8_lossy(&out.err).into_owned(),
        );
        if !o.is_empty() {
            term.push_text(o.strip_suffix('\n').unwrap_or(&o), false, cols);
        }
        if !e.is_empty() {
            term.push_text(e.strip_suffix('\n').unwrap_or(&e), true, cols);
        }
        if out.exit.is_some() {
            Effect::Logout
        } else {
            Effect::None
        }
    }
}
