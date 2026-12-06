//! Ferrite shell: parser, expansion, pipelines and 100+ coreutils-style commands over an in-memory VFS.
//! Pure safe Rust, no_std, unit-tested on the host.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![allow(
    clippy::too_many_arguments,
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::unnecessary_sort_by,
    clippy::ptr_arg,
    clippy::option_map_unit_fn,
    clippy::manual_is_multiple_of,
    clippy::useless_vec,
    clippy::if_same_then_else
)]

extern crate alloc;

#[macro_use]
mod opts;
mod cmds_fs;
mod cmds_sys;
mod cmds_text;
pub mod parse;
pub mod regex;
pub mod util;

use alloc::{
    collections::BTreeMap,
    format,
    string::{String, ToString},
    vec::Vec,
};
use parse::{Conn, Pipeline, Redir, SegKind, Word};
use util::{GlobChar, glob_match};
use vfs::{Errno, Vfs};

pub use vfs;

pub struct MemInfo {
    pub total_kib: u64,
    pub free_kib: u64,
    pub heap_used_kib: u64,
    pub heap_total_kib: u64,
}

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: u32,
    pub name: String,
    pub state: char,
    pub mem_kib: u64,
}

/// Everything the shell needs from the kernel.
pub trait Host {
    fn uptime_ms(&self) -> u64;
    fn unix_time(&self) -> u64;
    fn mem(&self) -> MemInfo;
    fn screen(&self) -> (u32, u32);
    fn kernel_log(&self) -> Vec<String>;
    fn processes(&self) -> Vec<Proc>;
    fn kill(&mut self, pid: u32) -> bool;
    fn power(&mut self, reboot: bool);
    fn sleep_ms(&mut self, ms: u64);
    /// Starts a built-in user-mode demo program (EL0) and returns its pid.
    fn spawn_demo(&mut self, _name: &str) -> Result<u32, String> {
        Err("user programs are not supported by this host".into())
    }
}

/// Standard streams of one command.
pub struct Io {
    pub stdin: Vec<u8>,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    /// True when stdout is the terminal (affects ls column layout).
    pub tty: bool,
}

impl Io {
    pub fn new(stdin: Vec<u8>, tty: bool) -> Io {
        Io {
            stdin,
            out: Vec::new(),
            err: Vec::new(),
            tty,
        }
    }
    pub fn put(&mut self, s: &str) {
        self.out.extend_from_slice(s.as_bytes());
    }
    pub fn line(&mut self, s: &str) {
        self.put(s);
        self.out.push(b'\n');
    }
    pub fn error(&mut self, cmd: &str, msg: &str) {
        self.err
            .extend_from_slice(format!("{cmd}: {msg}\n").as_bytes());
    }
}

pub type CmdFn = fn(&mut Shell, &mut dyn Host, &[String], &mut Io) -> i32;

pub struct Outcome {
    pub out: Vec<u8>,
    pub err: Vec<u8>,
    pub clear: bool,
    pub exit: Option<i32>,
}

pub struct Shell {
    pub vfs: Vfs,
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, String>,
    pub history: Vec<String>,
    pub status: i32,
    pub uid: u32,
    pub gid: u32,
    pub clear: bool,
    pub exit: Option<i32>,
    depth: u32,
    pending_err: Vec<u8>,
}

pub fn lookup(name: &str) -> Option<CmdFn> {
    cmds_fs::TABLE
        .iter()
        .chain(cmds_text::TABLE)
        .chain(cmds_sys::TABLE)
        .find(|(n, _)| *n == name)
        .map(|(_, f)| *f)
}

