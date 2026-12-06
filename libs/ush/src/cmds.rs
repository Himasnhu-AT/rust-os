//! The built-in utilities. Every command returns its exit status: 0 success, 1 failure, 2 misuse,
//! 127 not found (as in POSIX shells).
use crate::path::{basename, is_ancestor_or_same, join, resolve};
use crate::{CHUNK, Cx, E, ESRCH, ReadErr, Shell, Sys, errmsg, read_all};
use alloc::{format, string::String, vec::Vec};
use fsproto::wire::*;

/// Most directory entries `ls` will list in one directory.
const LS_MAX: usize = 4096;

const HELP: &str = "built-ins: echo cat ls cp mv rm mkdir rmdir touch pwd cd stat wc head tail grep\n\
                    processes: ps kill run bg wait sleep uptime id\n\
                    shell: sh true false exit help\n\
                    syntax: ; && || | < > >> 'quotes' \"quotes\" $? $!  (no wildcards, variables, 2>, &)\n";

pub(crate) fn dispatch<S: Sys>(cx: &mut Cx<'_, S>, name: &str, args: &[String]) -> i32 {
    match name {
        "echo" => echo(cx, args),
        "cat" => cat(cx, args),
        "ls" => ls(cx, args),
        "cp" => cp(cx, args),
        "mv" => mv(cx, args),
        "rm" => rm(cx, args),
        "mkdir" => mkdir(cx, args),
        "rmdir" => rmdir(cx, args),
        "touch" => touch(cx, args),
        "pwd" => pwd(cx, args),
        "cd" => cd(cx, args),
        "stat" => stat(cx, args),
        "wc" => wc(cx, args),
        "head" => head_tail(cx, "head", args),
        "tail" => head_tail(cx, "tail", args),
        "grep" => grep(cx, args),
        "ps" => ps(cx, args),
        "kill" => kill(cx, args),
        "run" => run(cx, args),
        "bg" => bg(cx, args),
        "wait" => wait(cx, args),
        "sleep" => sleep(cx, args),
        "uptime" => uptime(cx, args),
        "id" => id(cx, args),
        "sh" => sh(cx, args),
        "true" => no_args(cx, "true", args, 0),
        "false" => no_args(cx, "false", args, 1),
        "exit" => exit(cx, args),
        "help" => no_args_then(cx, "help", args, |cx| cx.put_str(HELP)),
        _ => {
            cx.err(
                name,
                "command not found (programs are started with 'run NAME')",
            );
            127
        }
    }
}

/// Strict decimal: digits only (no sign, no spaces), no overflow.
fn num(s: &str) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Leading options: each argument starting with '-' (and longer than "-") is a cluster of flags that
/// must all be in `allowed`; "--" ends them.
fn opts<'a>(args: &'a [String], allowed: &str) -> Result<(Vec<char>, &'a [String]), String> {
    let mut flags = Vec::new();
    let mut i = 0;
    while let Some(a) = args.get(i) {
        if a == "--" {
            i += 1;
            break;
        }
        if !a.starts_with('-') || a.len() == 1 {
            break;
        }
        for c in a[1..].chars() {
            if !allowed.contains(c) {
                return Err(format!("invalid option -- '{c}'"));
            }
            flags.push(c);
        }
        i += 1;
    }
    Ok((flags, &args[i..]))
}

macro_rules! parse_opts {
    ($cx:expr, $who:expr, $args:expr, $allowed:expr) => {
        match opts($args, $allowed) {
            Ok(v) => v,
            Err(m) => {
                $cx.err($who, &m);
                return 2;
            }
        }
    };
}

fn no_args<S: Sys>(cx: &mut Cx<'_, S>, who: &str, args: &[String], status: i32) -> i32 {
    no_args_then(cx, who, args, |_| true).max(status)
}

