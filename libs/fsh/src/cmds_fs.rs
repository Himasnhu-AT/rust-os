//! File and directory commands.
use crate::opts::Opts;
use crate::util::{human, mode_string, simple_glob, strftime};
use crate::{CmdFn, Host, Io, Shell};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
use vfs::{Errno, Kind, Stat};

pub(crate) const TABLE: &[(&str, CmdFn)] = &[
    ("ls", ls),
    ("cd", cd),
    ("pwd", pwd),
    ("mkdir", mkdir),
    ("rmdir", rmdir),
    ("touch", touch),
    ("rm", rm),
    ("cp", cp),
    ("mv", mv),
    ("ln", ln),
    ("readlink", readlink),
    ("realpath", realpath),
    ("basename", basename),
    ("dirname", dirname),
    ("stat", stat),
    ("chmod", chmod),
    ("chown", chown),
    ("chgrp", chgrp),
    ("cat", cat),
    ("find", find),
    ("du", du),
    ("df", df),
    ("tree", tree),
    ("file", file),
    ("mktemp", mktemp),
    ("truncate", truncate),
    ("sync", sync),
    ("unlink", unlink),
];

fn fail(io: &mut Io, cmd: &str, what: &str, e: Errno) {
    io.error(cmd, &format!("{what}: {}", e.msg()));
}

fn fmt_time(t: u64) -> String {
    strftime("%F %T.000000000 +0000", t)
}

// ------------------------------------------------------------------ ls

struct Ent {
    name: String,
    st: Stat,
    target: Option<String>,
}

fn ls(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "ls", &argv[1..], "", "aAlhR1dFtrSf");
    let cwd = sh.cwd.clone();
    let targets: Vec<String> = if o.pos.is_empty() {
        vec![".".into()]
    } else {
        o.pos.clone()
    };
    let multi = targets.len() > 1 || o.has('R');
    let mut status = 0;
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for t in &targets {
        let follow = !(o.has('l') || o.has('d'));
        match sh.vfs.stat(&cwd, t, follow) {
            Err(e) => {
                io.error("ls", &format!("cannot access '{t}': {}", e.msg()));
                status = 2;
            }
            Ok(st) if st.kind == 'd' && !o.has('d') => dirs.push(t.clone()),
            Ok(st) => {
                let target = if st.kind == 'l' {
                    sh.vfs.readlink(&cwd, t).ok()
                } else {
                    None
                };
                files.push(Ent {
                    name: t.clone(),
                    st,
                    target,
                });
            }
        }
    }
    let had_files = !files.is_empty();
    if had_files {
        print_entries(sh, io, &mut files, &o, false);
    }
    let mut first = !had_files;
    for d in dirs {
        if !first {
            io.put("\n");
        }
        first = false;
        list_dir(sh, io, &d, &d, &o, multi);
    }
    status
}

fn list_dir(sh: &mut Shell, io: &mut Io, path: &str, display: &str, o: &Opts, header: bool) {
    let cwd = sh.cwd.clone();
    let Ok(ino) = sh.vfs.resolve(&cwd, path, true) else {
        return;
    };
    let entries = match sh.vfs.readdir(ino) {
        Ok(e) => e,
        Err(e) => {
            io.error(
                "ls",
                &format!("cannot open directory '{display}': {}", e.msg()),
            );
            return;
        }
    };
    if header {
        io.line(&format!("{display}:"));
    }
    let mut ents = Vec::new();
    let all = o.has('a') || o.has('f');
    if all {
        for dot in [".", ".."] {
            if let Ok(st) = sh.vfs.stat(&cwd, &format!("{path}/{dot}"), true) {
                ents.push(Ent {
                    name: dot.into(),
                    st,
                    target: None,
                });
            }
        }
    }
    for (name, ino) in &entries {
        if name.starts_with('.') && !all && !o.has('A') {
            continue;
        }
        if let Ok(st) = sh.vfs.stat_ino(*ino) {
            let target = if st.kind == 'l' {
                sh.vfs.readlink(&cwd, &format!("{path}/{name}")).ok()
            } else {
                None
            };
            ents.push(Ent {
                name: name.clone(),
                st,
                target,
            });
        }
    }
    print_entries(sh, io, &mut ents, o, true);
    if o.has('R') {
        let mut subs: Vec<String> = ents
            .iter()
            .filter(|e| e.st.kind == 'd' && e.name != "." && e.name != "..")
            .map(|e| e.name.clone())
            .collect();
        subs.sort();
        for s in subs {
            io.put("\n");
            list_dir(
                sh,
                io,
                &format!("{path}/{s}"),
                &format!("{display}/{s}"),
                o,
                true,
            );
        }
    }
}

fn print_entries(sh: &Shell, io: &mut Io, ents: &mut Vec<Ent>, o: &Opts, in_dir: bool) {
    if !o.has('f') {
        ents.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.name.cmp(&b.name))
        });
        if o.has('t') {
            ents.sort_by(|a, b| b.st.mtime.cmp(&a.st.mtime));
        }
        if o.has('S') {
            ents.sort_by(|a, b| b.st.size.cmp(&a.st.size));
        }
        if o.has('r') {
            ents.reverse();
        }
    }
    let suffix = |e: &Ent| -> &str {
        if !o.has('F') {
            ""
        } else if e.st.kind == 'd' {
            "/"
        } else if e.st.kind == 'l' {
            "@"
        } else if e.st.mode & 0o111 != 0 {
            "*"
        } else {
            ""
        }
    };
    if o.has('l') {
        let now = sh.vfs.now;
        let size_of = |e: &Ent| {
            if o.has('h') {
                human(e.st.size as u64)
            } else {
                e.st.size.to_string()
            }
        };
        if in_dir {
            let blocks: usize = ents.iter().map(|e| e.st.size.div_ceil(4096) * 4).sum();
            io.line(&format!("total {blocks}"));
        }
        let wn = ents
            .iter()
            .map(|e| e.st.nlink.to_string().len())
            .max()
            .unwrap_or(1);
        let wu = ents
            .iter()
            .map(|e| sh.user_name(e.st.uid).len())
            .max()
            .unwrap_or(1);
        let wg = ents
            .iter()
            .map(|e| sh.group_name(e.st.gid).len())
            .max()
            .unwrap_or(1);
        let ws = ents.iter().map(|e| size_of(e).len()).max().unwrap_or(1);
        for e in ents.iter() {
            let recent = e.st.mtime + 15_778_476 > now && e.st.mtime <= now + 3600;
            let date = if recent {
                strftime("%b %e %H:%M", e.st.mtime)
            } else {
                strftime("%b %e  %Y", e.st.mtime)
            };
            let link = e
                .target
                .as_ref()
                .map(|t| format!(" -> {t}"))
                .unwrap_or_default();
            io.line(&format!(
                "{} {:>wn$} {:<wu$} {:<wg$} {:>ws$} {} {}{}{}",
                mode_string(e.st.kind, e.st.mode),
                e.st.nlink,
                sh.user_name(e.st.uid),
                sh.group_name(e.st.gid),
                size_of(e),
                date,
                e.name,
                suffix(e),
                link
            ));
        }
        return;
    }
    let names: Vec<String> = ents
        .iter()
        .map(|e| format!("{}{}", e.name, suffix(e)))
        .collect();
    if !io.tty || o.has('1') || names.is_empty() {
        for n in names {
            io.line(&n);
        }
        return;
    }
    let cols: usize = sh
        .env
        .get("COLUMNS")
        .and_then(|c| c.parse().ok())
        .unwrap_or(80)
        .max(20);
    let width = names.iter().map(|n| n.chars().count()).max().unwrap_or(1) + 2;
    let ncols = (cols / width).max(1);
    let nrows = names.len().div_ceil(ncols);
    for r in 0..nrows {
        let mut line = String::new();
        for c in 0..ncols {
            if let Some(n) = names.get(c * nrows + r) {
                line.push_str(n);
                if c * nrows + r + nrows < names.len() {
                    for _ in n.chars().count()..width {
                        line.push(' ');
                    }
                }
            }
        }
        io.line(line.trim_end());
    }
}

