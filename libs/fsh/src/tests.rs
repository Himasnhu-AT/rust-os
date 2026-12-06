use crate::Shell;
use crate::testutil::{out, run};

fn sh() -> Shell {
    Shell::new()
}

#[test]
fn files_and_pipes() {
    let mut s = sh();
    out(&mut s, "mkdir -p /tmp/t/a/b; cd /tmp/t");
    out(&mut s, "printf 'b\\na\\nc\\na\\n' > f.txt");
    assert_eq!(out(&mut s, "sort f.txt | uniq"), "a\nb\nc\n");
    assert_eq!(
        out(&mut s, "sort f.txt | uniq -c | sort -rn | head -1").trim(),
        "2 a"
    );
    assert_eq!(out(&mut s, "wc -l < f.txt").trim(), "4");
    assert_eq!(out(&mut s, "cat f.txt | grep -c a").trim(), "2");
    assert_eq!(out(&mut s, "echo hi >> f.txt; tail -n1 f.txt"), "hi\n");
}

#[test]
fn cp_mv_rm_tree() {
    let mut s = sh();
    out(
        &mut s,
        "mkdir -p /tmp/x/d1; cd /tmp/x; echo 1 > d1/one; cp -r d1 d2; mv d2 d3",
    );
    assert_eq!(out(&mut s, "cat d3/one"), "1\n");
    assert_eq!(out(&mut s, "ls -1"), "d1\nd3\n");
    out(&mut s, "rm -rf d1 d3");
    assert_eq!(out(&mut s, "ls"), "");
    let (_, e) = run(&mut s, "rm nothing");
    assert!(e.contains("No such file"));
    let (_, e) = run(&mut s, "rm /");
    assert!(!e.is_empty());
}

#[test]
fn expansion_and_logic() {
    let mut s = sh();
    assert_eq!(out(&mut s, "X=5; echo $((X*2)) $X"), "10 5\n");
    assert_eq!(out(&mut s, "echo $(echo a b) | wc -w").trim(), "2");
    assert_eq!(out(&mut s, "false || echo yes"), "yes\n");
    assert_eq!(out(&mut s, "true && echo ok; false && echo no"), "ok\n");
    assert_eq!(out(&mut s, "echo 'a   b' \"c   d\""), "a   b c   d\n");
    out(&mut s, "cd /tmp; touch a1 a2 b1");
    assert_eq!(out(&mut s, "echo a*"), "a1 a2\n");
}