fn no_args_then<S: Sys>(
    cx: &mut Cx<'_, S>,
    who: &str,
    args: &[String],
    f: impl FnOnce(&mut Cx<'_, S>) -> bool,
) -> i32 {
    if !args.is_empty() {
        cx.err(who, "takes no arguments");
        return 2;
    }
    if f(cx) { 0 } else { 1 }
}

fn abs<S: Sys>(cx: &mut Cx<'_, S>, who: &str, arg: &str) -> Option<String> {
    match resolve(&cx.sh.cwd, arg) {
        Ok(p) => Some(p),
        Err(e) => {
            cx.err_path(who, arg, e);
            None
        }
    }
}

/// Reads a file in chunks, handing each to `f`; stops early (Ok) when f returns false.
fn for_chunks<S: Sys>(
    cx: &mut Cx<'_, S>,
    path: &str,
    mut f: impl FnMut(&mut Cx<'_, S>, &[u8]) -> bool,
) -> Result<(), E> {
    let fh = cx.sys.open(path, O_READ)?;
    let mut buf = alloc::vec![0u8; CHUNK];
    let mut off = 0u64;
    let res = loop {
        match cx.sys.read(&fh, off, &mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                off += n as u64;
                if !f(cx, &buf[..n]) {
                    break Ok(());
                }
            }
            Err(e) => break Err(e),
        }
    };
    let closed = cx.sys.close(fh);
    res?;
    closed
}

fn echo<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (nl, rest) = match args.first().map(String::as_str) {
        Some("-n") => (false, &args[1..]),
        _ => (true, args),
    };
    let mut line = rest.join(" ");
    if nl {
        line.push('\n');
    }
    if cx.put_str(&line) { 0 } else { 1 }
}

fn pwd<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let line = format!("{}\n", cx.sh.cwd);
    no_args_then(cx, "pwd", args, |cx| cx.put_str(&line))
}

fn cd<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    if args.len() > 1 {
        cx.err("cd", "too many arguments");
        return 2;
    }
    let target = args.first().map(String::as_str).unwrap_or("/");
    let Some(p) = abs(cx, "cd", target) else {
        return 1;
    };
    match cx.sys.stat(&p) {
        Ok(st) if st.kind == b'd' => {
            cx.sh.cwd = p;
            0
        }
        Ok(_) => {
            cx.err_path("cd", target, ENOTDIR);
            1
        }
        Err(e) => {
            cx.err_path("cd", target, e);
            1
        }
    }
}

fn perm(mode: u16) -> String {
    let mut s = String::new();
    for (i, c) in "rwxrwxrwx".chars().enumerate() {
        s.push(if mode & (0o400 >> i) != 0 { c } else { '-' });
    }
    s
}

fn list_dir<S: Sys>(cx: &mut Cx<'_, S>, path: &str) -> Result<Vec<String>, E> {
    let mut names = Vec::new();
    let mut i = 0u32;
    while let Some(n) = cx.sys.read_dir(path, i)? {
        if names.len() >= LS_MAX {
            return Err(ENOSPC);
        }
        names.push(n);
        i += 1;
    }
    names.sort();
    Ok(names)
}

fn ls<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (flags, rest) = parse_opts!(cx, "ls", args, "l");
    let long = flags.contains(&'l');
    let dot = [String::from(".")];
    let targets = if rest.is_empty() { &dot[..] } else { rest };
    let mut status = 0;
    for (i, t) in targets.iter().enumerate() {
        let Some(p) = abs(cx, "ls", t) else {
            status = 1;
            continue;
        };
        let st = match cx.sys.stat(&p) {
            Ok(s) => s,
            Err(e) => {
                cx.err_path("ls", t, e);
                status = 1;
                continue;
            }
        };
        let mut ok = true;
        if st.kind != b'd' {
            let line = if long {
                format!("{}{} {:>8} {t}\n", st.kind as char, perm(st.mode), st.size)
            } else {
                format!("{t}\n")
            };
            ok = cx.put_str(&line);
        } else {
            if targets.len() > 1 {
                if i > 0 {
                    cx.put_str("\n");
                }
                cx.put_str(&format!("{t}:\n"));
            }
            match list_dir(cx, &p) {
                Err(e) => {
                    let msg = if e == ENOSPC {
                        format!("more than {LS_MAX} entries")
                    } else {
                        String::from(errmsg(e))
                    };
                    cx.err("ls", &format!("{t}: {msg}"));
                    status = 1;
                }
                Ok(names) => {
                    for n in names {
                        let line = if long {
                            let child = join(&p, &n).and_then(|c| cx.sys.stat(&c));
                            match child {
                                Ok(s) => format!(
                                    "{}{} {:>8} {n}\n",
                                    s.kind as char,
                                    perm(s.mode),
                                    s.size
                                ),
                                Err(e) => {
                                    cx.err_path("ls", &n, e);
                                    status = 1;
                                    continue;
                                }
                            }
                        } else {
                            format!("{n}\n")
                        };
                        if !cx.put_str(&line) {
                            ok = false;
                            break;
                        }
                    }
                }
            }
        }
        if !ok {
            return 1;
        }
    }
    status
}

