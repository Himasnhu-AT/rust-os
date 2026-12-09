//! The built-ins: commands that change the shell itself or need its process table. They print to
//! the console directly (a built-in has no redirects and cannot be part of a pipeline).
use crate::path::resolve;
use crate::{ESRCH, Procs, ReadErr, SCRIPT_MAX, Shell, errmsg, read_all, say, status_of};
use alloc::{format, string::String, vec::Vec};
use fsproto::wire::ENOTDIR;

pub(crate) const BUILTINS: &[&str] = &[
    "cd", "exit", "wait", "jobs", "help", "id", "sh", "run", "bg", "set", "unset",
];

pub(crate) fn is_builtin(name: &str) -> bool {
    BUILTINS.contains(&name)
}

const HELP: &str = "built-ins: cd exit wait jobs help id sh run bg set unset\n\
    programs: echo cat ls cp mv rm mkdir rmdir touch pwd stat wc head tail grep ps kill sleep uptime true false\n\
    syntax: ; && || | & < > >> 2> 2>> 2>&1 'quotes' \"quotes\" \\x NAME=value $NAME $? $! and wildcards * ? [a-z] (a pattern that matches nothing is an error, so is an unset variable)\n\
    not supported: exported variables, ${NAME}, command substitution, job suspension\n";

pub(crate) fn run<P: Procs>(sh: &mut Shell, sys: &mut P, name: &str, args: &[String]) -> i32 {
    match name {
        "cd" => cd(sh, sys, args),
        "exit" => exit(sh, sys, args),
        "wait" => wait(sh, sys, args),
        "jobs" => jobs(sh, sys, args),
        "help" => no_args(sys, "help", args, |sys| say(sys, HELP)),
        "id" => id(sys, args),
        "sh" => script(sh, sys, args),
        "run" => run_program(sh, sys, args),
        "bg" => bg(sh, sys, args),
        "set" => no_args(sys, "set", args, |sys| {
            let text: String = sh.vars.iter().map(|(n, v)| format!("{n}={v}\n")).collect();
            say(sys, &text);
        }),
        "unset" => unset(sh, sys, args),
        _ => {
            Shell::err(sys, name, "not a built-in");
            127
        }
    }
}

fn unset<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    if args.is_empty() {
        Shell::err(sys, "unset", "usage: unset NAME...");
        return 2;
    }
    for a in args {
        match sh.vars.iter().position(|(n, _)| n == a) {
            Some(i) => {
                sh.vars.remove(i);
            }
            None => {
                Shell::err(sys, "unset", &format!("{a}: variable is not set"));
                return 1;
            }
        }
    }
    0
}

fn num(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn no_args<P: Procs>(sys: &mut P, who: &str, args: &[String], f: impl FnOnce(&mut P)) -> i32 {
    if !args.is_empty() {
        Shell::err(sys, who, "takes no arguments");
        return 2;
    }
    f(sys);
    0
}

fn cd<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    if args.len() > 1 {
        Shell::err(sys, "cd", "too many arguments");
        return 2;
    }
    let target = args.first().map(String::as_str).unwrap_or("/");
    let p = match resolve(&sh.cwd, target) {
        Ok(p) => p,
        Err(e) => {
            Shell::err(sys, "cd", &format!("{target}: {}", errmsg(e)));
            return 1;
        }
    };
    match sys.stat(&p) {
        Ok(st) if st.kind == b'd' => {
            sh.cwd = p;
            0
        }
        Ok(_) => {
            Shell::err(sys, "cd", &format!("{target}: {}", errmsg(ENOTDIR)));
            1
        }
        Err(e) => {
            Shell::err(sys, "cd", &format!("{target}: {}", errmsg(e)));
            1
        }
    }
}

fn exit<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    let code = match args {
        [] => sh.status,
        [a] => match num(a).and_then(|v| u8::try_from(v).ok()) {
            Some(v) => i32::from(v),
            None => {
                Shell::err(sys, "exit", &format!("{a}: not an exit status (0-255)"));
                return 2;
            }
        },
        _ => {
            Shell::err(sys, "exit", "too many arguments");
            return 2;
        }
    };
    sh.exit = Some(code);
    code
}

fn id<P: Procs>(sys: &mut P, args: &[String]) -> i32 {
    if !args.is_empty() {
        Shell::err(sys, "id", "usage: id");
        return 2;
    }
    match sys.whoami() {
        Ok((uid, gid)) => {
            say(sys, &format!("uid={uid} gid={gid}\n"));
            0
        }
        Err(e) => {
            Shell::err(sys, "id", errmsg(e));
            1
        }
    }
}

fn pid_arg<P: Procs>(sys: &mut P, who: &str, args: &[String]) -> Option<u64> {
    match args {
        [a] => match num(a) {
            Some(p) => Some(p),
            None => {
                Shell::err(sys, who, &format!("{a}: not a process id"));
                None
            }
        },
        _ => {
            Shell::err(sys, who, "usage: PID");
            None
        }
    }
}