// ------------------------------------------------------------------ navigation

fn cd(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let target = match argv.get(1).map(String::as_str) {
        None | Some("~") => {
            let Some(home) = sh.env.get("HOME").cloned().filter(|h| !h.is_empty()) else {
                io.error("cd", "HOME not set");
                return 1;
            };
            let home_ok = sh
                .vfs
                .stat("/", &sh.abs(&home), true)
                .is_ok_and(|s| s.kind == 'd');
            if !home_ok {
                io.error(
                    "cd",
                    &format!(
                        "home directory '{home}' does not exist (HOME is set to it); give a path"
                    ),
                );
                return 1;
            }
            home
        }
        Some("-") => {
            let old = sh
                .env
                .get("OLDPWD")
                .cloned()
                .unwrap_or_else(|| sh.cwd.clone());
            io.line(&old);
            old
        }
        Some(p) => p.to_string(),
    };
    let abs = sh.abs(&target);
    match sh.vfs.stat("/", &abs, true) {
        Ok(s) if s.kind == 'd' => {
            let old = core::mem::replace(&mut sh.cwd, abs);
            sh.env.insert("OLDPWD".into(), old);
            0
        }
        Ok(_) => {
            io.error("cd", &format!("{target}: Not a directory"));
            1
        }
        Err(e) => {
            io.error("cd", &format!("{target}: {}", e.msg()));
            1
        }
    }
}

fn pwd(sh: &mut Shell, _h: &mut dyn Host, _a: &[String], io: &mut Io) -> i32 {
    let c = sh.cwd.clone();
    io.line(&c);
    0
}

// ------------------------------------------------------------------ create / remove

fn mkdir(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "mkdir", &argv[1..], "m", "pv");
    if o.pos.is_empty() {
        io.error("mkdir", "missing operand");
        return 1;
    }
    let mode = match o.val('m') {
        None => 0o755,
        Some(m) => match u16::from_str_radix(m, 8) {
            Ok(v) => v,
            Err(_) => {
                io.error("mkdir", &format!("invalid mode '{m}'"));
                return 1;
            }
        },
    };
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for p in &o.pos {
        let r = if o.has('p') {
            sh.vfs.mkdir_p(&cwd, p, mode).map(|_| ())
        } else {
            sh.vfs.mkdir(&cwd, p, mode).map(|_| ())
        };
        match r {
            Ok(()) => {
                if o.has('v') {
                    io.line(&format!("mkdir: created directory '{p}'"));
                }
            }
            Err(e) => {
                io.error(
                    "mkdir",
                    &format!("cannot create directory '{p}': {}", e.msg()),
                );
                st = 1;
            }
        }
    }
    st
}

fn rmdir(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "rmdir", &argv[1..], "", "pv");
    if o.pos.is_empty() {
        io.error("rmdir", "missing operand");
        return 1;
    }
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for p in &o.pos {
        match sh.vfs.rmdir(&cwd, p) {
            Ok(()) => {
                if o.has('v') {
                    io.line(&format!("rmdir: removing directory, '{p}'"));
                }
            }
            Err(e) => {
                if e == Errno::Perm {
                    removal_error(io, "rmdir", "remove", p, e);
                } else {
                    io.error("rmdir", &format!("failed to remove '{p}': {}", e.msg()));
                }
                st = 1;
            }
        }
    }
    st
}

fn touch(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "touch", &argv[1..], "tdr", "camu");
    if o.pos.is_empty() {
        io.error("touch", "missing file operand");
        return 1;
    }
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for p in &o.pos {
        if o.has('c') && !sh.vfs.exists(&cwd, p) {
            continue;
        }
        if let Err(e) = sh.vfs.touch(&cwd, p) {
            io.error("touch", &format!("cannot touch '{p}': {}", e.msg()));
            st = 1;
        }
    }
    st
}

/// Text for a refused or failed removal/move: a Perm from the filesystem is the system-path
/// protection (nothing else in the shell's filesystem returns it for these operations).
fn removal_error(io: &mut Io, who: &str, verb: &str, shown: &str, e: Errno) {
    if e == Errno::Perm {
        io.error(
            who,
            &format!(
                "cannot {verb} '{shown}': protected system path ({})",
                e.msg()
            ),
        );
    } else {
        io.error(who, &format!("cannot {verb} '{shown}': {}", e.msg()));
    }
}

/// Removes abs and everything below it that the filesystem allows. Every refusal or failure is
/// reported on its own line and the walk goes on with the siblings; nothing is skipped silently.
/// A protected operand is refused as a whole without descending into it. Returns true when abs
/// itself is gone.
fn remove_tree(sh: &mut Shell, io: &mut Io, abs: &str, verbose: bool) -> bool {
    if sh.vfs.is_protected("/", abs) {
        io.error(
            "rm",
            &format!("refusing to remove protected system path '{abs}'"),
        );
        return false;
    }
    let st = match sh.vfs.stat("/", abs, false) {
        Ok(s) => s,
        Err(e) => {
            removal_error(io, "rm", "remove", abs, e);
            return false;
        }
    };
    let r = if st.kind == 'd' {
        let children = sh
            .vfs
            .resolve("/", abs, false)
            .and_then(|ino| sh.vfs.readdir(ino));
        let children = match children {
            Ok(c) => c,
            Err(e) => {
                removal_error(io, "rm", "remove", abs, e);
                return false;
            }
        };
        let mut all = true;
        for (name, _) in children {
            all &= remove_tree(
                sh,
                io,
                &format!("{}/{name}", abs.trim_end_matches('/')),
                verbose,
            );
        }
        if !all {
            // the failures were reported above; the directory cannot be empty
            return false;
        }
        sh.vfs.rmdir("/", abs)
    } else {
        sh.vfs.unlink("/", abs)
    };
    match r {
        Ok(()) => {
            if verbose {
                io.line(&format!("removed '{abs}'"));
            }
            true
        }
        Err(e) => {
            removal_error(io, "rm", "remove", abs, e);
            false
        }
    }
}