fn cat<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (_, rest) = parse_opts!(cx, "cat", args, "");
    let dash = [String::from("-")];
    let files = if rest.is_empty() { &dash[..] } else { rest };
    let mut status = 0;
    for f in files {
        if f == "-" {
            let data = cx.stdin;
            if !cx.put(data) {
                return 1;
            }
            continue;
        }
        let Some(p) = abs(cx, "cat", f) else {
            status = 1;
            continue;
        };
        if let Err(e) = for_chunks(cx, &p, |cx, c| cx.put(c)) {
            cx.err_path("cat", f, e);
            status = 1;
        }
    }
    status
}

fn is_dir<S: Sys>(cx: &mut Cx<'_, S>, p: &str) -> bool {
    cx.sys.stat(p).is_ok_and(|s| s.kind == b'd')
}

/// Copies one file: opens the target with O_TRUNC, so the caller must have ruled out source == target.
fn copy_file<S: Sys>(cx: &mut Cx<'_, S>, from: &str, to: &str) -> Result<(), (bool, E)> {
    let src = cx.sys.open(from, O_READ).map_err(|e| (true, e))?;
    let dst = match cx.sys.open(to, O_WRITE | O_CREATE | O_TRUNC) {
        Ok(d) => d,
        Err(e) => {
            let _ = cx.sys.close(src);
            return Err((false, e));
        }
    };
    let mut buf = alloc::vec![0u8; CHUNK];
    let mut off = 0u64;
    let res = loop {
        match cx.sys.read(&src, off, &mut buf) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                if let Err(e) = cx.sys.write(&dst, off, &buf[..n]) {
                    break Err((false, e));
                }
                off += n as u64;
            }
            Err(e) => break Err((true, e)),
        }
    };
    let c1 = cx.sys.close(src);
    let c2 = cx.sys.close(dst);
    res?;
    c1.map_err(|e| (true, e))?;
    c2.map_err(|e| (false, e))
}

/// One cp/mv source: (as typed, absolute path, absolute target).
type Job = (String, String, String);

/// Splits "SRC... DST" and resolves where each source goes.
fn src_dst<S: Sys>(cx: &mut Cx<'_, S>, who: &str, rest: &[String]) -> Option<(Vec<Job>, bool)> {
    if rest.len() < 2 {
        cx.err(who, "usage: SRC... DST");
        return None;
    }
    let dst_arg = &rest[rest.len() - 1];
    let Some(dst) = abs(cx, who, dst_arg) else {
        return Some((Vec::new(), false));
    };
    let dst_dir = is_dir(cx, &dst);
    if rest.len() > 2 && !dst_dir {
        cx.err(who, &format!("{dst_arg}: not a directory"));
        return None;
    }
    let mut out = Vec::new();
    let mut ok = true;
    for s in &rest[..rest.len() - 1] {
        let Some(sp) = abs(cx, who, s) else {
            ok = false;
            continue;
        };
        let target = if dst_dir {
            match join(&dst, basename(&sp)) {
                Ok(t) => t,
                Err(e) => {
                    cx.err_path(who, s, e);
                    ok = false;
                    continue;
                }
            }
        } else {
            dst.clone()
        };
        out.push((s.clone(), sp, target));
    }
    Some((out, ok))
}