fn wait<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    if args.is_empty() {
        while !sh.children.is_empty() {
            let pids = sh.children.clone();
            for p in pids {
                if let Err(e) = sh.wait_for(sys, p) {
                    Shell::err(sys, "wait", &format!("{p}: {}", errmsg(e)));
                    return 1;
                }
            }
        }
        sh.jobs.clear();
        return 0;
    }
    let Some(pid) = pid_arg(sys, "wait", args) else {
        return 2;
    };
    match sh.wait_for(sys, pid) {
        Ok(code) => status_of(code),
        Err(ESRCH) => {
            Shell::err(
                sys,
                "wait",
                &format!("{pid}: not a child of this shell (or already waited for)"),
            );
            127
        }
        Err(e) => {
            Shell::err(sys, "wait", &format!("{pid}: {}", errmsg(e)));
            1
        }
    }
}

/// Lists the background jobs: running ones, and finished ones once (with their status).
fn jobs<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    if !args.is_empty() {
        Shell::err(sys, "jobs", "takes no arguments");
        return 2;
    }
    sh.reap_finished(sys);
    let mut out = String::new();
    let mut still: Vec<(u64, String)> = Vec::new();
    for (pid, label) in core::mem::take(&mut sh.jobs) {
        match sh.reaped_status(pid) {
            Some(code) => out.push_str(&format!("[{pid}] done {} {label}\n", status_of(code))),
            None => {
                out.push_str(&format!("[{pid}] running {label}\n"));
                still.push((pid, label));
            }
        }
    }
    sh.jobs = still;
    say(sys, &out);
    0
}

/// Runs a script file in this shell (like `.` in POSIX shells: `cd` and `exit` affect the caller).
fn script<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    let [f] = args else {
        Shell::err(sys, "sh", "usage: sh FILE");
        return 2;
    };
    if sh.depth >= sh.max_depth {
        Shell::err(
            sys,
            "sh",
            &format!("{f}: scripts nested more than {} deep", sh.max_depth),
        );
        return 1;
    }
    let p = match resolve(&sh.cwd, f) {
        Ok(p) => p,
        Err(e) => {
            Shell::err(sys, "sh", &format!("{f}: {}", errmsg(e)));
            return 1;
        }
    };
    let text = match read_all(sys, &p, SCRIPT_MAX)
        .and_then(|d| String::from_utf8(d).map_err(|_| ReadErr::NotUtf8))
    {
        Ok(t) => t,
        Err(e) => {
            Shell::err(sys, "sh", &format!("{f}: {}", e.text(SCRIPT_MAX)));
            return 1;
        }
    };
    sh.depth += 1;
    let status = Shell::run_script(sh, sys, &p, &text);
    sh.depth -= 1;
    status
}

/// Starts a program of the kernel's built-in set that is not a utility (it talks to the console
/// itself and gets no stage header).
fn spawn_raw<P: Procs>(sh: &mut Shell, sys: &mut P, who: &str, args: &[String]) -> Option<u64> {
    let Some((name, prog_args)) = args.split_first() else {
        Shell::err(sys, who, "usage: NAME [ARG...]");
        return None;
    };
    if utilspec::is_utility(name) {
        Shell::err(
            sys,
            who,
            &format!("{name} is a utility: start it by its name, not with {who}"),
        );
        return None;
    }
    let refs: Vec<&str> = prog_args.iter().map(String::as_str).collect();
    let mut blob = [0u8; spawnargs::MAX_BYTES];
    if let Err(e) = spawnargs::encode(&refs, &mut blob) {
        let why = match e {
            spawnargs::ArgsError::TooMany => {
                format!("too many arguments (at most {})", spawnargs::MAX_ARGS)
            }
            spawnargs::ArgsError::TooLong | spawnargs::ArgsError::NoSpace => format!(
                "arguments too long (at most {} bytes in all, counting one per argument)",
                spawnargs::MAX_BYTES
            ),
            spawnargs::ArgsError::BadString | spawnargs::ArgsError::Unterminated => {
                "invalid argument".into()
            }
        };
        Shell::err(sys, who, &why);
        return None;
    }
    match sys.spawn(name, prog_args) {
        Ok(pid) => {
            sh.children.push(pid);
            Some(pid)
        }
        Err(fsproto::wire::ENOENT) => {
            Shell::err(sys, who, &format!("{name}: no such program"));
            None
        }
        Err(e) => {
            Shell::err(sys, who, &format!("{name}: {}", errmsg(e)));
            None
        }
    }
}

fn run_program<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    let Some(pid) = spawn_raw(sh, sys, "run", args) else {
        return 2;
    };
    match sh.wait_for(sys, pid) {
        Ok(code) => status_of(code),
        Err(e) => {
            Shell::err(sys, "run", &format!("waiting for {pid}: {}", errmsg(e)));
            1
        }
    }
}

fn bg<P: Procs>(sh: &mut Shell, sys: &mut P, args: &[String]) -> i32 {
    let Some(pid) = spawn_raw(sh, sys, "bg", args) else {
        return 2;
    };
    sh.last_bg = Some(pid);
    sh.jobs.push((pid, args[0].clone()));
    say(sys, &format!("[{pid}] {}\n", args[0]));
    0
}