fn rm(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "rm", &argv[1..], "", "rRfvdi");
    if o.pos.is_empty() {
        if !o.has('f') {
            io.error("rm", "missing operand");
            return 1;
        }
        return 0;
    }
    let recursive = o.has('r') || o.has('R');
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for p in &o.pos {
        let abs = sh.abs(p);
        // -f never softens this: a protected operand (also one a glob expanded to) is an error
        if sh.vfs.is_protected("/", &abs) {
            io.error(
                "rm",
                &format!("refusing to remove protected system path '{abs}' (given as '{p}')"),
            );
            st = 1;
            continue;
        }
        match sh.vfs.stat(&cwd, p, false) {
            Err(e) => {
                if !o.has('f') {
                    io.error("rm", &format!("cannot remove '{p}': {}", e.msg()));
                    st = 1;
                }
            }
            Ok(s) => {
                if s.kind == 'd' && recursive {
                    if !remove_tree(sh, io, &abs, o.has('v')) {
                        st = 1;
                    }
                    continue;
                }
                let r = if s.kind == 'd' {
                    if o.has('d') {
                        sh.vfs.rmdir(&cwd, p)
                    } else {
                        Err(Errno::IsDir)
                    }
                } else {
                    sh.vfs.unlink(&cwd, p)
                };
                match r {
                    Ok(()) => {
                        if o.has('v') {
                            io.line(&format!("removed '{p}'"));
                        }
                    }
                    Err(e) => {
                        removal_error(io, "rm", "remove", p, e);
                        st = 1;
                    }
                }
            }
        }
    }
    st
}

fn unlink(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let Some(p) = argv.get(1) else {
        io.error("unlink", "missing operand");
        return 1;
    };
    let cwd = sh.cwd.clone();
    match sh.vfs.unlink(&cwd, p) {
        Ok(()) => 0,
        Err(e) => {
            removal_error(io, "unlink", "unlink", p, e);
            1
        }
    }
}

// ------------------------------------------------------------------ copy / move / link

fn copy_tree(
    sh: &mut Shell,
    src: &str,
    dst: &str,
    io: &mut Io,
    verbose: bool,
) -> Result<(), Errno> {
    let st = sh.vfs.stat("/", src, false)?;
    match st.kind {
        'l' => {
            let t = sh.vfs.readlink("/", src)?;
            let _ = sh.vfs.unlink("/", dst);
            sh.vfs.symlink(&t, "/", dst)?;
        }
        'd' => {
            if !sh.vfs.is_dir("/", dst) {
                sh.vfs.mkdir("/", dst, st.mode)?;
            }
            let ino = sh.vfs.resolve("/", src, false)?;
            for (name, _) in sh.vfs.readdir(ino)? {
                copy_tree(
                    sh,
                    &format!("{}/{name}", src.trim_end_matches('/')),
                    &format!("{}/{name}", dst.trim_end_matches('/')),
                    io,
                    verbose,
                )?;
            }
        }
        _ => {
            let data = sh.vfs.read_file("/", src)?;
            let existed = sh.vfs.exists("/", dst);
            sh.vfs.write_file("/", dst, &data, false)?;
            if !existed {
                sh.vfs.chmod("/", dst, st.mode)?;
            }
        }
    }
    if verbose {
        io.line(&format!("'{src}' -> '{dst}'"));
    }
    Ok(())
}

/// Resolves the destination for multi-source operations: returns (dest abs path, is_dir_target).
fn dest_for(sh: &Shell, src: &str, dest: &str, dest_is_dir: bool) -> String {
    if dest_is_dir {
        let base = src.trim_end_matches('/').rsplit('/').next().unwrap_or(src);
        format!("{}/{base}", sh.abs(dest).trim_end_matches('/'))
    } else {
        sh.abs(dest)
    }
}

fn cp(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "cp", &argv[1..], "", "rRafvipn");
    if o.pos.len() < 2 {
        io.error(
            "cp",
            if o.pos.is_empty() {
                "missing file operand"
            } else {
                "missing destination file operand"
            },
        );
        return 1;
    }
    let (dest, srcs) = (o.pos[o.pos.len() - 1].clone(), &o.pos[..o.pos.len() - 1]);
    let dest_is_dir = sh.vfs.is_dir(&sh.cwd, &dest);
    if srcs.len() > 1 && !dest_is_dir {
        io.error("cp", &format!("target '{dest}' is not a directory"));
        return 1;
    }
    let recursive = o.has('r') || o.has('R') || o.has('a');
    let mut st = 0;
    for s in srcs {
        let sabs = sh.abs(s);
        let dabs = dest_for(sh, s, &dest, dest_is_dir);
        match sh.vfs.stat("/", &sabs, false) {
            Err(e) => {
                io.error("cp", &format!("cannot stat '{s}': {}", e.msg()));
                st = 1;
                continue;
            }
            Ok(x) if x.kind == 'd' && !recursive => {
                io.error("cp", &format!("-r not specified; omitting directory '{s}'"));
                st = 1;
                continue;
            }
            Ok(x)
                if x.kind == 'd'
                    && (dabs == sabs
                        || dabs.starts_with(&format!("{}/", sabs.trim_end_matches('/')))) =>
            {
                io.error(
                    "cp",
                    &format!("cannot copy a directory, '{s}', into itself, '{dest}'"),
                );
                st = 1;
                continue;
            }
            Ok(_) => {}
        }
        if sabs == dabs {
            io.error("cp", &format!("'{s}' and '{dest}' are the same file"));
            st = 1;
            continue;
        }
        if o.has('n') && sh.vfs.exists("/", &dabs) {
            continue;
        }
        if let Err(e) = copy_tree(sh, &sabs, &dabs, io, o.has('v')) {
            io.error("cp", &format!("cannot copy '{s}' to '{dest}': {}", e.msg()));
            st = 1;
        }
    }
    st
}

