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