fn cp<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (_, rest) = parse_opts!(cx, "cp", args, "");
    let Some((jobs, mut ok)) = src_dst(cx, "cp", rest) else {
        return 2;
    };
    for (arg, from, to) in jobs {
        match cx.sys.stat(&from) {
            Ok(s) if s.kind == b'd' => {
                cx.err(
                    "cp",
                    &format!("{arg}: is a directory (cp -r is not supported)"),
                );
                ok = false;
                continue;
            }
            Ok(_) => {}
            Err(e) => {
                cx.err_path("cp", &arg, e);
                ok = false;
                continue;
            }
        }
        if from == to {
            cx.err("cp", &format!("{arg}: source and target are the same file"));
            ok = false;
            continue;
        }
        if let Err((at_source, e)) = copy_file(cx, &from, &to) {
            let p = if at_source { &arg } else { &to };
            cx.err_path("cp", p, e);
            ok = false;
        }
    }
    if ok { 0 } else { 1 }
}

fn mv<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (_, rest) = parse_opts!(cx, "mv", args, "");
    let Some((jobs, mut ok)) = src_dst(cx, "mv", rest) else {
        return 2;
    };
    for (arg, from, to) in jobs {
        if vfs::is_system_path(&from) {
            cx.err(
                "mv",
                &format!("refusing to move protected system path '{from}'"),
            );
            ok = false;
        } else if from == to {
            cx.err("mv", &format!("{arg}: source and target are the same file"));
            ok = false;
        } else if let Err(e) = cx.sys.rename(&from, &to) {
            err_refusable(cx, "mv", &arg, e);
            ok = false;
        }
    }
    if ok { 0 } else { 1 }
}

/// Reports a failed removal or move; EPERM from the file service is the system-path protection.
fn err_refusable<S: Sys>(cx: &mut Cx<'_, S>, who: &str, path: &str, e: E) {
    if e == EPERM {
        cx.err(
            who,
            &format!("{path}: protected system path ({})", errmsg(e)),
        );
    } else {
        cx.err_path(who, path, e);
    }
}

/// Removes a directory and everything below it that the file service allows. Each failure is
/// reported on its own line and the walk continues with the siblings (a refused entry stays, so
/// the next index moves on past it). Returns true when dir itself is gone. Depth is bounded by
/// the path length limit.
fn remove_tree<S: Sys>(cx: &mut Cx<'_, S>, dir: &str) -> bool {
    if vfs::is_system_path(dir) {
        cx.err(
            "rm",
            &format!("refusing to remove protected system path '{dir}'"),
        );
        return false;
    }
    let mut kept = 0u32;
    loop {
        let n = match cx.sys.read_dir(dir, kept) {
            Ok(Some(n)) => n,
            Ok(None) => break,
            Err(e) => {
                err_refusable(cx, "rm", dir, e);
                return false;
            }
        };
        let child = match join(dir, &n) {
            Ok(c) => c,
            Err(e) => {
                err_refusable(cx, "rm", dir, e);
                kept += 1;
                continue;
            }
        };
        let gone = match cx.sys.stat(&child) {
            Err(e) => {
                err_refusable(cx, "rm", &child, e);
                false
            }
            Ok(st) if st.kind == b'd' => remove_tree(cx, &child),
            Ok(_) => match cx.sys.unlink(&child) {
                Ok(()) => true,
                Err(e) => {
                    err_refusable(cx, "rm", &child, e);
                    false
                }
            },
        };
        if !gone {
            kept += 1;
        }
    }
    if kept > 0 {
        // the refusals were reported above; the directory cannot be empty
        return false;
    }
    match cx.sys.rmdir(dir) {
        Ok(()) => true,
        Err(e) => {
            err_refusable(cx, "rm", dir, e);
            false
        }
    }
}