fn mv(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "mv", &argv[1..], "", "fvin");
    if o.pos.len() < 2 {
        io.error(
            "mv",
            if o.pos.is_empty() {
                "missing file operand"
            } else {
                "missing destination file operand"
            },
        );
        return 1;
    }
    let (dest, srcs) = (o.pos[o.pos.len() - 1].clone(), &o.pos[..o.pos.len() - 1]);
    let dest_is_dir = sh.vfs.is_dir(&sh.cwd, &dest);
    if srcs.len() > 1 && !dest_is_dir {
        io.error("mv", &format!("target '{dest}' is not a directory"));
        return 1;
    }
    let mut st = 0;
    for s in srcs {
        let dabs = dest_for(sh, s, &dest, dest_is_dir);
        let sabs = sh.abs(s);
        if o.has('n') && sh.vfs.exists("/", &dabs) {
            continue;
        }
        match sh.vfs.rename("/", &sabs, &dabs) {
            Ok(()) => {
                if o.has('v') {
                    io.line(&format!("renamed '{s}' -> '{dabs}'"));
                }
            }
            Err(Errno::Inval) => {
                io.error(
                    "mv",
                    &format!("cannot move '{s}' to a subdirectory of itself, '{dabs}'"),
                );
                st = 1;
            }
            Err(e) => {
                removal_error(io, "mv", "move", &format!("{s}' to '{dabs}"), e);
                st = 1;
            }
        }
    }
    st
}

fn ln(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "ln", &argv[1..], "", "sfvn");
    if o.pos.is_empty() {
        io.error("ln", "missing file operand");
        return 1;
    }
    let (target, link) = if o.pos.len() == 1 {
        let b = o.pos[0]
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_string();
        (o.pos[0].clone(), b)
    } else {
        (o.pos[0].clone(), o.pos[1].clone())
    };
    let cwd = sh.cwd.clone();
    let link = if sh.vfs.is_dir(&cwd, &link) {
        format!(
            "{}/{}",
            link.trim_end_matches('/'),
            target
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(&target)
        )
    } else {
        link
    };
    if o.has('f') {
        // -f replaces an existing name; a protected one is refused, not swallowed
        if let Err(Errno::Perm) = sh.vfs.unlink(&cwd, &link) {
            removal_error(io, "ln", "replace", &link, Errno::Perm);
            return 1;
        }
    }
    let r = if o.has('s') {
        sh.vfs.symlink(&target, &cwd, &link)
    } else {
        sh.vfs.link(&cwd, &target, &link)
    };
    match r {
        Ok(()) => {
            if o.has('v') {
                io.line(&format!("'{link}' -> '{target}'"));
            }
            0
        }
        Err(e) => {
            io.error(
                "ln",
                &format!("failed to create link '{link}': {}", e.msg()),
            );
            1
        }
    }
}

fn readlink(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "readlink", &argv[1..], "", "fnqe");
    let Some(p) = o.pos.first() else {
        io.error("readlink", "missing operand");
        return 1;
    };
    let cwd = sh.cwd.clone();
    if o.has('f') || o.has('e') {
        return match sh.vfs.resolve(&cwd, p, true) {
            Ok(_) => {
                let a = canonical(sh, p);
                io.line(&a);
                0
            }
            Err(_) => 1,
        };
    }
    match sh.vfs.readlink(&cwd, p) {
        Ok(t) => {
            io.line(&t);
            0
        }
        Err(_) => 1,
    }
}

/// Absolute path with symlinks resolved component by component.
fn canonical(sh: &Shell, p: &str) -> String {
    let mut path = sh.abs(p);
    for _ in 0..16 {
        let mut cur = String::new();
        let mut changed = false;
        let comps: Vec<String> = path
            .split('/')
            .filter(|c| !c.is_empty())
            .map(|c| c.to_string())
            .collect();
        for (i, c) in comps.iter().enumerate() {
            let next = format!("{cur}/{c}");
            if let Ok(t) = sh.vfs.readlink("/", &next) {
                let rest = comps[i + 1..].join("/");
                let base = if t.starts_with('/') {
                    t
                } else {
                    format!("{}/{}", if cur.is_empty() { "/" } else { &cur }, t)
                };
                path = vfs::normalize(&format!("{base}/{rest}"));
                changed = true;
                break;
            }
            cur = next;
        }
        if !changed {
            break;
        }
    }
    path
}

fn realpath(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "realpath", &argv[1..], "", "eqms");
    if o.pos.is_empty() {
        io.error("realpath", "missing operand");
        return 1;
    }
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for p in &o.pos {
        if o.has('e') && sh.vfs.resolve(&cwd, p, true).is_err() {
            io.error("realpath", &format!("{p}: No such file or directory"));
            st = 1;
            continue;
        }
        let a = canonical(sh, p);
        io.line(&a);
    }
    st
}

fn basename(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "basename", &argv[1..], "s", "a");
    if o.pos.is_empty() {
        io.error("basename", "missing operand");
        return 1;
    }
    let multi = o.has('a') || o.val('s').is_some();
    let names: Vec<&String> = if multi {
        o.pos.iter().collect()
    } else {
        o.pos.iter().take(1).collect()
    };
    let suffix = if multi {
        o.val('s').map(String::from)
    } else {
        o.pos.get(1).cloned()
    };
    for n in names {
        let t = n.trim_end_matches('/');
        let mut b = if t.is_empty() && n.starts_with('/') {
            "/"
        } else {
            t.rsplit('/').next().unwrap_or(t)
        }
        .to_string();
        if let Some(s) = &suffix
            && b.len() > s.len()
            && b.ends_with(s.as_str())
        {
            b.truncate(b.len() - s.len());
        }
        io.line(&b);
    }
    0
}

fn dirname(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    if argv.len() < 2 {
        io.error("dirname", "missing operand");
        return 1;
    }
    for n in &argv[1..] {
        let t = n.trim_end_matches('/');
        let d = match t.rfind('/') {
            Some(0) => "/".to_string(),
            Some(i) => t[..i].trim_end_matches('/').to_string(),
            None => {
                if n.starts_with('/') {
                    "/".into()
                } else {
                    ".".into()
                }
            }
        };
        io.line(if d.is_empty() { "/" } else { &d });
    }
    0
}

// ------------------------------------------------------------------ stat / permissions