#[test]
fn text_tools() {
    let mut s = sh();
    assert_eq!(
        out(&mut s, "echo hello world | sed 's/o/0/g'"),
        "hell0 w0rld\n"
    );
    assert_eq!(out(&mut s, "echo a:b:c | cut -d: -f2"), "b\n");
    assert_eq!(out(&mut s, "echo abc | tr a-c A-C"), "ABC\n");
    assert_eq!(out(&mut s, "echo 'x y z' | awk '{print $2}'"), "y\n");
    assert_eq!(out(&mut s, "seq 3 | tac"), "3\n2\n1\n");
    assert_eq!(out(&mut s, "printf '%05d|%-3s|\\n' 42 ab"), "00042|ab |\n");
    assert_eq!(out(&mut s, "echo foo | base64"), "Zm9vCg==\n");
    assert_eq!(out(&mut s, "echo Zm9vCg== | base64 -d"), "foo\n");
    assert_eq!(
        out(&mut s, "printf abc | sha256sum")
            .split_whitespace()
            .next()
            .unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn grep_variants() {
    let mut s = sh();
    out(&mut s, "cd /tmp; printf 'one\\ntwo\\nthree\\n' > g");
    assert_eq!(out(&mut s, "grep -n t g"), "2:two\n3:three\n");
    assert_eq!(out(&mut s, "grep -v t g"), "one\n");
    assert_eq!(out(&mut s, "grep -i 'ONE' g"), "one\n");
    assert_eq!(out(&mut s, "grep -E '^(one|two)$' g"), "one\ntwo\n");
    let (_, _) = run(&mut s, "grep zzz g");
    assert_eq!(out(&mut s, "grep zzz g; echo $?"), "1\n");
}

#[test]
fn find_diff_test() {
    let mut s = sh();
    out(
        &mut s,
        "mkdir -p /tmp/fd/s; cd /tmp/fd; echo a > s/x.txt; echo b > y.log",
    );
    assert_eq!(out(&mut s, "find . -name '*.txt'"), "./s/x.txt\n");
    assert_eq!(out(&mut s, "find . -type d | sort"), ".\n./s\n");
    out(&mut s, "printf 'a\\nb\\n' > p; printf 'a\\nc\\n' > q");
    assert!(out(&mut s, "diff p q").contains("< b"));
    assert_eq!(out(&mut s, "diff p p; echo $?"), "0\n");
    assert_eq!(out(&mut s, "test -f p && echo y"), "y\n");
    assert_eq!(out(&mut s, "[ 3 -lt 5 ] && echo y"), "y\n");
}

#[test]
fn chmod_ls_stat() {
    let mut s = sh();
    out(&mut s, "cd /tmp; touch m; chmod 640 m");
    assert!(out(&mut s, "ls -l m").starts_with("-rw-r----- "));
    out(&mut s, "chmod u+x,g+w m");
    assert_eq!(out(&mut s, "stat -c %a m"), "760\n");
    out(&mut s, "ln -s m lnk");
    assert_eq!(out(&mut s, "readlink lnk"), "m\n");
}

#[test]
fn system_commands_and_unknown() {
    let mut s = sh();
    assert!(out(&mut s, "uname -a").starts_with("Ferrite"));
    assert!(out(&mut s, "date -d @0 +%F").starts_with("1970-01-01"));
    assert!(out(&mut s, "cal 2 2024").contains("29"));
    let (_, e) = run(&mut s, "nonexistent-cmd");
    assert!(e.contains("not found"));
    assert!(out(&mut s, "help").contains("grep"));
    assert!(out(&mut s, "ps aux").contains("init"));
}

// ---- strict numeric arguments: invalid numbers are errors with a non-zero status, never defaults

#[test]
fn awk_nr_patterns_strict() {
    let mut s = sh();
    out(&mut s, "cd /tmp; printf 'a\\nb\\nc\\n' > n3");
    assert_eq!(out(&mut s, "awk 'NR==2 {print $1}' n3"), "b\n");
    assert_eq!(out(&mut s, "awk 'NR>1 {print $1}' n3"), "b\nc\n");
    assert_eq!(out(&mut s, "awk 'NR<3 {print $1}' n3"), "a\nb\n");
    for p in ["NR==x", "NR>", "NR<abc", "NR==-1"] {
        let (o, e) = run(&mut s, &format!("awk '{p} {{print $1}}' n3"));
        assert_eq!(o, "", "{p}");
        assert!(e.contains("awk: invalid number"), "{p}: {e}");
        assert_eq!(
            out(
                &mut s,
                &format!("awk '{p} {{print $1}}' n3 2>/dev/null; echo $?")
            ),
            "1\n"
        );
    }
    let (o, e) = run(&mut s, "awk 'foo {print $1}' n3");
    assert_eq!(o, "");
    assert!(e.contains("unsupported pattern"));
    let (_, e) = run(&mut s, "awk '/(/ {print}' n3");
    assert!(e.contains("awk: invalid regex"));
    let (_, e) = run(&mut s, "awk '{print $x}' n3");
    assert!(e.contains("unsupported field expression"));
}

#[test]
fn sed_addresses_strict() {
    let mut s = sh();
    out(&mut s, "cd /tmp; printf '1\\n2\\n3\\n4\\n' > n4");
    assert_eq!(out(&mut s, "sed -n '2,3p' n4"), "2\n3\n");
    assert_eq!(out(&mut s, "sed -n '3,$p' n4"), "3\n4\n");
    assert_eq!(out(&mut s, "sed -n '2p' n4"), "2\n");
    for script in ["2,xp", "1,2,3p", "0p", "0,2p", "1$p", "$,2p"] {
        let (o, e) = run(&mut s, &format!("sed -n '{script}' n4"));
        assert_eq!(o, "", "{script}");
        assert!(e.contains("sed: invalid"), "{script}: {e}");
        assert_eq!(
            out(
                &mut s,
                &format!("sed -n '{script}' n4 2>/dev/null; echo $?")
            ),
            "1\n"
        );
    }
}

#[test]
fn xxd_length_strict() {
    let mut s = sh();
    out(&mut s, "cd /tmp; printf '0123456789abcdefXYZ' > hx");
    assert_eq!(out(&mut s, "xxd -l 16 hx").lines().count(), 1);
    assert_eq!(out(&mut s, "xxd hx").lines().count(), 2);
    let (o, e) = run(&mut s, "xxd -l abc hx");
    assert_eq!(o, "");
    assert!(e.contains("invalid length: 'abc'"));
    assert_eq!(out(&mut s, "xxd -l -4 hx 2>/dev/null; echo $?"), "2\n");
}

#[test]
fn history_count_strict() {
    let mut s = sh();
    out(&mut s, "echo a; echo b; echo c");
    assert_eq!(out(&mut s, "history 1").lines().count(), 1);
    let (o, e) = run(&mut s, "history abc");
    assert_eq!(o, "");
    assert!(e.contains("history: abc: numeric argument required"));
    assert_eq!(out(&mut s, "history abc 2>/dev/null; echo $?"), "1\n");
}

#[test]
fn expr_substr_strict() {
    let mut s = sh();
    assert_eq!(out(&mut s, "expr substr hello 2 3"), "ell\n");
    assert_eq!(out(&mut s, "expr substr hello 0 3; echo $?"), "\n1\n");
    let (o, e) = run(&mut s, "expr substr hello x 3");
    assert_eq!(o, "");
    assert!(e.contains("expr: non-integer argument"));
    assert_eq!(
        out(&mut s, "expr substr hello 2 y 2>/dev/null; echo $?"),
        "2\n"
    );
}

#[test]
fn printf_numeric_strict() {
    let mut s = sh();
    assert_eq!(
        out(&mut s, "printf '%d %x %X %o %u|' 42 255 255 8 7"),
        "42 ff FF 10 7|"
    );
    assert_eq!(out(&mut s, "printf '%d %d %d|' 0x10 010 -5"), "16 8 -5|");
    assert_eq!(out(&mut s, "printf '%d|' \"'A\""), "65|");
    assert_eq!(out(&mut s, "printf '%d|%x|' ; echo $?"), "0|0|0\n");
    assert_eq!(out(&mut s, "printf '%.2f|' 3.14159"), "3.14|");
    for fmt in ["%d", "%i", "%x", "%X", "%o", "%u", "%f"] {
        let (o, e) = run(&mut s, &format!("printf '{fmt}|' abc"));
        assert_eq!(o, if fmt == "%f" { "0.000000|" } else { "0|" }, "{fmt}");
        assert!(e.contains("printf: abc: invalid number"), "{fmt}: {e}");
        assert_eq!(
            out(
                &mut s,
                &format!("printf '{fmt}|' abc 2>/dev/null >/dev/null; echo $?")
            ),
            "1\n"
        );
    }
    let (_, e) = run(&mut s, "printf '%d' 12x");
    assert!(e.contains("12x: invalid number"));
    let (_, e) = run(&mut s, "printf '%d' 99999999999999999999");
    assert!(e.contains("out of range"));
}

#[test]
fn other_numeric_args_strict() {
    let mut s = sh();
    out(
        &mut s,
        "cd /tmp; printf 'b 2\\na 1\\n' > ks; printf 'a:b:c\\n' > cf",
    );
    // sort -k
    assert_eq!(out(&mut s, "sort -k2 -n ks"), "a 1\nb 2\n");
    for k in ["x", "0", "2,y", "1,"] {
        let (o, e) = run(&mut s, &format!("sort -k {k} ks"));
        assert_eq!(o, "", "{k}");
        assert!(e.contains("sort: "), "{k}: {e}");
    }
    // cut lists
    assert_eq!(out(&mut s, "cut -d: -f1,3 cf"), "a:c\n");
    for f in ["x", "0", "1,,2", "-", "3-1", "1-z"] {
        let (o, e) = run(&mut s, &format!("cut -d: -f {f} cf"));
        assert_eq!(o, "", "{f}");
        assert!(e.contains("cut: "), "{f}: {e}");
    }
    // grep -m
    assert_eq!(out(&mut s, "grep -m 1 [ab] ks"), "b 2\n");
    let (_, e) = run(&mut s, "grep -m x a ks");
    assert!(e.contains("invalid max count: 'x'"));
    // cal
    assert!(out(&mut s, "cal 2 2024").contains("29"));
    let (o, e) = run(&mut s, "cal 2 abc");
    assert_eq!(o, "");
    assert!(e.contains("illegal numeric value: 'abc'"));
    assert_eq!(out(&mut s, "cal 1 2 3 2>/dev/null; echo $?"), "1\n");
    // xargs -n
    assert_eq!(out(&mut s, "echo a b c | xargs -n 2 echo"), "a b\nc\n");
    for n in ["x", "0"] {
        let (o, e) = run(&mut s, &format!("echo a b | xargs -n {n} echo"));
        assert_eq!(o, "", "{n}");
        assert!(e.contains("invalid number for -n option"), "{n}: {e}");
    }
    // find -type
    out(&mut s, "mkdir -p /tmp/ft; touch /tmp/ft/f1");
    assert_eq!(out(&mut s, "find /tmp/ft -type f"), "/tmp/ft/f1\n");
    let (o, e) = run(&mut s, "find /tmp/ft -type z");
    assert_eq!(o, "");
    assert!(e.contains("unknown argument to -type"));
    let (_, e) = run(&mut s, "find /tmp/ft -type");
    assert!(e.contains("missing argument"));
    // exit
    let (_, e) = run(&mut s, "exit abc");
    assert!(e.contains("exit: abc: numeric argument required"));
}

/// Runs a line; returns (exit status, stderr).
fn rc(s: &mut Shell, line: &str) -> (i32, String) {
    let (_, e) = run(s, line);
    (s.status, e)
}

/// The stock shell plus an /etc/shadow (the stock image has none) so every protected file exists.
fn sys_shell() -> Shell {
    let mut s = sh();
    s.vfs
        .write_file("/", "/etc/shadow", b"root:*:0:0\n", false)
        .unwrap();
    s
}

fn assert_system_intact(s: &mut Shell) {
    for p in vfs::SYSTEM_PATHS {
        assert!(s.vfs.exists("/", p), "{p} was removed");
    }
    assert!(out(s, "cat /etc/passwd").starts_with("root:x:0:0:"));
    assert!(s.vfs.exists("/", "/home/root/README.txt"));
}

#[test]
fn the_reported_wipe_leaves_the_system_standing() {
    let mut s = sys_shell();
    out(&mut s, "cd /");
    for line in [
        "rm -rf root",
        "rm -rf ./**",
        "rm -rf /*",
        "rm -rf /",
        "rm -rf /.",
        "rm -rf /..",
        "rm -rf ./*/",
        "rm -rf /home/root",
    ] {
        let (st, e) = rc(&mut s, line);
        assert_ne!(st, 0, "{line}");
        assert!(!e.is_empty(), "{line} must say why");
    }
    assert_system_intact(&mut s);
    // the glob refusals name each path
    let (st, e) = rc(&mut s, "rm -rf ./**");
    assert_eq!(st, 1);
    for p in [
        "/bin", "/etc", "/home", "/tmp", "/usr", "/var", "/dev", "/mnt", "/opt", "/root",
    ] {
        assert!(
            e.contains(&format!("protected system path '{p}'")),
            "{p} not named in {e}"
        );
    }
    // the prompt and cd still work
    assert_eq!(s.prompt(), "root@ferrite:/ # ".replace("/ #", "/#"));
    out(&mut s, "cd; pwd");
    assert_eq!(out(&mut s, "cd; pwd"), "/home/root\n");
}

#[test]
fn rm_spellings_and_modes_are_all_refused() {
    let mut s = sys_shell();
    let cases = [
        "rm -rf /etc",
        "rm -rf /etc/",
        "rm -rf /etc//",
        "rm -rf /etc/.",
        "rm -rf /home/../etc",
        "rm -f /etc/passwd",
        "rm -f /etc/group /etc/shadow",
        "rm -rf /etc/passwd",
        "rm -d /mnt",
        "rm -d /opt",
        "rmdir /mnt /opt /dev /root /home/root",
        "unlink /etc/passwd",
        "rm -rfv /usr",
        "rm -fr /var",
        "rm -R /tmp",
    ];
    for line in cases {
        let (st, e) = rc(&mut s, line);
        assert_eq!(st, 1, "{line}: {e}");
        assert!(e.contains("protected system path"), "{line}: {e}");
    }
    // relative and chroot-like forms from inside a protected directory
    for (cwd, line) in [
        ("/etc", "rm -rf ."),
        ("/etc", "rm -rf ../etc"),
        ("/etc", "rm -rf ../../etc"),
        ("/etc", "rm -rf passwd"),
        ("/etc", "rm -f ./passwd ../etc/shadow"),
        ("/etc", "rm -rf *"),
        ("/home/root", "rm -rf ../root"),
        ("/home/root", "rm -rf ../../"),
        ("/home/root", "rm -rf ../.."),
        ("/home/root", "rm -rf ."),
        ("/home/root", "rm -rf /home/root/.."),
        ("/usr/bin", "rm -rf ../../usr"),
    ] {
        out(&mut s, &format!("cd {cwd}"));
        let (st, e) = rc(&mut s, line);
        assert_eq!(st, 1, "{cwd}: {line}: {e}");
        assert!(
            e.contains("protected system path") || e.contains("passwd"),
            "{cwd}: {line}: {e}"
        );
    }
    out(&mut s, "cd /");
    assert_system_intact(&mut s);
    // -f does not turn a refusal into success
    assert_eq!(rc(&mut s, "rm -f /etc/passwd").0, 1);
}

#[test]
fn rm_through_symlinks_cannot_reach_system_paths() {
    let mut s = sys_shell();
    out(
        &mut s,
        "mkdir /tmp/w; ln -s /etc /tmp/w/e; ln -s / /tmp/w/r; ln -s /etc/passwd /tmp/w/p",
    );
    for line in [
        "rm -rf /tmp/w/e/passwd",
        "rm -rf /tmp/w/e/shadow /tmp/w/e/group",
        "rm -rf /tmp/w/r/etc",
        "rm -rf /tmp/w/r/home/root",
        "rm -rf /tmp/w/r/bin",
    ] {
        let (st, e) = rc(&mut s, line);
        assert_eq!(st, 1, "{line}: {e}");
        assert!(e.contains("protected system path"), "{line}: {e}");
    }
    assert_system_intact(&mut s);
    // removing the links themselves (also with a trailing slash) must not touch their targets
    rc(&mut s, "rm -rf /tmp/w/e/");
    rc(&mut s, "rm /tmp/w/p");
    out(&mut s, "rm -rf /tmp/w");
    assert_system_intact(&mut s);
    assert!(!s.vfs.exists("/", "/tmp/w"));
}

#[test]
fn rm_glob_removes_unprotected_matches_and_reports_protected_ones() {
    let mut s = sys_shell();
    out(
        &mut s,
        "mkdir -p /tmp/g; cd /tmp/g; touch a1 a2 b1; mkdir d; touch d/x",
    );
    out(&mut s, "rm -rf a* d");
    assert_eq!(out(&mut s, "ls"), "b1\n");
    // a glob that mixes removable and protected paths: the removable ones go, the rest is reported
    out(&mut s, "cd /; touch /scratch1 /scratch2");
    let (st, e) = rc(&mut s, "rm -rf /scratch* /e*");
    assert_eq!(st, 1);
    assert!(e.contains("protected system path '/etc'"), "{e}");
    assert!(!s.vfs.exists("/", "/scratch1") && !s.vfs.exists("/", "/scratch2"));
    assert_system_intact(&mut s);
}

#[test]
fn recursive_rm_removes_what_it_may_and_reports_each_refusal() {
    let mut s = sys_shell();
    out(
        &mut s,
        "mkdir -p /srv/data/keep/inner /srv/data/other; touch /srv/data/a /srv/data/keep/f /srv/data/other/y",
    );
    s.vfs.protect("/srv/data/keep/f").unwrap();
    // /srv/data is an ancestor of a protected path, hence protected itself
    let (st, e) = rc(&mut s, "rm -rf /srv");
    assert_eq!(st, 1);
    assert!(e.contains("protected system path '/srv'"), "{e}");
    // a deletable directory that holds a protected child: every other child goes, each refusal
    // is reported and the status is non-zero
    out(
        &mut s,
        "mkdir -p /work/sub; touch /work/a /work/sub/b /work/sub/keep /work/z",
    );
    s.vfs.protect("/work/sub/keep").unwrap();
    // protect() also guards the ancestors, so the whole of /work is refused up front ...
    let (st, e) = rc(&mut s, "rm -rf /work");
    assert_eq!(st, 1);
    assert!(e.contains("protected system path '/work'"), "{e}");
    // ... but an unprotected parent of a deeper walk is handled child by child
    out(
        &mut s,
        "mkdir -p /walk/p/q; touch /walk/p/q/f /walk/p/g /walk/h",
    );
    s.vfs.protect("/walk/p/q/f").unwrap();
    let (st, e) = rc(&mut s, "rm -rf /walk/h /walk/p/g /walk/p/q/f");
    assert_eq!(st, 1);
    assert!(e.contains("'/walk/p/q/f'"), "{e}");
    assert!(!s.vfs.exists("/", "/walk/h") && !s.vfs.exists("/", "/walk/p/g"));
    assert!(s.vfs.exists("/", "/walk/p/q/f"));
}

#[test]
fn mv_and_ln_cannot_move_or_replace_system_paths() {
    let mut s = sys_shell();
    out(&mut s, "touch /tmp/evil; mkdir /tmp/d");
    for line in [
        "mv /etc /tmp/etc",
        "mv /etc/passwd /tmp/p",
        "mv /home/root /tmp/h",
        "mv /bin /tmp/bin",
        "mv /tmp/evil /etc/passwd",
        "mv /tmp/evil /etc/shadow",
        "mv -f /tmp/evil /etc/group",
        "mv / /tmp/d",
        "mv /tmp /tmp/d/t",
        "mv /mnt /opt",
        "ln -sf /tmp/evil /etc/passwd",
        "ln -f /tmp/evil /etc/passwd",
        "ln -sf /tmp/evil /etc/shadow",
    ] {
        let (st, e) = rc(&mut s, line);
        assert_ne!(st, 0, "{line}");
        assert!(
            e.contains("protected system path")
                || e.contains("subdirectory of itself")
                || e.contains("same"),
            "{line}: {e}"
        );
    }
    assert_system_intact(&mut s);
    // a hard link to a system file is an ordinary name; the protected one still stays
    out(
        &mut s,
        "ln /etc/passwd /tmp/pw; mv /tmp/pw /tmp/pw2; rm /tmp/pw2",
    );
    assert_system_intact(&mut s);
    // moving things into protected directories is fine
    out(&mut s, "mv /tmp/evil /home/root/fine");
    assert!(s.vfs.exists("/", "/home/root/fine"));
}

#[test]
fn prompt_never_shows_a_bare_uid() {
    let mut s = sys_shell();
    assert_eq!(s.prompt(), "root@ferrite:~# ");
    s.uid = 1234;
    assert_eq!(s.prompt(), "uid1234@ferrite:~$ ");
    s.uid = 1000;
    assert_eq!(s.prompt(), "user@ferrite:~$ ");
    // even when /etc/passwd has been replaced by something without the entry
    s.vfs
        .write_file("/", "/etc/passwd", b"nobody:x:65534:65534:::\n", false)
        .unwrap();
    s.uid = 0;
    assert_eq!(s.prompt(), "uid0@ferrite:~# ");
    assert_eq!(s.user_label(7), "uid7");
}

#[test]
fn cd_with_no_args_explains_a_missing_home() {
    let mut s = sys_shell();
    out(&mut s, "cd /tmp");
    // the home directory cannot be removed; but HOME can point anywhere
    s.env.insert("HOME".into(), "/home/gone".into());
    let (st, e) = rc(&mut s, "cd");
    assert_eq!(st, 1);
    assert!(
        e.contains("home directory '/home/gone' does not exist"),
        "{e}"
    );
    let (st, e) = rc(&mut s, "cd ~");
    assert_eq!(st, 1, "{e}");
    assert_eq!(s.cwd, "/tmp");
    s.env.insert("HOME".into(), "/etc/passwd".into());
    assert_eq!(rc(&mut s, "cd").0, 1);
    s.env.remove("HOME");
    let (st, e) = rc(&mut s, "cd");
    assert_eq!(st, 1);
    assert!(e.contains("HOME not set"), "{e}");
    assert_eq!(s.cwd, "/tmp");
    // an explicit path still works
    assert_eq!(rc(&mut s, "cd /home/root").0, 0);
}