fn rm<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (flags, rest) = parse_opts!(cx, "rm", args, "rf");
    let (recursive, force) = (flags.contains(&'r'), flags.contains(&'f'));
    if rest.is_empty() {
        if force {
            return 0;
        }
        cx.err("rm", "missing operand");
        return 2;
    }
    let mut status = 0;
    for a in rest {
        let Some(p) = abs(cx, "rm", a) else {
            status = 1;
            continue;
        };
        // -f never softens this
        if vfs::is_system_path(&p) {
            cx.err(
                "rm",
                &format!("refusing to remove protected system path '{p}' (given as '{a}')"),
            );
            status = 1;
            continue;
        }
        if is_ancestor_or_same(&p, &cx.sh.cwd) {
            cx.err(
                "rm",
                &format!("{a}: refusing to remove the current directory or one of its parents"),
            );
            status = 1;
            continue;
        }
        let st = match cx.sys.stat(&p) {
            Ok(s) => s,
            Err(ENOENT) if force => continue,
            Err(e) => {
                cx.err_path("rm", a, e);
                status = 1;
                continue;
            }
        };
        let ok = if st.kind != b'd' {
            match cx.sys.unlink(&p) {
                Ok(()) => true,
                Err(e) => {
                    err_refusable(cx, "rm", &p, e);
                    false
                }
            }
        } else if recursive {
            remove_tree(cx, &p)
        } else {
            cx.err("rm", &format!("{a}: is a directory (use -r)"));
            false
        };
        if !ok {
            status = 1;
        }
    }
    status
}

fn mkdir<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (flags, rest) = parse_opts!(cx, "mkdir", args, "p");
    if rest.is_empty() {
        cx.err("mkdir", "missing operand");
        return 2;
    }
    let parents = flags.contains(&'p');
    let mut status = 0;
    for a in rest {
        let Some(p) = abs(cx, "mkdir", a) else {
            status = 1;
            continue;
        };
        let res = if parents {
            mkdir_p(cx, &p)
        } else {
            cx.sys.mkdir(&p)
        };
        if let Err(e) = res {
            cx.err_path("mkdir", a, e);
            status = 1;
        }
    }
    status
}

fn mkdir_p<S: Sys>(cx: &mut Cx<'_, S>, path: &str) -> Result<(), E> {
    let mut cur = String::new();
    for comp in path.split('/').filter(|c| !c.is_empty()) {
        cur.push('/');
        cur.push_str(comp);
        match cx.sys.stat(&cur) {
            Ok(s) if s.kind == b'd' => {}
            Ok(_) => return Err(if cur == path { EEXIST } else { ENOTDIR }),
            Err(ENOENT) => cx.sys.mkdir(&cur)?,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn rmdir<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (_, rest) = parse_opts!(cx, "rmdir", args, "");
    if rest.is_empty() {
        cx.err("rmdir", "missing operand");
        return 2;
    }
    let mut status = 0;
    for a in rest {
        let Some(p) = abs(cx, "rmdir", a) else {
            status = 1;
            continue;
        };
        if vfs::is_system_path(&p) {
            cx.err(
                "rmdir",
                &format!("refusing to remove protected system path '{p}'"),
            );
            status = 1;
            continue;
        }
        if let Err(e) = cx.sys.rmdir(&p) {
            err_refusable(cx, "rmdir", a, e);
            status = 1;
        }
    }
    status
}

/// Creates missing files. The file service keeps no timestamps, so an existing file is left alone.
fn touch<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (_, rest) = parse_opts!(cx, "touch", args, "");
    if rest.is_empty() {
        cx.err("touch", "missing operand");
        return 2;
    }
    let mut status = 0;
    for a in rest {
        let Some(p) = abs(cx, "touch", a) else {
            status = 1;
            continue;
        };
        match cx.sys.open(&p, O_WRITE | O_CREATE) {
            Ok(f) => {
                if let Err(e) = cx.sys.close(f) {
                    cx.err_path("touch", a, e);
                    status = 1;
                }
            }
            Err(e) => {
                cx.err_path("touch", a, e);
                status = 1;
            }
        }
    }
    status
}

fn stat<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (_, rest) = parse_opts!(cx, "stat", args, "");
    if rest.is_empty() {
        cx.err("stat", "missing operand");
        return 2;
    }
    let mut status = 0;
    for a in rest {
        let Some(p) = abs(cx, "stat", a) else {
            status = 1;
            continue;
        };
        match cx.sys.stat(&p) {
            Ok(s) => {
                let kind = match s.kind {
                    b'd' => "directory",
                    b'l' => "symlink",
                    _ => "file",
                };
                if !cx.put_str(&format!(
                    "{p}: {kind}, {} bytes, mode {:o}, {} links\n",
                    s.size, s.mode, s.nlink
                )) {
                    return 1;
                }
            }
            Err(e) => {
                cx.err_path("stat", a, e);
                status = 1;
            }
        }
    }
    status
}