fn stat(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "stat", &argv[1..], "c", "L");
    if o.pos.is_empty() {
        io.error("stat", "missing operand");
        return 1;
    }
    let cwd = sh.cwd.clone();
    let mut status = 0;
    for p in &o.pos {
        match sh.vfs.stat(&cwd, p, o.has('L')) {
            Err(e) => {
                io.error("stat", &format!("cannot statx '{p}': {}", e.msg()));
                status = 1;
            }
            Ok(s) => {
                if let Some(f) = o.val('c') {
                    let r = f
                        .replace("%n", p)
                        .replace("%s", &s.size.to_string())
                        .replace("%a", &format!("{:o}", s.mode))
                        .replace("%A", &mode_string(s.kind, s.mode))
                        .replace("%U", &sh.user_name(s.uid))
                        .replace("%G", &sh.group_name(s.gid))
                        .replace("%u", &s.uid.to_string())
                        .replace("%g", &s.gid.to_string())
                        .replace("%i", &s.ino.to_string())
                        .replace("%h", &s.nlink.to_string())
                        .replace("%Y", &s.mtime.to_string());
                    io.line(&r);
                    continue;
                }
                let kind = match s.kind {
                    'd' => "directory",
                    'l' => "symbolic link",
                    _ if s.size == 0 => "regular empty file",
                    _ => "regular file",
                };
                let name = if s.kind == 'l' {
                    format!("{p} -> {}", sh.vfs.readlink(&cwd, p).unwrap_or_default())
                } else {
                    p.clone()
                };
                io.line(&format!("  File: {name}"));
                io.line(&format!(
                    "  Size: {:<10}\tBlocks: {:<10} IO Block: 4096   {kind}",
                    s.size,
                    s.size.div_ceil(4096) * 8
                ));
                io.line(&format!(
                    "Device: ramfs\tInode: {:<10} Links: {}",
                    s.ino, s.nlink
                ));
                io.line(&format!(
                    "Access: ({:04o}/{})  Uid: ({:>5}/{:>8})   Gid: ({:>5}/{:>8})",
                    s.mode,
                    mode_string(s.kind, s.mode),
                    s.uid,
                    sh.user_name(s.uid),
                    s.gid,
                    sh.group_name(s.gid)
                ));
                io.line(&format!("Modify: {}", fmt_time(s.mtime)));
                io.line(&format!("Change: {}", fmt_time(s.ctime)));
            }
        }
    }
    status
}

/// Applies an octal or symbolic mode spec to the current mode.
fn apply_mode(cur: u16, spec: &str, is_dir: bool) -> Option<u16> {
    if let Ok(m) = u16::from_str_radix(spec, 8) {
        return Some(m & 0o7777);
    }
    let mut mode = cur;
    for clause in spec.split(',') {
        let idx = clause.find(['+', '-', '='])?;
        let who: &str = &clause[..idx];
        let op = clause[idx..].chars().next()?;
        let perms = &clause[idx + 1..];
        let who_mask: u16 = if who.is_empty() || who.contains('a') {
            0o777
        } else {
            let mut m = 0;
            if who.contains('u') {
                m |= 0o700;
            }
            if who.contains('g') {
                m |= 0o070;
            }
            if who.contains('o') {
                m |= 0o007;
            }
            m
        };
        let mut bits: u16 = 0;
        for c in perms.chars() {
            bits |= match c {
                'r' => 0o444,
                'w' => 0o222,
                'x' => 0o111,
                'X' => {
                    if is_dir || cur & 0o111 != 0 {
                        0o111
                    } else {
                        0
                    }
                }
                's' => 0o6000,
                't' => 0o1000,
                'u' => (mode >> 6 & 7) * 0o111,
                'g' => (mode >> 3 & 7) * 0o111,
                'o' => (mode & 7) * 0o111,
                _ => return None,
            };
        }
        let special = bits & 0o7000;
        let bits = (bits & 0o777 & who_mask) | special;
        match op {
            '+' => mode |= bits,
            '-' => mode &= !bits,
            _ => mode = (mode & !(who_mask)) | bits,
        }
    }
    Some(mode)
}

fn chmod(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    // "-x" style symbolic modes look like options; accept them as the mode operand
    let mut args: Vec<String> = Vec::new();
    let mut mode_arg: Option<String> = None;
    for a in &argv[1..] {
        let is_sym = a.len() > 1
            && a.starts_with(['-', '+'])
            && a[1..].chars().all(|c| "rwxXst".contains(c))
            && mode_arg.is_none();
        if is_sym && a.starts_with('-') && a[1..].chars().all(|c| c == 'R' || c == 'v' || c == 'f')
        {
            args.push(a.clone());
        } else if is_sym {
            mode_arg = Some(a.clone());
        } else {
            args.push(a.clone());
        }
    }
    let o = opts!(io, "chmod", &args, "", "Rvfc");
    let (mode, files) = match mode_arg {
        Some(m) => (m, o.pos.clone()),
        None if !o.pos.is_empty() => (o.pos[0].clone(), o.pos[1..].to_vec()),
        None => {
            io.error("chmod", "missing operand");
            return 1;
        }
    };
    if files.is_empty() {
        io.error("chmod", &format!("missing operand after '{mode}'"));
        return 1;
    }
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for f in &files {
        let mut targets = vec![sh.abs(f)];
        if o.has('R') {
            collect_tree(sh, &targets[0].clone(), &mut targets);
        }
        for t in targets {
            match sh.vfs.stat(&cwd, &t, true) {
                Err(e) => {
                    io.error("chmod", &format!("cannot access '{f}': {}", e.msg()));
                    st = 1;
                }
                Ok(s) => match apply_mode(s.mode, &mode, s.kind == 'd') {
                    None => {
                        io.error("chmod", &format!("invalid mode: '{mode}'"));
                        return 1;
                    }
                    Some(m) => {
                        if let Err(e) = sh.vfs.chmod(&cwd, &t, m) {
                            io.error(
                                "chmod",
                                &format!("changing permissions of '{t}': {}", e.msg()),
                            );
                            st = 1;
                            continue;
                        }
                        if o.has('v') {
                            io.line(&format!("mode of '{t}' changed to {m:04o}"));
                        }
                    }
                },
            }
        }
    }
    st
}

fn collect_tree(sh: &Shell, abs: &str, out: &mut Vec<String>) {
    let Ok(ino) = sh.vfs.resolve("/", abs, false) else {
        return;
    };
    let Ok(es) = sh.vfs.readdir(ino) else { return };
    for (n, _) in es {
        let p = format!("{}/{n}", abs.trim_end_matches('/'));
        out.push(p.clone());
        collect_tree(sh, &p, out);
    }
}

fn id_of(sh: &Shell, s: &str, group: bool) -> Option<u32> {
    s.parse().ok().or_else(|| {
        if group {
            sh.lookup_group(s)
        } else {
            sh.lookup_user(s).map(|x| x.0)
        }
    })
}

fn do_chown(
    sh: &mut Shell,
    io: &mut Io,
    name: &str,
    uid: Option<u32>,
    gid: Option<u32>,
    files: &[String],
    rec: bool,
) -> i32 {
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for f in files {
        let mut targets = vec![sh.abs(f)];
        if rec {
            collect_tree(sh, &targets[0].clone(), &mut targets);
        }
        for t in targets {
            if let Err(e) = sh.vfs.chown(&cwd, &t, uid, gid) {
                io.error(name, &format!("cannot access '{f}': {}", e.msg()));
                st = 1;
            }
        }
    }
    st
}

