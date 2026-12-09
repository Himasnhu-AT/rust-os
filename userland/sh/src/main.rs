//! The Ferrite shell, running in EL0 over the file service.
//!
//! All logic (parsing, pipes, redirects, utilities) is in the host-tested [ush] crate; this program
//! only adapts it to the system calls: files go through [userland::fs], processes through
//! spawn/wait/kill/ps, output through the console write call.
//!
//! The file-service capability is handle 0 (see sh-demo and login). Without arguments the shell runs
//! one script, the file [SCRIPT]; `sh -i [HOME]` is the interactive shell: it reads command lines
//! from the console (line editing is in the host-tested `lineedit` crate), starts in HOME, and
//! leaves on `exit` or ^D. Any other arguments are a usage error.
#![no_std]
#![no_main]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use lineedit::{Completer, Done, IoError, LineReader, Matches, Reject};
use linked_list_allocator::LockedHeap;
use psinfo::{PsEntry, RECORD_SIZE};
use userland::console::SysConsole;
use userland::fs::{File, Fs};
use userland::*;
use ush::{E, EFAULT, Procs, Res, Shell, Sys};
use utilspec::{In, Out, Stage};

/// Path of the script the shell runs.
const SCRIPT: &str = "/test.sh";
const HEAP_SIZE: usize = 2 * 1024 * 1024;
/// Console writes are cut into pieces of this size so one huge write cannot hold the console.
const CONSOLE_CHUNK: usize = 1024;
/// Most processes `ps` can show.
const PS_MAX: usize = 64;

#[global_allocator]
static ALLOC: LockedHeap = LockedHeap::empty();

#[unsafe(link_section = ".bss.heap")]
static mut HEAP: [u8; HEAP_SIZE] = [0; HEAP_SIZE];

struct UserSys<'a> {
    fs: &'a Fs,
    /// Capabilities for the console, handed to the utilities as their standard streams.
    con_in: u64,
    con_out: u64,
    /// Delegated file-service sessions of running utilities: (pid, badge), revoked when the pid is collected.
    sessions: Vec<(u64, u64)>,
}

fn code(e: userland::fs::FsError) -> E {
    e.0
}

fn status(r: i64) -> Res<u64> {
    if r < 0 { Err(r as E) } else { Ok(r as u64) }
}

impl<'a> UserSys<'a> {
    fn new(fs: &'a Fs) -> UserSys<'a> {
        // the shell is a system program: it may mint the console capabilities its children get
        let (i, o) = (console_cap(false), console_cap(true));
        if i < 0 || o < 0 {
            print("sh: cannot get the console capabilities\n");
            exit(11)
        }
        UserSys {
            fs,
            con_in: i as u64,
            con_out: o as u64,
            sessions: Vec::new(),
        }
    }

    /// Ends the file-service session delegated to the utility with this pid, if it had one.
    fn release(&mut self, pid: u64) {
        if let Some(i) = self.sessions.iter().position(|s| s.0 == pid) {
            let (_, badge) = self.sessions.remove(i);
            if let Err(e) = self.fs.revoke(badge) {
                let msg = alloc::format!(
                    "sh: cannot release the session of {pid}: {}\n",
                    ush::errmsg(e.0)
                );
                print(&msg);
            }
        }
    }
}

impl<'a> Sys for UserSys<'a> {
    type File = File<'a>;
    fn open(&mut self, path: &str, flags: u32) -> Res<File<'a>> {
        self.fs.open(path, flags).map_err(code)
    }
    fn read(&mut self, f: &File<'a>, off: u64, buf: &mut [u8]) -> Res<usize> {
        f.read(off, buf).map_err(code)
    }
    fn write(&mut self, f: &File<'a>, off: u64, data: &[u8]) -> Res<usize> {
        f.write(off, data).map_err(code)
    }
    fn close(&mut self, f: File<'a>) -> Res<()> {
        f.close().map_err(code)
    }
    fn stat(&mut self, path: &str) -> Res<fsproto::wire::StatInfo> {
        self.fs.stat(path).map_err(code)
    }
    fn read_dir(&mut self, path: &str, index: u32) -> Res<Option<String>> {
        Ok(self
            .fs
            .read_dir(path, index)
            .map_err(code)?
            .map(|n| String::from(n.as_str())))
    }
    fn mkdir(&mut self, path: &str) -> Res<()> {
        self.fs.mkdir(path).map_err(code)
    }
    fn unlink(&mut self, path: &str) -> Res<()> {
        self.fs.unlink(path).map_err(code)
    }
    fn rmdir(&mut self, path: &str) -> Res<()> {
        self.fs.rmdir(path).map_err(code)
    }
    fn rename(&mut self, from: &str, to: &str) -> Res<()> {
        self.fs.rename(from, to).map_err(code)
    }
    fn kill(&mut self, pid: u64) -> Res<()> {
        status(userland::kill(i64::try_from(pid).map_err(|_| EFAULT)?)).map(|_| ())
    }
    fn ps(&mut self) -> Res<Vec<PsEntry>> {
        let mut buf = alloc::vec![0u8; PS_MAX * RECORD_SIZE];
        let n = status(userland::ps(&mut buf))? as usize;
        let mut out = Vec::new();
        for rec in buf.chunks_exact(RECORD_SIZE).take(n) {
            // a record the kernel should never produce is an error, not something to skip
            out.push(PsEntry::decode(rec).map_err(|_| fsproto::wire::EPROTO)?);
        }
        Ok(out)
    }
    fn uptime_ms(&mut self) -> u64 {
        uptime_ms()
    }
    fn sleep_ms(&mut self, ms: u64) -> Res<()> {
        status(syscall(SYS_SLEEP, ms, 0, 0)).map(|_| ())
    }
}