/// The data of the single optional file operand, or standard input.
fn input<S: Sys>(cx: &mut Cx<'_, S>, who: &str, rest: &[String]) -> Result<Vec<u8>, i32> {
    match rest {
        [] => Ok(cx.stdin.to_vec()),
        [f] => {
            let p = abs(cx, who, f).ok_or(1)?;
            let max = cx.sh.pipe_max;
            read_all(cx.sys, &p, max).map_err(|e| {
                match e {
                    ReadErr::NotUtf8 => {}
                    _ => cx.err(who, &format!("{f}: {}", e.text(max))),
                }
                1
            })
        }
        _ => {
            cx.err(who, "only one file operand is supported");
            Err(2)
        }
    }
}

fn wc<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (flags, rest) = parse_opts!(cx, "wc", args, "lwc");
    let all = flags.is_empty();
    let pick = |c: char| all || flags.contains(&c);
    let count = |data: &[u8], c: &mut [u64; 3], in_word: &mut bool| {
        for &b in data {
            c[2] += 1;
            if b == b'\n' {
                c[0] += 1;
            }
            let ws = b.is_ascii_whitespace();
            if !ws && !*in_word {
                c[1] += 1;
            }
            *in_word = !ws;
        }
    };
    let fmt = |c: &[u64; 3], name: &str| {
        let mut parts: Vec<String> = Vec::new();
        for (i, k) in ['l', 'w', 'c'].into_iter().enumerate() {
            if pick(k) {
                parts.push(format!("{}", c[i]));
            }
        }
        if !name.is_empty() {
            parts.push(name.into());
        }
        parts.join(" ") + "\n"
    };
    let mut status = 0;
    let mut total = [0u64; 3];
    if rest.is_empty() {
        let mut c = [0u64; 3];
        count(cx.stdin, &mut c, &mut false);
        return if cx.put_str(&fmt(&c, "")) { 0 } else { 1 };
    }
    for f in rest {
        let Some(p) = abs(cx, "wc", f) else {
            status = 1;
            continue;
        };
        let mut c = [0u64; 3];
        let mut in_word = false;
        if let Err(e) = for_chunks(cx, &p, |_, d| {
            count(d, &mut c, &mut in_word);
            true
        }) {
            cx.err_path("wc", f, e);
            status = 1;
            continue;
        }
        for i in 0..3 {
            total[i] += c[i];
        }
        if !cx.put_str(&fmt(&c, f)) {
            return 1;
        }
    }
    if rest.len() > 1 && !cx.put_str(&fmt(&total, "total")) {
        return 1;
    }
    status
}

fn lines(data: &[u8]) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = data.split_inclusive(|&b| b == b'\n').collect();
    if v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v
}

fn head_tail<S: Sys>(cx: &mut Cx<'_, S>, who: &str, args: &[String]) -> i32 {
    let (n, rest) = match args {
        [flag, n, rest @ ..] if flag == "-n" => {
            match num(n).and_then(|v| usize::try_from(v).ok()) {
                Some(v) => (v, rest),
                None => {
                    cx.err(who, &format!("invalid number of lines: '{n}'"));
                    return 2;
                }
            }
        }
        [flag] if flag == "-n" => {
            cx.err(who, "option requires an argument -- 'n'");
            return 2;
        }
        _ => (10, args),
    };
    if rest
        .first()
        .is_some_and(|a| a.starts_with('-') && a.len() > 1)
    {
        cx.err(who, &format!("invalid option -- '{}'", &rest[0][1..]));
        return 2;
    }
    let data = match input(cx, who, rest) {
        Ok(d) => d,
        Err(s) => return s,
    };
    let ls = lines(&data);
    let chosen = if who == "head" {
        &ls[..n.min(ls.len())]
    } else {
        &ls[ls.len().saturating_sub(n)..]
    };
    for l in chosen {
        if !cx.put(l) {
            return 1;
        }
    }
    0
}