fn chown(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "chown", &argv[1..], "", "Rvf");
    if o.pos.len() < 2 {
        io.error("chown", "missing operand");
        return 1;
    }
    let spec = o.pos[0].replace('.', ":");
    let (u, g) = match spec.split_once(':') {
        Some((u, g)) => (u.to_string(), Some(g.to_string())),
        None => (spec.clone(), None),
    };
    let uid = if u.is_empty() {
        None
    } else {
        id_of(sh, &u, false)
    };
    if !u.is_empty() && uid.is_none() {
        io.error("chown", &format!("invalid user: '{u}'"));
        return 1;
    }
    let gid = match g.as_deref() {
        None | Some("") => None,
        Some(g) => match id_of(sh, g, true) {
            Some(x) => Some(x),
            None => {
                io.error("chown", &format!("invalid group: '{g}'"));
                return 1;
            }
        },
    };
    do_chown(sh, io, "chown", uid, gid, &o.pos[1..], o.has('R'))
}

fn chgrp(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "chgrp", &argv[1..], "", "Rvf");
    if o.pos.len() < 2 {
        io.error("chgrp", "missing operand");
        return 1;
    }
    let Some(gid) = id_of(sh, &o.pos[0], true) else {
        io.error("chgrp", &format!("invalid group: '{}'", o.pos[0]));
        return 1;
    };
    do_chown(sh, io, "chgrp", None, Some(gid), &o.pos[1..], o.has('R'))
}

// ------------------------------------------------------------------ cat / files

fn cat(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "cat", &argv[1..], "", "nbEsAT");
    let cwd = sh.cwd.clone();
    let mut inputs: Vec<(String, Vec<u8>)> = Vec::new();
    let mut st = 0;
    if o.pos.is_empty() {
        inputs.push(("-".into(), core::mem::take(&mut io.stdin)));
    }
    for p in &o.pos {
        if p == "-" {
            inputs.push((p.clone(), core::mem::take(&mut io.stdin)));
        } else {
            match sh.vfs.read_file(&cwd, p) {
                Ok(d) => inputs.push((p.clone(), d)),
                Err(e) => {
                    fail(io, "cat", p, e);
                    st = 1;
                }
            }
        }
    }
    let plain = !(o.has('n') || o.has('b') || o.has('E') || o.has('s') || o.has('A'));
    let mut n = 1;
    let mut prev_blank = false;
    for (_, data) in inputs {
        if plain {
            io.out.extend(data);
            continue;
        }
        let text = String::from_utf8_lossy(&data).to_string();
        let ends_nl = text.ends_with('\n');
        let lines: Vec<&str> = text.split('\n').collect();
        let count = if ends_nl {
            lines.len() - 1
        } else {
            lines.len()
        };
        for (i, l) in lines.iter().take(count).enumerate() {
            let blank = l.is_empty();
            if o.has('s') && blank && prev_blank {
                continue;
            }
            prev_blank = blank;
            if o.has('b') {
                if !blank {
                    io.put(&format!("{n:>6}\t"));
                    n += 1;
                }
            } else if o.has('n') {
                io.put(&format!("{n:>6}\t"));
                n += 1;
            }
            io.put(l);
            if o.has('E') || o.has('A') {
                io.put("$");
            }
            if i + 1 < count || ends_nl {
                io.put("\n");
            }
        }
    }
    st
}

fn truncate(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "truncate", &argv[1..], "s", "c");
    let Some(size) = o.val('s').and_then(|s| s.parse::<usize>().ok()) else {
        io.error("truncate", "you must specify '-s SIZE'");
        return 1;
    };
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for p in &o.pos {
        if !sh.vfs.exists(&cwd, p) {
            if o.has('c') {
                continue;
            }
            let _ = sh.vfs.create_file(&cwd, p, 0o644);
        }
        if let Err(e) = sh.vfs.truncate(&cwd, p, size) {
            io.error("truncate", &format!("cannot open '{p}': {}", e.msg()));
            st = 1;
        }
    }
    st
}

fn sync(_sh: &mut Shell, _h: &mut dyn Host, _a: &[String], _io: &mut Io) -> i32 {
    0
}

fn mktemp(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "mktemp", &argv[1..], "p", "dqu");
    let dir = o
        .val('p')
        .map(String::from)
        .or_else(|| sh.env.get("TMPDIR").cloned())
        .unwrap_or_else(|| "/tmp".into());
    let tpl = o
        .pos
        .first()
        .cloned()
        .unwrap_or_else(|| "tmp.XXXXXX".into());
    let mut seed = host
        .uptime_ms()
        .wrapping_mul(2654435761)
        .wrapping_add(sh.history.len() as u64 * 40503);
    let alphabet = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    for _ in 0..50 {
        let mut name = String::new();
        for c in tpl.chars() {
            if c == 'X' {
                seed = seed
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                name.push(alphabet[(seed >> 33) as usize % alphabet.len()] as char);
            } else {
                name.push(c);
            }
        }
        let path = if name.contains('/') {
            name
        } else {
            format!("{dir}/{name}")
        };
        let cwd = sh.cwd.clone();
        let r = if o.has('d') {
            sh.vfs.mkdir(&cwd, &path, 0o700).map(|_| ())
        } else {
            sh.vfs.create_file(&cwd, &path, 0o600).map(|_| ())
        };
        match r {
            Ok(()) => {
                io.line(&path);
                return 0;
            }
            Err(Errno::Exist) => continue,
            Err(e) => {
                io.error("mktemp", &format!("failed to create: {}", e.msg()));
                return 1;
            }
        }
    }
    1
}

fn file(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "file", &argv[1..], "", "bi");
    let cwd = sh.cwd.clone();
    let mut st = 0;
    for p in &o.pos {
        let desc = match sh.vfs.stat(&cwd, p, false) {
            Err(e) => {
                st = 1;
                format!("cannot open ({})", e.msg())
            }
            Ok(s) if s.kind == 'd' => "directory".into(),
            Ok(s) if s.kind == 'l' => format!(
                "symbolic link to {}",
                sh.vfs.readlink(&cwd, p).unwrap_or_default()
            ),
            Ok(_) => {
                let d = sh.vfs.read_file(&cwd, p).unwrap_or_default();
                if d.is_empty() {
                    "empty".into()
                } else if d.starts_with(b"\x7fELF") {
                    "ELF executable".into()
                } else if d.starts_with(b"\x89PNG") {
                    "PNG image data".into()
                } else if d.starts_with(&[0x1f, 0x8b]) {
                    "gzip compressed data".into()
                } else if d.starts_with(b"#!") {
                    let interp = String::from_utf8_lossy(
                        &d[2..d.iter().position(|&b| b == b'\n').unwrap_or(d.len())],
                    )
                    .to_string();
                    format!("{} script, ASCII text executable", interp.trim())
                } else if core::str::from_utf8(&d).is_ok()
                    && d.iter()
                        .all(|&b| b == b'\n' || b == b'\t' || b == b'\r' || b >= 32)
                {
                    if d.is_ascii() {
                        "ASCII text".into()
                    } else {
                        "UTF-8 Unicode text".into()
                    }
                } else {
                    "data".into()
                }
            }
        };
        if o.has('b') {
            io.line(&desc);
        } else {
            io.line(&format!("{p}: {desc}"));
        }
    }
    st
}