impl<'a> Procs for UserSys<'a> {
    type Rd = u64;
    type Wr = u64;
    fn console(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(CONSOLE_CHUNK) {
            write(1, c);
        }
    }
    fn whoami(&mut self) -> Res<(u32, u32)> {
        self.fs.whoami().map_err(code)
    }
    fn spawn(&mut self, name: &str, args: &[String]) -> Res<u64> {
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        status(spawn_args(name, &refs, NO_CAP, 0))
    }
    fn wait_any(&mut self) -> Res<(u64, i64)> {
        let (pid, code) = wait();
        let pid = status(pid)?;
        self.release(pid);
        Ok((pid, code))
    }
    fn try_wait_any(&mut self) -> Res<Option<(u64, i64)>> {
        let (pid, code) = wait_timeout(0);
        match pid {
            ETIMEDOUT | ECHILD => Ok(None),
            p if p < 0 => Err(p as E),
            p => {
                self.release(p as u64);
                Ok(Some((p as u64, code)))
            }
        }
    }
    fn pipe(&mut self) -> Res<(u64, u64)> {
        userland::pipe().map_err(|e| e as E)
    }
    fn close_rd(&mut self, r: u64) {
        cap_close(r);
    }
    fn close_wr(&mut self, w: u64) {
        cap_close(w);
    }
    fn start_util(
        &mut self,
        name: &str,
        stage: &Stage,
        args: &[String],
        stdin: Option<&u64>,
        stdout: Option<&u64>,
    ) -> Res<u64> {
        // capabilities in the order the utility expects: [session] [stdin] [stdout] stderr
        let mut caps: Vec<(u64, u64)> = Vec::new();
        let mut delegated = None;
        if stage.fs {
            let (cap, badge) = self.fs.delegate().map_err(code)?;
            caps.push((cap, R_SEND));
            delegated = Some((cap, badge));
        }
        if stage.stdin == In::Cap {
            caps.push((stdin.copied().unwrap_or(self.con_in), R_RECV));
        }
        if stage.stdout == Out::Cap {
            caps.push((stdout.copied().unwrap_or(self.con_out), R_SEND));
        }
        caps.push((self.con_out, R_SEND));
        let all = stage.encode(args);
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let pid = spawn_caps(name, &refs, &caps);
        if let Some((cap, badge)) = delegated {
            cap_close(cap); // the child has its own copy now
            if pid < 0 {
                let _ = self.fs.revoke(badge);
            } else {
                self.sessions.push((pid as u64, badge));
            }
        }
        status(pid)
    }
}

/// Longest command line the console editor accepts.
const MAX_LINE: usize = 200;

enum Mode {
    Script,
    Interactive { home: String },
}