fn grep<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let (flags, rest) = parse_opts!(cx, "grep", args, "vcn");
    let Some((pat, files)) = rest.split_first() else {
        cx.err(
            "grep",
            "usage: grep [-vcn] PATTERN [FILE]  (fixed string, no regular expressions)",
        );
        return 2;
    };
    let data = match input(cx, "grep", files) {
        Ok(d) => d,
        Err(_) => return 2,
    };
    let (invert, count, number) = (
        flags.contains(&'v'),
        flags.contains(&'c'),
        flags.contains(&'n'),
    );
    let pat = pat.as_bytes();
    let mut matched = 0u64;
    for (i, l) in lines(&data).into_iter().enumerate() {
        let body = l.strip_suffix(b"\n").unwrap_or(l);
        let hit = pat.is_empty() || body.windows(pat.len()).any(|w| w == pat);
        if hit == invert {
            continue;
        }
        matched += 1;
        if !count {
            let mut out = Vec::new();
            if number {
                out.extend_from_slice(format!("{}:", i + 1).as_bytes());
            }
            out.extend_from_slice(body);
            out.push(b'\n');
            if !cx.put(&out) {
                return 2;
            }
        }
    }
    if count && !cx.put_str(&format!("{matched}\n")) {
        return 2;
    }
    if matched > 0 { 0 } else { 1 }
}

fn ps<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    if !args.is_empty() {
        cx.err("ps", "takes no arguments");
        return 2;
    }
    let list = match cx.sys.ps() {
        Ok(l) => l,
        Err(e) => {
            cx.err("ps", errmsg(e));
            return 1;
        }
    };
    let mut out = String::from("  PID S   TICKS NAME\n");
    for p in list {
        let cut = if p.flags & psinfo::FLAG_NAME_CUT != 0 {
            "+"
        } else {
            ""
        };
        out.push_str(&format!(
            "{:>5} {} {:>7} {}{cut}\n",
            p.pid,
            p.state_char(),
            p.ticks,
            p.name()
        ));
    }
    if cx.put_str(&out) { 0 } else { 1 }
}

fn pid_arg<S: Sys>(cx: &mut Cx<'_, S>, who: &str, args: &[String]) -> Option<u64> {
    match args {
        [a] => match num(a) {
            Some(p) => Some(p),
            None => {
                cx.err(who, &format!("{a}: not a process id"));
                None
            }
        },
        _ => {
            cx.err(who, "usage: PID");
            None
        }
    }
}

fn kill<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let Some(pid) = pid_arg(cx, "kill", args) else {
        return 2;
    };
    match cx.sys.kill(pid) {
        Ok(()) => 0,
        Err(ESRCH) => {
            cx.err(
                "kill",
                &format!(
                    "{pid}: not a child of this shell (only processes it started can be killed)"
                ),
            );
            1
        }
        Err(e) => {
            cx.err("kill", &format!("{pid}: {}", errmsg(e)));
            1
        }
    }
}

fn spawn<S: Sys>(cx: &mut Cx<'_, S>, who: &str, args: &[String]) -> Option<u64> {
    let Some((name, prog_args)) = args.split_first() else {
        cx.err(who, "usage: NAME [ARG...]");
        return None;
    };
    let refs: Vec<&str> = prog_args.iter().map(String::as_str).collect();
    let mut blob = [0u8; spawnargs::MAX_BYTES];
    if let Err(e) = spawnargs::encode(&refs, &mut blob) {
        let why = match e {
            spawnargs::ArgsError::TooMany => {
                format!("too many arguments (at most {})", spawnargs::MAX_ARGS)
            }
            spawnargs::ArgsError::TooLong | spawnargs::ArgsError::NoSpace => {
                format!(
                    "arguments too long (at most {} bytes in all, counting one per argument)",
                    spawnargs::MAX_BYTES
                )
            }
            spawnargs::ArgsError::BadString | spawnargs::ArgsError::Unterminated => {
                "invalid argument".into()
            }
        };
        cx.err(who, &why);
        return None;
    }
    match cx.sys.spawn(name, prog_args) {
        Ok(pid) => {
            cx.sh.children.push(pid);
            Some(pid)
        }
        Err(ENOENT) => {
            cx.err(who, &format!("{name}: no such program"));
            None
        }
        Err(e) => {
            cx.err_path(who, name, e);
            None
        }
    }
}