// ------------------------------------------------------------------ find / du / df / tree

enum Pred {
    Name(String, bool),
    Type(char),
    Empty,
    Size(char, u64),
    Perm(u16),
    Not(alloc::boxed::Box<Pred>),
}

enum Action {
    Print,
    Delete,
    Exec(Vec<String>),
}

fn find(sh: &mut Shell, host: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let mut i = 1;
    let mut paths: Vec<String> = Vec::new();
    while i < argv.len() && !argv[i].starts_with('-') && argv[i] != "!" && argv[i] != "(" {
        paths.push(argv[i].clone());
        i += 1;
    }
    if paths.is_empty() {
        paths.push(".".into());
    }
    let (mut maxd, mut mind) = (usize::MAX, 0usize);
    let mut preds: Vec<Pred> = Vec::new();
    let mut actions: Vec<Action> = Vec::new();
    let mut negate = false;
    while i < argv.len() {
        let a = argv[i].as_str();
        i += 1;
        let arg = |i: &mut usize| -> Option<String> {
            let v = argv.get(*i).cloned();
            *i += 1;
            v
        };
        let pred = match a {
            "!" | "-not" => {
                negate = true;
                continue;
            }
            "-print" => {
                actions.push(Action::Print);
                continue;
            }
            "-delete" => {
                actions.push(Action::Delete);
                continue;
            }
            "-a" | "-and" => continue,
            "-maxdepth" => {
                let Some(v) = arg(&mut i).and_then(|v| v.parse().ok()) else {
                    io.error("find", "-maxdepth needs a non-negative number");
                    return 1;
                };
                maxd = v;
                continue;
            }
            "-mindepth" => {
                let Some(v) = arg(&mut i).and_then(|v| v.parse().ok()) else {
                    io.error("find", "-mindepth needs a non-negative number");
                    return 1;
                };
                mind = v;
                continue;
            }
            "-exec" => {
                let mut cmd = Vec::new();
                while i < argv.len() && argv[i] != ";" && argv[i] != "+" {
                    cmd.push(argv[i].clone());
                    i += 1;
                }
                i += 1;
                actions.push(Action::Exec(cmd));
                continue;
            }
            "-name" | "-iname" => match arg(&mut i) {
                Some(p) => Pred::Name(p, a == "-iname"),
                None => {
                    io.error("find", &format!("missing argument to '{a}'"));
                    return 1;
                }
            },
            "-type" => match arg(&mut i) {
                Some(v) if matches!(v.as_str(), "f" | "d" | "l") => {
                    Pred::Type(v.chars().next().unwrap_or('f'))
                }
                Some(v) => {
                    io.error("find", &format!("unknown argument to -type: '{v}'"));
                    return 1;
                }
                None => {
                    io.error("find", &format!("missing argument to '{a}'"));
                    return 1;
                }
            },
            "-empty" => Pred::Empty,
            "-perm" => {
                let Some(m) = arg(&mut i).and_then(|v| u16::from_str_radix(&v, 8).ok()) else {
                    io.error("find", "-perm needs an octal mode");
                    return 1;
                };
                Pred::Perm(m)
            }
            "-size" => {
                let v = arg(&mut i).unwrap_or_default();
                let (cmp, rest) = match v.chars().next() {
                    Some(c @ ('+' | '-')) => (c, &v[1..]),
                    _ => ('=', &v[..]),
                };
                let (num, mult) = match rest.chars().last() {
                    Some('c') => (&rest[..rest.len() - 1], 1),
                    Some('k') => (&rest[..rest.len() - 1], 1024),
                    Some('M') => (&rest[..rest.len() - 1], 1024 * 1024),
                    Some('G') => (&rest[..rest.len() - 1], 1024 * 1024 * 1024),
                    _ => (rest, 512),
                };
                let Ok(n) = num.parse::<u64>() else {
                    io.error("find", &format!("invalid -size '{v}'"));
                    return 1;
                };
                Pred::Size(cmp, n.saturating_mul(mult))
            }
            _ => {
                io.error("find", &format!("unknown predicate '{a}'"));
                return 1;
            }
        };
        preds.push(if negate {
            Pred::Not(alloc::boxed::Box::new(pred))
        } else {
            pred
        });
        negate = false;
    }
    if actions.is_empty() {
        actions.push(Action::Print);
    }
    let mut hits: Vec<String> = Vec::new();
    let mut st = 0;
    for p in &paths {
        if sh.vfs.stat(&sh.cwd, p, false).is_err() {
            io.error("find", &format!("'{p}': No such file or directory"));
            st = 1;
            continue;
        }
        find_walk(sh, p, 0, maxd, mind, &preds, &mut hits);
    }
    for h in &hits {
        for a in &actions {
            match a {
                Action::Print => io.line(h),
                Action::Delete => {
                    let abs = sh.abs(h);
                    let _ = if sh.vfs.is_dir("/", &abs) {
                        sh.vfs.rmdir("/", &abs)
                    } else {
                        sh.vfs.unlink("/", &abs)
                    };
                }
                Action::Exec(cmd) => {
                    let argv2: Vec<String> = cmd.iter().map(|c| c.replace("{}", h)).collect();
                    let mut sub = Io::new(Vec::new(), false);
                    let s = sh.run_argv(host, &argv2, &mut sub);
                    io.out.extend(sub.out);
                    io.err.extend(sub.err);
                    if s != 0 {
                        st = 1;
                    }
                }
            }
        }
    }
    st
}

fn pred_ok(sh: &Shell, display: &str, s: &Stat, p: &Pred) -> bool {
    match p {
        Pred::Name(pat, icase) => {
            let base = display
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(display);
            if *icase {
                simple_glob(&pat.to_lowercase(), &base.to_lowercase())
            } else {
                simple_glob(pat, base)
            }
        }
        Pred::Type(t) => s.kind == if *t == 'f' { '-' } else { *t },
        Pred::Empty => match s.kind {
            'd' => sh
                .vfs
                .resolve("/", &sh.abs(display), false)
                .and_then(|i| sh.vfs.readdir(i))
                .map(|e| e.is_empty())
                .unwrap_or(false),
            _ => s.size == 0,
        },
        Pred::Size(c, n) => match c {
            '+' => s.size as u64 > *n,
            '-' => (s.size as u64) < *n,
            _ => s.size as u64 == *n,
        },
        Pred::Perm(m) => s.mode == *m,
        Pred::Not(inner) => !pred_ok(sh, display, s, inner),
    }
}