pub fn command_names() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = cmds_fs::TABLE
        .iter()
        .chain(cmds_text::TABLE)
        .chain(cmds_sys::TABLE)
        .map(|(n, _)| *n)
        .collect();
    v.sort_unstable();
    v
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    pub fn new() -> Shell {
        let mut sh = Shell {
            vfs: Vfs::new(),
            cwd: "/home/root".into(),
            env: BTreeMap::new(),
            aliases: BTreeMap::new(),
            history: Vec::new(),
            status: 0,
            uid: 0,
            gid: 0,
            clear: false,
            exit: None,
            depth: 0,
            pending_err: Vec::new(),
        };
        for (k, v) in [
            ("HOME", "/home/root"),
            ("USER", "root"),
            ("LOGNAME", "root"),
            ("SHELL", "/bin/fsh"),
            ("PATH", "/bin:/usr/bin"),
            ("HOSTNAME", "ferrite"),
            ("TERM", "ferrite"),
            ("PWD", "/home/root"),
            ("COLUMNS", "80"),
            ("LANG", "C.UTF-8"),
        ] {
            sh.env.insert(k.into(), v.into());
        }
        sh.populate();
        sh.default_aliases();
        sh
    }

    fn default_aliases(&mut self) {
        self.aliases.clear();
        self.aliases.insert("ll".into(), "ls -l".into());
        self.aliases.insert("la".into(), "ls -a".into());
    }

    /// Replaces the built-in /etc/passwd and /etc/group with the system's accounts and creates the
    /// home directories (owned by their users). `shadow` is installed as /etc/shadow, mode 0600,
    /// owned by `shadow_owner`. Done as the trusted kernel: call it before [`Shell::sign_in`].
    pub fn install_accounts(
        &mut self,
        passwd: &str,
        group: &str,
        shadow: &str,
        shadow_owner: (u32, u32),
        homes: &[(String, u32, u32)],
    ) -> Result<(), Errno> {
        self.vfs.cred = None;
        let v = &mut self.vfs;
        for (path, text, mode) in [
            ("/etc/passwd", passwd, 0o644),
            ("/etc/group", group, 0o644),
            ("/etc/shadow", shadow, 0o600),
        ] {
            v.write_file("/", path, text.as_bytes(), false)?;
            v.chmod("/", path, mode)?;
        }
        v.chown(
            "/",
            "/etc/shadow",
            Some(shadow_owner.0),
            Some(shadow_owner.1),
        )?;
        for (home, uid, gid) in homes {
            v.mkdir_p("/", home, 0o755)?;
            v.chown("/", home, Some(*uid), Some(*gid))?;
            // a home is private: other users (also members of the same group) cannot list or enter it
            v.chmod("/", home, 0o700)?;
        }
        Ok(())
    }

    /// Starts a session for a signed-in user: the shell acts with `cred` from now on (every file
    /// operation is permission-checked as that user), starts in `home`, and has the user's
    /// environment, a fresh history and the default aliases. Nothing of a previous session
    /// (history, aliases, variables, working directory) is kept.
    pub fn sign_in(&mut self, name: &str, cred: perm::Cred, home: &str) {
        self.uid = cred.uid();
        self.gid = cred.gid();
        self.vfs.cred = Some(cred);
        self.cwd = home.into();
        self.history.clear();
        self.status = 0;
        self.clear = false;
        self.exit = None;
        self.default_aliases();
        for (k, v) in [
            ("HOME", home),
            ("USER", name),
            ("LOGNAME", name),
            ("PWD", home),
        ] {
            self.env.insert(k.into(), v.into());
        }
        for k in self.env.keys().cloned().collect::<Vec<_>>() {
            if !matches!(
                k.as_str(),
                "HOME"
                    | "USER"
                    | "LOGNAME"
                    | "PWD"
                    | "SHELL"
                    | "PATH"
                    | "HOSTNAME"
                    | "TERM"
                    | "COLUMNS"
                    | "LANG"
            ) {
                self.env.remove(&k);
            }
        }
    }

    /// Ends the session: back to the trusted state (no credential) and root's defaults, so a
    /// shell that is kept around cannot act as the user any more.
    pub fn sign_out(&mut self) {
        self.vfs.cred = None;
        self.uid = 0;
        self.gid = 0;
        self.history.clear();
        self.cwd = "/".into();
    }

    fn populate(&mut self) {
        let v = &mut self.vfs;
        for d in [
            "/bin",
            "/usr/bin",
            "/etc",
            "/home/root",
            "/home/user",
            "/tmp",
            "/var/log",
            "/dev",
            "/mnt",
            "/opt",
            "/root",
        ] {
            let _ = v.mkdir_p("/", d, 0o755);
        }
        let _ = v.chmod("/", "/tmp", 0o1777);
        let _ = v.chmod("/", "/root", 0o700);
        for name in command_names() {
            let p = format!("/bin/{name}");
            let _ = v.write_file("/", &p, format!("#!builtin {name}\n").as_bytes(), false);
            let _ = v.chmod("/", &p, 0o755);
        }
        let _ = v.write_file("/", "/dev/null", b"", false);
        let files: [(&str, &str); 7] = [
            ("/etc/hostname", "ferrite\n"),
            (
                "/etc/os-release",
                "NAME=\"Ferrite OS\"\nID=ferrite\nVERSION=\"0.0.3\"\nPRETTY_NAME=\"Ferrite OS 0.0.3\"\nHOME_URL=\"https://github.com/Himasnhu-AT/rust-os\"\n",
            ),
            (
                "/etc/passwd",
                "root:x:0:0:root:/home/root:/bin/fsh\nuser:x:1000:1000:Ferrite User:/home/user:/bin/fsh\nnobody:x:65534:65534:nobody:/:/bin/false\n",
            ),
            (
                "/etc/group",
                "root:x:0:\nusers:x:100:user\nuser:x:1000:\nnobody:x:65534:\n",
            ),
            ("/etc/shells", "/bin/fsh\n"),
            (
                "/etc/motd",
                "Welcome to Ferrite OS. Type 'help' for the command list.\n",
            ),
            (
                "/home/root/README.txt",
                "Ferrite OS\n==========\nThis is an in-memory filesystem (the on-disk one arrives in M6).\nTry: ls -la, cat README.txt, echo hi > a.txt, grep -n hi a.txt, find / -name '*.txt'\n",
            ),
        ];
        for (p, c) in files {
            let _ = v.write_file("/", p, c.as_bytes(), false);
        }
        let _ = v.chown("/", "/home/user", Some(1000), Some(1000));
    }

    pub fn user_name(&self, uid: u32) -> String {
        self.passwd_field(uid, 2, 0)
            .unwrap_or_else(|| uid.to_string())
    }
    /// Name for display where a bare number would be mistaken for something else (the prompt):
    /// the passwd name, or "uid1234" when /etc/passwd has no entry for it.
    pub fn user_label(&self, uid: u32) -> String {
        self.passwd_field(uid, 2, 0)
            .unwrap_or_else(|| format!("uid{uid}"))
    }
    pub fn group_name(&self, gid: u32) -> String {
        if let Ok(d) = self.vfs.read_file("/", "/etc/group") {
            for l in String::from_utf8_lossy(&d).lines() {
                let f: Vec<&str> = l.split(':').collect();
                if f.len() > 2 && f[2].parse() == Ok(gid) {
                    return f[0].into();
                }
            }
        }
        gid.to_string()
    }
    fn passwd_field(&self, key: u32, by: usize, want: usize) -> Option<String> {
        let d = self.vfs.read_file("/", "/etc/passwd").ok()?;
        for l in String::from_utf8_lossy(&d).lines() {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() > 5 && f[by].parse() == Ok(key) {
                return Some(f[want].into());
            }
        }
        None
    }
    /// (uid, gid) for a user name.
    pub fn lookup_user(&self, name: &str) -> Option<(u32, u32)> {
        let d = self.vfs.read_file("/", "/etc/passwd").ok()?;
        for l in String::from_utf8_lossy(&d).lines() {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() > 3 && f[0] == name {
                return Some((f[2].parse().ok()?, f[3].parse().ok()?));
            }
        }
        None
    }
    pub fn lookup_group(&self, name: &str) -> Option<u32> {
        let d = self.vfs.read_file("/", "/etc/group").ok()?;
        for l in String::from_utf8_lossy(&d).lines() {
            let f: Vec<&str> = l.split(':').collect();
            if f.len() > 2 && f[0] == name {
                return f[2].parse().ok();
            }
        }
        None
    }

    pub fn home(&self) -> String {
        self.env.get("HOME").cloned().unwrap_or_else(|| "/".into())
    }

    /// Prompt such as "root@ferrite:~# ".
    pub fn prompt(&self) -> String {
        let home = self.home();
        let dir = if self.cwd == home {
            "~".to_string()
        } else if let Some(rest) = self.cwd.strip_prefix(&format!("{home}/")) {
            format!("~/{rest}")
        } else {
            self.cwd.clone()
        };
        let host = self
            .env
            .get("HOSTNAME")
            .cloned()
            .unwrap_or_else(|| "ferrite".into());
        format!(
            "{}@{}:{}{} ",
            self.user_label(self.uid),
            host,
            dir,
            if self.uid == 0 { '#' } else { '$' }
        )
    }

    pub fn abs(&self, p: &str) -> String {
        vfs::absolute(&self.cwd, p)
    }

    pub fn write_target(&mut self, path: &str, data: &[u8], append: bool) -> Result<(), Errno> {
        if self.abs(path) == "/dev/null" {
            return Ok(());
        }
        let cwd = self.cwd.clone();
        self.vfs.write_file(&cwd, path, data, append)
    }

    // ---------------------------------------------------------------- execution

    pub fn exec_line(&mut self, host: &mut dyn Host, line: &str) -> Outcome {
        self.vfs.now = host.unix_time();
        let mut line = line.trim().to_string();
        if line.contains("!!") && !line.contains('\'') {
            let last = self.history.last().cloned().unwrap_or_default();
            line = line.replace("!!", &last);
        }
        if !line.is_empty() && self.history.last() != Some(&line) {
            self.history.push(line.clone());
            if self.history.len() > 1000 {
                self.history.remove(0);
            }
        }
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let st = self.run_text(host, &line, true, &mut out, &mut err);
        self.status = st;
        err.extend(core::mem::take(&mut self.pending_err));
        self.env.insert("PWD".into(), self.cwd.clone());
        Outcome {
            out,
            err,
            clear: core::mem::take(&mut self.clear),
            exit: self.exit.take(),
        }
    }

    pub fn run_text(
        &mut self,
        host: &mut dyn Host,
        text: &str,
        tty: bool,
        out: &mut Vec<u8>,
        err: &mut Vec<u8>,
    ) -> i32 {
        let items = match parse::parse(text) {
            Ok(i) => i,
            Err(e) => {
                err.extend_from_slice(format!("fsh: {e}\n").as_bytes());
                return 2;
            }
        };
        let mut st = self.status;
        let mut prev = Conn::Semi;
        for item in &items {
            let run = match prev {
                Conn::Semi => true,
                Conn::And => st == 0,
                Conn::Or => st != 0,
                // only the strict parser produces it; the lenient one turns `&` into `;`
                Conn::Bg => true,
            };
            if run {
                st = self.run_pipeline(host, &item.pipe, tty, out, err);
                self.status = st;
            }
            prev = item.conn;
            if self.exit.is_some() {
                break;
            }
        }
        st
    }

    /// Runs text capturing stdout (command substitution, find -exec, xargs).
    pub fn capture(&mut self, host: &mut dyn Host, text: &str) -> (Vec<u8>, i32) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let st = self.run_text(host, text, false, &mut out, &mut err);
        self.pending_err.extend(err);
        (out, st)
    }

    fn is_assignment(w: &Word) -> Option<(String, &str)> {
        let t = w.plain_text()?;
        let (k, v) = t.split_once('=')?;
        let ok = !k.is_empty()
            && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !k.chars().next()?.is_ascii_digit();
        ok.then(|| (k.to_string(), v))
    }

    fn run_pipeline(
        &mut self,
        host: &mut dyn Host,
        p: &Pipeline,
        tty: bool,
        out: &mut Vec<u8>,
        err: &mut Vec<u8>,
    ) -> i32 {
        let n = p.cmds.len();
        let mut input: Vec<u8> = Vec::new();
        let mut status = 0;
        for (i, cmd) in p.cmds.iter().enumerate() {
            let last = i + 1 == n;
            let mut start = 0;
            while start < cmd.words.len() && Self::is_assignment(&cmd.words[start]).is_some() {
                let (k, _) = Self::is_assignment(&cmd.words[start]).unwrap_or_default();
                // re-expand the whole word so quotes/variables in the value work
                let mut w = cmd.words[start].clone();
                if let Some(seg) = w.0.first_mut() {
                    seg.text = seg
                        .text
                        .split_once('=')
                        .map(|(_, v)| v.to_string())
                        .unwrap_or_default();
                }
                match self.expand_word(host, &w) {
                    Ok(f) => {
                        self.env.insert(k, f.join(" "));
                    }
                    Err(e) => err.extend_from_slice(format!("fsh: {e}\n").as_bytes()),
                }
                start += 1;
            }
            let mut argv: Vec<String> = Vec::new();
            let mut failed = false;
            for w in &cmd.words[start..] {
                match self.expand_word(host, w) {
                    Ok(f) => argv.extend(f),
                    Err(e) => {
                        err.extend_from_slice(format!("fsh: {e}\n").as_bytes());
                        failed = true;
                    }
                }
            }
            if let Some(first) = argv.first().cloned()
                && let Some(rep) = self.aliases.get(&first).cloned()
                && let Ok(items) = parse::parse(&rep)
                && let Some(c) = items.first().and_then(|it| it.pipe.cmds.first())
            {
                let mut na: Vec<String> = Vec::new();
                for w in &c.words {
                    if let Ok(f) = self.expand_word(host, w) {
                        na.extend(f);
                    }
                }
                na.extend(argv.drain(1..));
                argv = na;
            }
            let mut stdin = core::mem::take(&mut input);
            let mut out_t: Option<(String, bool)> = None;
            let mut err_t: Option<(String, bool)> = None;
            let mut err_to_out = false;
            for (r, w) in &cmd.redirs {
                let target = match w {
                    Some(w) => match self.expand_word(host, w) {
                        Ok(f) if f.len() == 1 => f[0].clone(),
                        _ => {
                            err.extend_from_slice(b"fsh: ambiguous redirect\n");
                            failed = true;
                            continue;
                        }
                    },
                    None => String::new(),
                };
                match r {
                    Redir::In => {
                        let cwd = self.cwd.clone();
                        if self.abs(&target) == "/dev/null" {
                            stdin = Vec::new();
                        } else {
                            match self.vfs.read_file(&cwd, &target) {
                                Ok(d) => stdin = d,
                                Err(e) => {
                                    err.extend_from_slice(
                                        format!("fsh: {target}: {}\n", e.msg()).as_bytes(),
                                    );
                                    failed = true;
                                }
                            }
                        }
                    }
                    Redir::Out => out_t = Some((target, false)),
                    Redir::Append => out_t = Some((target, true)),
                    Redir::ErrOut => err_t = Some((target, false)),
                    Redir::ErrAppend => err_t = Some((target, true)),
                    Redir::ErrToOut => err_to_out = true,
                }
            }
            if failed {
                status = 1;
                continue;
            }
            let mut io = Io::new(stdin, tty && last && out_t.is_none());
            status = if argv.is_empty() {
                0
            } else {
                self.run_argv(host, &argv, &mut io)
            };
            if err_to_out {
                let e = core::mem::take(&mut io.err);
                io.out.extend(e);
            }
            if let Some((t, app)) = out_t {
                let data = core::mem::take(&mut io.out);
                if let Err(e) = self.write_target(&t, &data, app) {
                    io.err
                        .extend_from_slice(format!("fsh: {t}: {}\n", e.msg()).as_bytes());
                    status = 1;
                }
            }
            if let Some((t, app)) = err_t {
                let data = core::mem::take(&mut io.err);
                if let Err(e) = self.write_target(&t, &data, app) {
                    io.err
                        .extend_from_slice(format!("fsh: {t}: {}\n", e.msg()).as_bytes());
                }
            }
            err.extend(io.err);
            input = io.out;
            err.extend(core::mem::take(&mut self.pending_err));
        }
        out.extend(input);
        status
    }

    /// Runs one command given as an argv vector.
    pub fn run_argv(&mut self, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
        let Some(name) = argv.first() else { return 0 };
        if self.depth > 24 {
            io.error("fsh", "maximum nesting depth reached");
            return 1;
        }
        self.depth += 1;
        let st = if let Some(f) = lookup(name) {
            f(self, host, argv, io)
        } else if name.contains('/') {
            self.run_path(host, argv, io)
        } else {
            io.error(name, "command not found");
            127
        };
        self.depth -= 1;
        st
    }

    fn run_path(&mut self, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
        let cwd = self.cwd.clone();
        let path = &argv[0];
        let st = match self.vfs.stat(&cwd, path, true) {
            Ok(s) => s,
            Err(e) => {
                io.error(path, e.msg());
                return 127;
            }
        };
        if st.kind == 'd' {
            io.error(path, "Is a directory");
            return 126;
        }
        if st.mode & 0o111 == 0 {
            io.error(path, "Permission denied");
            return 126;
        }
        let data = self.vfs.read_file(&cwd, path).unwrap_or_default();
        let text = String::from_utf8_lossy(&data).to_string();
        if let Some(rest) = text.strip_prefix("#!builtin ") {
            let name = rest.lines().next().unwrap_or("").trim().to_string();
            let mut a = argv.to_vec();
            a[0] = name;
            return self.run_argv(host, &a, io);
        }
        self.run_script(host, &text, io)
    }

    /// Executes script text line by line (no control flow yet).
    pub fn run_script(&mut self, host: &mut dyn Host, text: &str, io: &mut Io) -> i32 {
        let mut st = 0;
        for line in text.lines() {
            if line.trim().is_empty() || line.starts_with("#!") {
                continue;
            }
            let (mut o, mut e) = (Vec::new(), Vec::new());
            st = self.run_text(host, line, false, &mut o, &mut e);
            self.status = st;
            io.out.extend(o);
            io.err.extend(e);
            if self.exit.is_some() {
                break;
            }
        }
        st
    }

    // ---------------------------------------------------------------- expansion

    fn expand_dollars(&mut self, host: &mut dyn Host, text: &str) -> Result<String, String> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::new();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' && chars.get(i + 1) == Some(&'$') {
                out.push('$');
                i += 2;
                continue;
            }
            if c != '$' {
                out.push(c);
                i += 1;
                continue;
            }
            match chars.get(i + 1) {
                Some('(') => {
                    let (body, next) = Self::balanced(&chars, i + 1, '(', ')')?;
                    i = next;
                    if let Some(expr) = body.strip_prefix('(').and_then(|b| b.strip_suffix(')')) {
                        let expr = self.expand_dollars(host, expr)?;
                        let env = self.env.clone();
                        let mut get = |n: &str| {
                            env.get(n)
                                .and_then(|v| v.trim().parse::<i64>().ok())
                                .unwrap_or(0)
                        };
                        out += &util::eval_arith(&expr, &mut get)?.to_string();
                    } else {
                        let (o, _) = self.capture(host, &body);
                        out += String::from_utf8_lossy(&o).trim_end_matches('\n');
                    }
                }
                Some('{') => {
                    let (body, next) = Self::balanced(&chars, i + 1, '{', '}')?;
                    i = next;
                    if let Some(name) = body.strip_prefix('#') {
                        out += &self
                            .env
                            .get(name)
                            .map(|v| v.chars().count())
                            .unwrap_or(0)
                            .to_string();
                    } else if let Some((name, def)) = body.split_once(":-") {
                        match self.env.get(name) {
                            Some(v) if !v.is_empty() => out += v,
                            _ => out += &self.expand_dollars(host, def)?,
                        }
                    } else if let Some((name, def)) = body.split_once(":=") {
                        let v = match self.env.get(name) {
                            Some(v) if !v.is_empty() => v.clone(),
                            _ => {
                                let d = self.expand_dollars(host, def)?;
                                self.env.insert(name.into(), d.clone());
                                d
                            }
                        };
                        out += &v;
                    } else {
                        out += self
                            .env
                            .get(body.as_str())
                            .map(String::as_str)
                            .unwrap_or("");
                    }
                }
                Some('?') => {
                    out += &self.status.to_string();
                    i += 2;
                }
                Some('$') => {
                    out += "1";
                    i += 2;
                }
                Some('#') => {
                    out += "0";
                    i += 2;
                }
                Some('0') => {
                    out += "fsh";
                    i += 2;
                }
                Some(&n) if n.is_ascii_alphabetic() || n == '_' => {
                    let mut j = i + 1;
                    let mut name = String::new();
                    while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                        name.push(chars[j]);
                        j += 1;
                    }
                    out += self.env.get(&name).map(String::as_str).unwrap_or("");
                    i = j;
                }
                _ => {
                    out.push('$');
                    i += 1;
                }
            }
        }
        Ok(out)
    }

    /// Returns the text inside the balanced group starting at chars[start] and the index after it.
    fn balanced(
        chars: &[char],
        start: usize,
        open: char,
        close: char,
    ) -> Result<(String, usize), String> {
        let mut depth = 0;
        let mut body = String::new();
        let mut i = start;
        while i < chars.len() {
            let c = chars[i];
            if c == open {
                depth += 1;
                if depth > 1 {
                    body.push(c);
                }
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Ok((body, i + 1));
                }
                body.push(c);
            } else {
                body.push(c);
            }
            i += 1;
        }
        Err(format!("unexpected EOF while looking for '{close}'"))
    }

    pub fn expand_word(&mut self, host: &mut dyn Host, w: &Word) -> Result<Vec<String>, String> {
        let mut fields: Vec<Vec<GlobChar>> = Vec::new();
        let mut cur: Vec<GlobChar> = Vec::new();
        let mut has = false;
        for (idx, seg) in w.0.iter().enumerate() {
            match seg.kind {
                SegKind::Single => {
                    has = true;
                    cur.extend(seg.text.chars().map(|c| (c, false)));
                }
                SegKind::Double => {
                    has = true;
                    let t = self.expand_dollars(host, &seg.text)?;
                    cur.extend(t.chars().map(|c| (c, false)));
                }
                SegKind::Plain => {
                    let mut text = seg.text.clone();
                    if idx == 0 && (text == "~" || text.starts_with("~/")) {
                        text = format!("{}{}", self.home(), &text[1..]);
                    }
                    let t = self.expand_dollars(host, &text)?;
                    if seg.text.contains('$') {
                        for ch in t.chars() {
                            if ch.is_whitespace() {
                                if has {
                                    fields.push(core::mem::take(&mut cur));
                                    has = false;
                                }
                            } else {
                                cur.push((ch, true));
                                has = true;
                            }
                        }
                    } else if !t.is_empty() {
                        cur.extend(t.chars().map(|c| (c, true)));
                        has = true;
                    }
                }
            }
        }
        if has {
            fields.push(cur);
        }
        let mut result = Vec::new();
        for f in fields {
            let literal: String = f.iter().map(|(c, _)| *c).collect();
            if f.iter()
                .any(|(c, meta)| *meta && matches!(c, '*' | '?' | '['))
            {
                let m = self.glob(&f);
                if m.is_empty() {
                    result.push(literal);
                } else {
                    result.extend(m);
                }
            } else {
                result.push(literal);
            }
        }
        Ok(result)
    }

    fn glob(&self, pat: &[GlobChar]) -> Vec<String> {
        let comps: Vec<Vec<GlobChar>> = pat.split(|(c, _)| *c == '/').map(|s| s.to_vec()).collect();
        let abs = pat.first().map(|(c, _)| *c == '/').unwrap_or(false);
        let (display, base) = if abs {
            ("/".to_string(), "/".to_string())
        } else {
            (String::new(), self.cwd.clone())
        };
        let mut out = Vec::new();
        let comps: Vec<Vec<GlobChar>> = comps.into_iter().filter(|c| !c.is_empty()).collect();
        self.glob_rec(&display, &base, &comps, &mut out);
        out.sort();
        out
    }

    fn glob_rec(&self, display: &str, base: &str, comps: &[Vec<GlobChar>], out: &mut Vec<String>) {
        if out.len() >= 4096 {
            return;
        }
        let Some(comp) = comps.first() else {
            out.push(display.to_string());
            return;
        };
        let join = |name: &str| -> String {
            if display.is_empty() {
                name.to_string()
            } else if display == "/" {
                format!("/{name}")
            } else {
                format!("{display}/{name}")
            }
        };
        let meta = comp.iter().any(|(c, m)| *m && matches!(c, '*' | '?' | '['));
        if !meta {
            let name: String = comp.iter().map(|(c, _)| *c).collect();
            let next_abs = vfs::absolute(base, &name);
            if self.vfs.resolve("/", &next_abs, comps.len() > 1).is_ok() {
                self.glob_rec(&join(&name), &next_abs, &comps[1..], out);
            }
            return;
        }
        let Ok(dir) = self.vfs.resolve("/", base, true) else {
            return;
        };
        let Ok(entries) = self.vfs.readdir(dir) else {
            return;
        };
        for (name, _) in entries {
            if name.starts_with('.') && comp.first().map(|(c, _)| *c) != Some('.') {
                continue;
            }
            let chars: Vec<char> = name.chars().collect();
            if glob_match(comp, &chars) {
                let next_abs = vfs::absolute(base, &name);
                if comps.len() > 1 && !self.vfs.is_dir("/", &next_abs) {
                    continue;
                }
                self.glob_rec(&join(&name), &next_abs, &comps[1..], out);
            }
        }
    }

    // ---------------------------------------------------------------- completion

    /// Tab completion: returns (index where the word being completed starts, candidates).
    pub fn complete(&self, line: &str) -> (usize, Vec<String>) {
        let start = line
            .rfind([' ', '|', ';', '&', '<', '>'])
            .map(|i| i + 1)
            .unwrap_or(0);
        let word = &line[start..];
        let is_cmd =
            line[..start].trim().is_empty() || line[..start].trim_end().ends_with(['|', ';', '&']);
        let mut c: Vec<String> = Vec::new();
        if is_cmd && !word.contains('/') {
            for n in command_names() {
                if n.starts_with(word) {
                    c.push(n.to_string());
                }
            }
            for a in self.aliases.keys() {
                if a.starts_with(word) && !c.contains(a) {
                    c.push(a.clone());
                }
            }
        }
        if !is_cmd || word.contains('/') || c.is_empty() {
            let (dir_part, prefix) = match word.rfind('/') {
                Some(i) => (&word[..=i], &word[i + 1..]),
                None => ("", word),
            };
            let dir = if dir_part.is_empty() { "." } else { dir_part };
            let dir = if let Some(rest) = dir.strip_prefix("~/") {
                format!("{}/{rest}", self.home())
            } else {
                dir.to_string()
            };
            if let Ok(ino) = self.vfs.resolve(&self.cwd, &dir, true)
                && let Ok(entries) = self.vfs.readdir(ino)
            {
                for (name, e) in entries {
                    if name.starts_with(prefix)
                        && (prefix.starts_with('.') || !name.starts_with('.'))
                    {
                        let slash = if matches!(self.vfs.stat_ino(e).map(|s| s.kind), Ok('d')) {
                            "/"
                        } else {
                            ""
                        };
                        c.push(format!("{dir_part}{name}{slash}"));
                    }
                }
            }
        }
        c.sort();
        c.dedup();
        (start, c)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;

    pub struct TestHost {
        pub log: Vec<String>,
        pub killed: Vec<u32>,
        pub powered: Option<bool>,
    }
    impl TestHost {
        pub fn new() -> Self {
            TestHost {
                log: vec!["boot ok".into()],
                killed: vec![],
                powered: None,
            }
        }
    }
    impl Host for TestHost {
        fn uptime_ms(&self) -> u64 {
            65_000
        }
        fn unix_time(&self) -> u64 {
            1_800_000_000
        }
        fn mem(&self) -> MemInfo {
            MemInfo {
                total_kib: 524288,
                free_kib: 400000,
                heap_used_kib: 100,
                heap_total_kib: 1000,
            }
        }
        fn screen(&self) -> (u32, u32) {
            (1280, 800)
        }
        fn kernel_log(&self) -> Vec<String> {
            self.log.clone()
        }
        fn processes(&self) -> Vec<Proc> {
            vec![Proc {
                pid: 1,
                name: "init".into(),
                state: 'S',
                mem_kib: 64,
            }]
        }
        fn kill(&mut self, pid: u32) -> bool {
            self.killed.push(pid);
            pid != 1
        }
        fn power(&mut self, reboot: bool) {
            self.powered = Some(reboot);
        }
        fn sleep_ms(&mut self, _ms: u64) {}
    }

    /// Runs a line and returns (stdout, stderr).
    pub fn run(sh: &mut Shell, line: &str) -> (String, String) {
        let mut h = TestHost::new();
        let o = sh.exec_line(&mut h, line);
        (
            String::from_utf8_lossy(&o.out).into(),
            String::from_utf8_lossy(&o.err).into(),
        )
    }
    pub fn out(sh: &mut Shell, line: &str) -> String {
        run(sh, line).0
    }
}