fn status_of(code: i64) -> i32 {
    i32::try_from(code).unwrap_or(i32::MAX)
}

fn run<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let Some(pid) = spawn(cx, "run", args) else {
        return 2;
    };
    match cx.sh.wait_for(cx.sys, pid) {
        Ok(code) => status_of(code),
        Err(e) => {
            cx.err("run", &format!("waiting for {pid}: {}", errmsg(e)));
            1
        }
    }
}

fn bg<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let Some(pid) = spawn(cx, "bg", args) else {
        return 2;
    };
    cx.sh.last_bg = Some(pid);
    if cx.put_str(&format!("[{pid}] {}\n", args[0])) {
        0
    } else {
        1
    }
}

fn wait<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    if args.is_empty() {
        while !cx.sh.children.is_empty() {
            let pids = cx.sh.children.clone();
            for p in pids {
                if let Err(e) = cx.sh.wait_for(cx.sys, p) {
                    cx.err("wait", &format!("{p}: {}", errmsg(e)));
                    return 1;
                }
            }
        }
        return 0;
    }
    let Some(pid) = pid_arg(cx, "wait", args) else {
        return 2;
    };
    match cx.sh.wait_for(cx.sys, pid) {
        Ok(code) => status_of(code),
        Err(ESRCH) => {
            cx.err(
                "wait",
                &format!("{pid}: not a child of this shell (or already waited for)"),
            );
            127
        }
        Err(e) => {
            cx.err("wait", &format!("{pid}: {}", errmsg(e)));
            1
        }
    }
}

fn sleep<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let [ms] = args else {
        cx.err("sleep", "usage: sleep MILLISECONDS");
        return 2;
    };
    let Some(ms) = num(ms) else {
        cx.err("sleep", &format!("{ms}: not a number of milliseconds"));
        return 2;
    };
    match cx.sys.sleep_ms(ms) {
        Ok(()) => 0,
        Err(e) => {
            cx.err("sleep", errmsg(e));
            1
        }
    }
}

fn id<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    if !args.is_empty() {
        cx.err("id", "usage: id");
        return 2;
    }
    match cx.sys.whoami() {
        Ok((uid, gid)) => {
            if cx.put_str(&format!("uid={uid} gid={gid}\n")) {
                0
            } else {
                1
            }
        }
        Err(e) => {
            cx.err("id", errmsg(e));
            1
        }
    }
}

fn uptime<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let ms = cx.sys.uptime_ms();
    no_args_then(cx, "uptime", args, |cx| {
        cx.put_str(&format!("up {ms} ms\n"))
    })
}

fn exit<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let code = match args {
        [] => cx.sh.status,
        [a] => match num(a).and_then(|v| u8::try_from(v).ok()) {
            Some(v) => i32::from(v),
            None => {
                cx.err("exit", &format!("{a}: not an exit status (0-255)"));
                return 2;
            }
        },
        _ => {
            cx.err("exit", "too many arguments");
            return 2;
        }
    };
    cx.sh.exit = Some(code);
    code
}

/// Runs a script file in this shell (like `.` in POSIX shells: `cd` and `exit` affect the caller).
fn sh<S: Sys>(cx: &mut Cx<'_, S>, args: &[String]) -> i32 {
    let [f] = args else {
        cx.err("sh", "usage: sh FILE");
        return 2;
    };
    if cx.sh.depth >= cx.sh.max_depth {
        cx.err(
            "sh",
            &format!("{f}: scripts nested more than {} deep", cx.sh.max_depth),
        );
        return 1;
    }
    let Some(p) = abs(cx, "sh", f) else { return 1 };
    let max = cx.sh.pipe_max;
    let text = match read_all(cx.sys, &p, max)
        .and_then(|d| String::from_utf8(d).map_err(|_| ReadErr::NotUtf8))
    {
        Ok(t) => t,
        Err(e) => {
            cx.err("sh", &format!("{f}: {}", e.text(max)));
            return 1;
        }
    };
    cx.sh.depth += 1;
    let status = Shell::run_script(cx.sh, cx.sys, &p, &text);
    cx.sh.depth -= 1;
    status
}