fn find_walk(
    sh: &Shell,
    display: &str,
    depth: usize,
    maxd: usize,
    mind: usize,
    preds: &[Pred],
    out: &mut Vec<String>,
) {
    let Ok(s) = sh.vfs.stat(&sh.cwd, display, false) else {
        return;
    };
    if depth >= mind && preds.iter().all(|p| pred_ok(sh, display, &s, p)) {
        out.push(display.to_string());
    }
    if s.kind == 'd' && depth < maxd {
        let Ok(ino) = sh.vfs.resolve(&sh.cwd, display, false) else {
            return;
        };
        let Ok(es) = sh.vfs.readdir(ino) else { return };
        for (n, _) in es {
            let child = if display.ends_with('/') {
                format!("{display}{n}")
            } else {
                format!("{display}/{n}")
            };
            find_walk(sh, &child, depth + 1, maxd, mind, preds, out);
        }
    }
}

fn blocks_kib(s: &Stat) -> u64 {
    (s.size as u64).div_ceil(4096) * 4
}

fn du_walk(sh: &Shell, abs: &str, display: &str, o: &Opts, top: bool, io: &mut Io) -> u64 {
    let Ok(s) = sh.vfs.stat("/", abs, false) else {
        return 0;
    };
    let bytes = o.has('b');
    let mut total = if bytes { s.size as u64 } else { blocks_kib(&s) };
    if s.kind == 'd' {
        if let Ok(ino) = sh.vfs.resolve("/", abs, false)
            && let Ok(es) = sh.vfs.readdir(ino)
        {
            for (n, _) in es {
                total += du_walk(
                    sh,
                    &format!("{}/{n}", abs.trim_end_matches('/')),
                    &format!("{}/{n}", display.trim_end_matches('/')),
                    o,
                    false,
                    io,
                );
            }
        }
        if !o.has('s') || top {
            let size = if o.has('h') {
                human(if bytes { total } else { total * 1024 })
            } else {
                total.to_string()
            };
            io.line(&format!("{size}\t{display}"));
        }
    } else if o.has('a') && !o.has('s') {
        let size = if o.has('h') {
            human(if bytes { total } else { total * 1024 })
        } else {
            total.to_string()
        };
        io.line(&format!("{size}\t{display}"));
    } else if top {
        let size = if o.has('h') {
            human(if bytes { total } else { total * 1024 })
        } else {
            total.to_string()
        };
        io.line(&format!("{size}\t{display}"));
    }
    total
}

fn du(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "du", &argv[1..], "", "hsacb");
    let paths: Vec<String> = if o.pos.is_empty() {
        vec![".".into()]
    } else {
        o.pos.clone()
    };
    let mut grand = 0;
    let mut st = 0;
    for p in &paths {
        let abs = sh.abs(p);
        if sh.vfs.stat("/", &abs, false).is_err() {
            io.error(
                "du",
                &format!("cannot access '{p}': No such file or directory"),
            );
            st = 1;
            continue;
        }
        grand += du_walk(sh, &abs, p, &o, true, io);
    }
    if o.has('c') {
        let size = if o.has('h') {
            human(grand * 1024)
        } else {
            grand.to_string()
        };
        io.line(&format!("{size}\ttotal"));
    }
    st
}

fn df(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "df", &argv[1..], "", "hkT");
    let total = sh.vfs.capacity as u64 / 1024;
    let used = (sh.vfs.used_bytes() as u64).div_ceil(1024);
    let avail = total.saturating_sub(used);
    let pct = if total == 0 {
        0
    } else {
        (used * 100).div_ceil(total)
    };
    let f = |n: u64| {
        if o.has('h') {
            human(n * 1024)
        } else {
            n.to_string()
        }
    };
    io.line(&format!(
        "{:<14}{:>10} {:>10} {:>10} {:>4} Mounted on",
        "Filesystem",
        if o.has('h') { "Size" } else { "1K-blocks" },
        "Used",
        "Available",
        "Use%"
    ));
    io.line(&format!(
        "{:<14}{:>10} {:>10} {:>10} {:>3}% /",
        "ramfs",
        f(total),
        f(used),
        f(avail),
        pct
    ));
    0
}

fn tree_walk(
    sh: &Shell,
    abs: &str,
    prefix: &str,
    o: &Opts,
    depth: usize,
    maxd: usize,
    io: &mut Io,
    counts: &mut (usize, usize),
) {
    let Ok(ino) = sh.vfs.resolve("/", abs, false) else {
        return;
    };
    let Ok(es) = sh.vfs.readdir(ino) else { return };
    let es: Vec<(String, usize)> = es
        .into_iter()
        .filter(|(n, _)| o.has('a') || !n.starts_with('.'))
        .collect();
    let es: Vec<(String, usize)> = if o.has('d') {
        es.into_iter()
            .filter(|(_, i)| matches!(sh.vfs.stat_ino(*i).map(|s| s.kind), Ok('d')))
            .collect()
    } else {
        es
    };
    let n = es.len();
    for (i, (name, ino)) in es.into_iter().enumerate() {
        let last = i + 1 == n;
        let st = sh.vfs.stat_ino(ino).ok();
        let link = if matches!(st.as_ref().map(|s| s.kind), Some('l')) {
            format!(
                " -> {}",
                sh.vfs
                    .readlink("/", &format!("{}/{name}", abs.trim_end_matches('/')))
                    .unwrap_or_default()
            )
        } else {
            String::new()
        };
        io.line(&format!(
            "{prefix}{}{name}{link}",
            if last { "└── " } else { "├── " }
        ));
        if matches!(st.as_ref().map(|s| s.kind), Some('d')) {
            counts.0 += 1;
            if depth + 1 < maxd {
                let np = format!("{prefix}{}", if last { "    " } else { "│   " });
                tree_walk(
                    sh,
                    &format!("{}/{name}", abs.trim_end_matches('/')),
                    &np,
                    o,
                    depth + 1,
                    maxd,
                    io,
                    counts,
                );
            }
        } else {
            counts.1 += 1;
        }
    }
}

fn tree(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "tree", &argv[1..], "L", "ad");
    let maxd = match o.val('L') {
        None => usize::MAX,
        Some(v) => match v.parse() {
            Ok(n) => n,
            Err(_) => {
                io.error("tree", &format!("invalid level '{v}'"));
                return 1;
            }
        },
    };
    let root = o.pos.first().cloned().unwrap_or_else(|| ".".into());
    let abs = sh.abs(&root);
    if !sh.vfs.is_dir("/", &abs) {
        io.error("tree", &format!("{root} [error opening dir]"));
        return 1;
    }
    io.line(&root);
    let mut counts = (0, 0);
    tree_walk(sh, &abs, "", &o, 0, maxd, io, &mut counts);
    if o.has('d') {
        io.line(&format!("\n{} directories", counts.0));
    } else {
        io.line(&format!("\n{} directories, {} files", counts.0, counts.1));
    }
    0
}

#[allow(dead_code)]
fn _kind_used(k: &Kind) -> bool {
    matches!(k, Kind::File(_))
}
