//! Rebuilding a tree from a saved node table: the good case and every way it can be wrong.
use vfs::{Kind, Node, Vfs};

fn sample() -> Vfs {
    let mut v = Vfs::new();
    v.now = 77;
    v.mkdir("/", "/etc", 0o755).unwrap();
    v.mkdir("/", "/home", 0o755).unwrap();
    v.mkdir("/", "/home/alice", 0o700).unwrap();
    v.write_file("/", "/etc/passwd", b"root:x:0:0\n", false)
        .unwrap();
    v.link("/", "/etc/passwd", "/etc/passwd.bak").unwrap();
    v.symlink("/etc/passwd", "/", "/home/alice/pw").unwrap();
    v.chown("/", "/home/alice", Some(1000), Some(100)).unwrap();
    v.protect("/home/alice/keep").unwrap();
    v
}

fn table(v: &Vfs) -> Vec<Option<Node>> {
    v.slots().map(|n| n.cloned()).collect()
}

fn restore(t: Vec<Option<Node>>) -> Result<Vfs, vfs::RestoreError> {
    Vfs::restore(t, Vec::new(), 1 << 20, 0)
}

#[test]
fn round_trip_keeps_everything() {
    let v = sample();
    let r = Vfs::restore(
        table(&v),
        v.extra_protected().to_vec(),
        v.capacity,
        v.clock(),
    )
    .unwrap();
    assert_eq!(
        r.read_file("/", "/etc/passwd.bak").unwrap(),
        b"root:x:0:0\n"
    );
    assert_eq!(r.readlink("/", "/home/alice/pw").unwrap(), "/etc/passwd");
    let st = r.stat("/", "/home/alice", true).unwrap();
    assert_eq!((st.uid, st.gid, st.mode), (1000, 100, 0o700));
    assert_eq!(r.stat("/", "/etc/passwd", true).unwrap().nlink, 2);
    assert_eq!(r.used_bytes(), v.used_bytes());
    assert_eq!(r.clock(), 77);
    assert!(r.is_protected("/", "/home/alice/keep"));
}

#[test]
fn unlinked_open_files_are_not_saved() {
    let mut v = sample();
    v.write_file("/", "/etc/scratch", b"0123456789", false)
        .unwrap();
    let ino = v.resolve("/", "/etc/scratch", true).unwrap();
    v.pin(ino).unwrap();
    v.unlink("/", "/etc/scratch").unwrap();
    // the node is still open (and counted), but a saved table has no trace of it
    let t = table(&v);
    assert!(t[ino].is_none());
    let r = restore(t).unwrap();
    assert_eq!(r.used_bytes(), "root:x:0:0\n".len() + "/etc/passwd".len());
}

#[test]
fn every_inconsistency_is_refused() {
    let v = sample();
    let base = table(&v);
    let find = |name: &str| -> usize {
        let Kind::Dir { entries, .. } = &base[0].as_ref().unwrap().kind else {
            panic!()
        };
        let _ = name;
        *entries.values().next().unwrap()
    };
    let etc = find("etc");
    let mut cases: Vec<(&str, Vec<Option<Node>>)> = Vec::new();
    let mut t = base.clone();
    t[0] = None;
    cases.push(("no root", t));
    let mut t = base.clone();
    t[0].as_mut().unwrap().kind = Kind::File(vec![]);
    cases.push(("root is a file", t));
    let mut t = base.clone();
    if let Kind::Dir { entries, .. } = &mut t[0].as_mut().unwrap().kind {
        entries.insert("ghost".into(), 999);
    }
    cases.push(("dangling entry", t));
    let mut t = base.clone();
    if let Kind::Dir { entries, .. } = &mut t[0].as_mut().unwrap().kind {
        entries.insert("bad/name".into(), etc);
    }
    cases.push(("slash in a name", t));
    let mut t = base.clone();
    if let Kind::Dir { entries, .. } = &mut t[0].as_mut().unwrap().kind {
        entries.insert("etc2".into(), etc);
    }
    cases.push(("directory with two names", t));
    let mut t = base.clone();
    t[etc].as_mut().unwrap().nlink += 1;
    cases.push(("wrong directory link count", t));
    let mut t = base.clone();
    if let Kind::Dir { parent, .. } = &mut t[etc].as_mut().unwrap().kind {
        *parent = etc;
    }
    cases.push(("wrong parent", t));
    let mut t = base.clone();
    t[etc].as_mut().unwrap().mode = 0o17777;
    cases.push(("mode too wide", t));
    let mut t = base.clone();
    let f = t
        .iter()
        .position(|n| {
            matches!(
                n,
                Some(Node {
                    kind: Kind::File(_),
                    ..
                })
            )
        })
        .unwrap();
    t[f].as_mut().unwrap().nlink = 1;
    cases.push(("wrong file link count", t));
    let mut t = base.clone();
    t.push(Some(Node {
        kind: Kind::File(vec![1]),
        mode: 0o644,
        uid: 0,
        gid: 0,
        mtime: 0,
        ctime: 0,
        nlink: 1,
    }));
    cases.push(("nameless node", t));
    // a detached cycle of two directories, each with one name and a consistent parent
    let mut t = base.clone();
    let (a, b) = (t.len(), t.len() + 1);
    let dir = |parent: usize, child: usize, name: &str| Node {
        kind: Kind::Dir {
            entries: [(name.to_string(), child)].into(),
            parent,
        },
        mode: 0o755,
        uid: 0,
        gid: 0,
        mtime: 0,
        ctime: 0,
        nlink: 3,
    };
    t.push(Some(dir(b, b, "b")));
    t.push(Some(dir(a, a, "a")));
    cases.push(("detached cycle", t));
    for (what, t) in cases {
        assert!(restore(t).is_err(), "accepted: {what}");
    }
    let mut over = Vfs::restore(base.clone(), vec![], 4, 0);
    assert!(over.is_err(), "contents above the capacity were accepted");
    over = Vfs::restore(base, vec!["relative".into()], 1 << 20, 0);
    assert!(over.is_err());
}
