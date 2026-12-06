//! The Ferrite shell, running in EL0 over the file service.
//!
//! All logic (parsing, pipes, redirects, utilities) is in the host-tested [ush] crate; this program
//! only adapts it to the system calls: files go through [userland::fs], processes through
//! spawn/wait/kill/ps, output through the console write call.
//!
//! The kernel gives a program no arguments and no console input, so the shell runs one script, the
//! file [SCRIPT] in the file service, with the file-service capability as handle 0 (see sh-demo).
#![no_std]
#![no_main]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use linked_list_allocator::LockedHeap;
use psinfo::{PsEntry, RECORD_SIZE};
use userland::fs::{File, Fs};
use userland::*;
use ush::{E, EFAULT, Res, Shell, Sys};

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
}

fn code(e: userland::fs::FsError) -> E {
    e.0
}

fn status(r: i64) -> Res<u64> {
    if r < 0 { Err(r as E) } else { Ok(r as u64) }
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
    fn console(&mut self, bytes: &[u8]) {
        for c in bytes.chunks(CONSOLE_CHUNK) {
            write(1, c);
        }
    }
    fn spawn(&mut self, name: &str) -> Res<u64> {
        status(spawn(name, NO_CAP, 0))
    }
    fn wait_any(&mut self) -> Res<(u64, i64)> {
        let (pid, code) = wait();
        status(pid).map(|p| (p, code))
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

#[unsafe(no_mangle)]
#[unsafe(link_section = ".text._start")]
pub extern "C" fn _start() -> ! {
    // SAFETY: HEAP is a private static handed to the allocator exactly once, before any allocation.
    unsafe { ALLOC.lock().init((&raw mut HEAP).cast::<u8>(), HEAP_SIZE) };
    let fs = match Fs::connect(0) {
        Ok(f) => f,
        Err(_) => {
            print("sh: cannot connect to the file service\n");
            exit(10)
        }
    };
    let mut sys = UserSys { fs: &fs };
    let mut shell = Shell::new();
    let line = alloc::format!("sh {SCRIPT}");
    let st = shell.run_line(&mut sys, &line);
    let st = shell.exit.unwrap_or(st);
    print(&alloc::format!("sh: script finished with status {st}\n"));
    exit(st as u64)
}