fn parse_args(ptr: usize, len: usize) -> Option<Mode> {
    let a = args(ptr, len).ok()?;
    let mut it = a.iter();
    match (it.next(), it.next(), it.next()) {
        (None, ..) => Some(Mode::Script),
        (Some("-i"), None, _) => Some(Mode::Interactive {
            home: String::from("/"),
        }),
        (Some("-i"), Some(home), None) if home.starts_with('/') => Some(Mode::Interactive {
            home: String::from(home),
        }),
        _ => None,
    }
}

/// Tab completion: file names, relative to the shell's working directory.
struct FileCompleter<'a, 'b> {
    sys: &'b mut UserSys<'a>,
    cwd: &'b str,
}

impl Completer for FileCompleter<'_, '_> {
    fn complete(&mut self, word: &str, out: &mut Matches) -> Result<(), ()> {
        // a directory that cannot be read, more names than fit, or a name too long for the list:
        // the editor rings the bell and changes nothing
        for name in ush::complete::candidates(self.sys, self.cwd, word).map_err(|_| ())? {
            out.push(&name).map_err(|_| ())?;
        }
        Ok(())
    }
}

fn interactive(fs: &Fs, home: &str) -> ! {
    let mut sys = UserSys::new(fs);
    let mut shell = Shell::new();
    // start in the home directory; if it cannot be entered say so and stay in /
    let quoted = alloc::format!("cd '{home}'");
    if shell.run_line(&mut sys, &quoted) != 0 {
        print("sh: cannot enter the home directory; staying in /\n");
    }
    if let Err(why) = shell.set_var("HOME", home) {
        print(&alloc::format!("sh: HOME is not set: {why}\n"));
    }
    let prompt = match fs.whoami() {
        Ok((0, _)) => "# ",
        Ok(_) => "$ ",
        Err(_) => {
            print("sh: cannot ask the file service who this is\n");
            exit(1)
        }
    };
    let mut con = SysConsole;
    let mut rd = LineReader::with_history(MAX_LINE);
    loop {
        print(prompt);
        let mut completer = FileCompleter {
            sys: &mut sys,
            cwd: &shell.cwd,
        };
        match rd.read_line_with(&mut con, true, FOREVER, prompt.as_bytes(), &mut completer) {
            Ok(Done::Line) => {
                let line = String::from(rd.line());
                shell.run_line(&mut sys, &line);
                if let Some(code) = shell.exit {
                    exit(code as u64)
                }
            }
            Ok(Done::Interrupted) => {}
            Ok(Done::Eof) => {
                print("exit\n");
                exit(shell.status as u64)
            }
            Ok(Done::Rejected(r)) => print(match r {
                Reject::TooLong => "sh: line too long (at most 200 characters); not run\n",
                Reject::NotAscii => "sh: line has a non-ASCII character; not run\n",
                Reject::Control => "sh: line has a control character; not run\n",
            }),
            Err(IoError::Lost) => print("\nsh: console input was lost; the line was discarded\n"),
            Err(IoError::Timeout) => {} // cannot happen with FOREVER; the prompt is shown again
            Err(IoError::Other(e)) => {
                print(&alloc::format!("sh: console read failed ({e})\n"));
                exit(1)
            }
        }
    }
}

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start(ptr: usize, len: usize) -> ! {
    // SAFETY: HEAP is a private static handed to the allocator exactly once, before any allocation.
    unsafe { ALLOC.lock().init((&raw mut HEAP).cast::<u8>(), HEAP_SIZE) };
    let Some(mode) = parse_args(ptr, len) else {
        print("usage: sh [-i [HOME]]\n");
        exit(2)
    };
    let fs = match Fs::connect(0) {
        Ok(f) => f,
        Err(_) => {
            print("sh: cannot connect to the file service\n");
            exit(10)
        }
    };
    if let Mode::Interactive { home } = &mode {
        interactive(&fs, home);
    }
    let mut sys = UserSys::new(&fs);
    let mut shell = Shell::new();
    let line = alloc::format!("sh {SCRIPT}");
    let st = shell.run_line(&mut sys, &line);
    let st = shell.exit.unwrap_or(st);
    print(&alloc::format!("sh: script finished with status {st}\n"));
    exit(st as u64)
}
