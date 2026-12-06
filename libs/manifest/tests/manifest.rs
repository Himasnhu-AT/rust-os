//! Edge cases and property-style tests (a fixed-seed xorshift generator: no dependencies, same
//! cases on every run).
use manifest::*;

const GOOD: &str = "manifest-version = 1
id = org.example.notes
version = 1.2.3
class = app
limit.memory-pages = 256
limit.threads = 4
limit.handles = 32
limit.shm-pages = 16
limit.cpu-permille = 200
limit.spawn-depth = 1
limit.ipc-per-sec = 200
cap = fs.private
cap = fs.grant documents ro
cap = net tcp example.org 80
cap = net tcp *.example.com 443
cap = window
cap = connect clipboard
cap = spawn org.example.helper
";

fn parse(s: &str) -> Result<Manifest, Error> {
    Manifest::parse(s.as_bytes())
}
fn kind(s: &str) -> Kind {
    parse(s).expect_err("must be rejected").kind
}
/// GOOD with one line replaced (the line must exist).
fn with(old: &str, new: &str) -> String {
    assert!(GOOD.contains(old), "{old}");
    GOOD.replacen(old, new, 1)
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[self.below(v.len())]
    }
}

#[test]
fn golden_parses_and_round_trips() {
    let m = parse(GOOD).unwrap();
    assert_eq!(m.id().as_str(), "org.example.notes");
    assert_eq!(
        m.version(),
        Version {
            major: 1,
            minor: 2,
            patch: 3
        }
    );
    assert_eq!(m.class(), Class::App);
    assert_eq!(m.limits().memory_pages, 256);
    assert_eq!(m.caps().len(), 7);
    assert_eq!(m.to_text(), GOOD);
}

#[test]
fn size_and_shape_limits() {
    assert_eq!(Manifest::parse(b"").unwrap_err().kind, Kind::Empty);
    let big = vec![b'a'; MAX_BYTES + 1];
    assert_eq!(Manifest::parse(&big).unwrap_err().kind, Kind::TooLarge);
    // exactly at the limit is not "too large" (it fails later, for another reason)
    let at = vec![b'a'; MAX_BYTES];
    assert_ne!(Manifest::parse(&at).unwrap_err().kind, Kind::TooLarge);
    assert_eq!(kind(&GOOD[..GOOD.len() - 1]), Kind::NoFinalNewline);
    let long = format!("{GOOD}cap = connect {}\n", "a".repeat(MAX_LINE));
    assert_eq!(kind(&long), Kind::LineTooLong);
}

#[test]
fn byte_level_rejections() {
    assert_eq!(kind(&GOOD.replace('\n', "\r\n")), Kind::BadByte);
    assert_eq!(kind(&with("class = app", "class =\tapp")), Kind::BadByte);
    assert_eq!(
        kind(&with("class = app", "class = \u{e4}pp")),
        Kind::BadByte
    );
    let mut nul = GOOD.as_bytes().to_vec();
    nul[3] = 0;
    assert_eq!(Manifest::parse(&nul).unwrap_err().kind, Kind::BadByte);
    // the error names the line
    assert_eq!(
        parse(&with("version = 1.2.3", "version = 1.2.\u{7f}"))
            .unwrap_err()
            .line,
        3
    );
}

#[test]
fn canonical_form_only() {
    assert_eq!(kind(&format!("# hi\n{GOOD}")), Kind::NotCanonical);
    assert_eq!(kind(&GOOD.replacen('\n', "\n\n", 1)), Kind::NotCanonical);
    assert_eq!(kind(&format!("{GOOD}\n")), Kind::NotCanonical);
    assert_eq!(kind(&with("id = org", "id  = org")), Kind::WrongKey("id"));
    assert_eq!(kind(&with("id = org", "id =  org")), Kind::BadValue("id"));
    assert_eq!(
        kind(&with("id = org.example.notes", "id =")),
        Kind::WrongKey("id")
    );
    assert_eq!(
        kind(&with(
            "id = org.example.notes\nversion = 1.2.3",
            "version = 1.2.3\nid = org.example.notes"
        )),
        Kind::WrongKey("id")
    );
    assert_eq!(
        kind(&GOOD.replace("manifest-version = 1\n", "")),
        Kind::WrongKey("manifest-version")
    );
    assert_eq!(
        kind(&with("limit.threads = 4\n", "")),
        Kind::WrongKey("limit.threads")
    );
    assert_eq!(kind(&format!("{GOOD}extra = 1\n")), Kind::UnknownKey);
    assert_eq!(kind(&format!("{GOOD}cap=window\n")), Kind::UnknownKey);
    // a duplicated scalar key shows up as a key in the wrong place
    assert_eq!(
        kind(&with("class = app\n", "class = app\nclass = app\n")),
        Kind::WrongKey("limit.memory-pages")
    );
    assert_eq!(
        kind(&with("manifest-version = 1", "manifest-version = 2")),
        Kind::UnsupportedVersion
    );
    assert_eq!(
        kind(&with("manifest-version = 1", "manifest-version = 01")),
        Kind::BadNumber
    );
}

#[test]
fn numbers_are_strict() {
    for bad in ["+4", "-4", "04", "4 ", "0x4", "4.0", "", "99999999999"] {
        let t = with("limit.threads = 4", &format!("limit.threads = {bad}"));
        let k = kind(&t);
        assert!(
            matches!(k, Kind::BadNumber | Kind::WrongKey(_)),
            "{bad:?} -> {k:?}"
        );
    }
    assert_eq!(
        kind(&with("limit.threads = 4", "limit.threads = 65")),
        Kind::OutOfRange("limit.threads")
    );
    assert_eq!(
        kind(&with("limit.threads = 4", "limit.threads = 0")),
        Kind::OutOfRange("limit.threads")
    );
    assert_eq!(
        kind(&with("limit.memory-pages = 256", "limit.memory-pages = 0")),
        Kind::OutOfRange("limit.memory-pages")
    );
    assert_eq!(
        kind(&with(
            "limit.memory-pages = 256",
            "limit.memory-pages = 65537"
        )),
        Kind::OutOfRange("limit.memory-pages")
    );
    assert_eq!(
        kind(&with("limit.handles = 32", "limit.handles = 65")),
        Kind::OutOfRange("limit.handles")
    );
    assert_eq!(
        kind(&with("limit.cpu-permille = 200", "limit.cpu-permille = 0")),
        Kind::OutOfRange("limit.cpu-permille")
    );
    assert_eq!(
        kind(&with(
            "limit.cpu-permille = 200",
            "limit.cpu-permille = 1001"
        )),
        Kind::OutOfRange("limit.cpu-permille")
    );
    assert_eq!(
        kind(&with("limit.shm-pages = 16", "limit.shm-pages = 257")),
        Kind::OutOfRange("limit.shm-pages")
    );
    assert_eq!(
        kind(&with("limit.ipc-per-sec = 200", "limit.ipc-per-sec = 0")),
        Kind::OutOfRange("limit.ipc-per-sec")
    );
    assert_eq!(
        kind(&with("version = 1.2.3", "version = 1.2.65536")),
        Kind::BadNumber
    );
    assert_eq!(
        kind(&with("version = 1.2.3", "version = 1.2")),
        Kind::BadValue("version")
    );
    assert_eq!(
        kind(&with("version = 1.2.3", "version = 1.02.3")),
        Kind::BadNumber
    );
    // boundaries that are allowed
    let ok = with("limit.shm-pages = 16", "limit.shm-pages = 0");
    assert!(parse(&ok).is_ok());
    assert!(
        parse(&with(
            "limit.memory-pages = 256",
            "limit.memory-pages = 65536"
        ))
        .is_ok()
    );
}

#[test]
fn ids_and_names() {
    for bad in [
        "org",
        "o",
        "Org.example.x",
        "org..x",
        ".org.x",
        "org.x.",
        "org.-x.y",
        "org.x-.y",
        "1org.x.y",
        "org.exa_mple.y",
        "a.b.c.d.e.f.g.h.i",
        "org.example.",
        "",
    ] {
        let t = with("id = org.example.notes", &format!("id = {bad}"));
        assert!(parse(&t).is_err(), "{bad:?} accepted");
    }
    assert!(AppId::new(&format!("org.{}", "a".repeat(32))).is_ok());
    assert!(
        AppId::new(&format!(
            "org.{}.{}.{}",
            "a".repeat(20),
            "b".repeat(20),
            "c".repeat(19)
        ))
        .is_err()
    ); // 65 bytes
    assert!(
        AppId::new(&format!(
            "org.{}.{}.{}",
            "a".repeat(20),
            "b".repeat(20),
            "c".repeat(18)
        ))
        .is_ok()
    ); // 64 bytes
    assert!(AppId::new(&format!("org.{}", "a".repeat(33))).is_err()); // label over 32
    for bad in ["", "Clip", "a.b", "-a", "a-", "1a", "a_b", &"a".repeat(33)] {
        assert!(ServiceName::new(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn reserved_services_cannot_be_requested() {
    for s in RESERVED_SERVICES {
        let t = with("cap = connect clipboard", &format!("cap = connect {s}"));
        let k = kind(&t);
        assert!(
            k == Kind::ReservedService || k == Kind::CapsNotSorted,
            "{s}: {k:?}"
        );
        assert_eq!(ServiceName::new(s), Err(Kind::ReservedService), "{s}");
    }
}

#[test]
fn hosts_have_no_spelling_for_any() {
    for bad in [
        "*",
        "*.",
        "*.com",
        "com",
        "localhost",
        "*.*.example.com",
        "ex*.example.com",
        "a.*.com",
        "10.0.0.1",
        "example.com.",
        "-a.com",
        "a-.com",
        "Example.com",
        "exa mple.com",
        "a..com",
        "*.1",
        "",
    ] {
        assert!(HostPat::parse(bad).is_err(), "{bad:?} accepted");
    }
    assert!(HostPat::parse("example.com").is_ok());
    assert!(HostPat::parse("*.example.com").is_ok());
    assert!(HostPat::parse("a.b-c.example1.com").is_ok());
    assert!(HostPat::parse(&format!("{}.com", "a".repeat(63))).is_ok());
    assert!(HostPat::parse(&format!("{}.com", "a".repeat(64))).is_err());
    let long = format!(
        "{}.com",
        [
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(63),
            "d".repeat(63)
        ]
        .join(".")
    );
    assert!(HostPat::parse(&long).is_err()); // over 253
}

#[test]
fn host_coverage_table() {
    let h = |s| HostPat::parse(s).unwrap();
    assert!(h("*.example.com").covers(&h("a.example.com")));
    assert!(h("*.example.com").covers(&h("a.b.example.com")));
    assert!(h("*.example.com").covers(&h("*.b.example.com")));
    assert!(h("*.example.com").covers(&h("*.example.com")));
    assert!(
        !h("*.example.com").covers(&h("example.com")),
        "the bare domain is not a subdomain"
    );
    assert!(
        !h("*.example.com").covers(&h("badexample.com")),
        "suffix match needs a label boundary"
    );
    assert!(!h("*.example.com").covers(&h("*.badexample.com")));
    assert!(
        !h("*.b.example.com").covers(&h("*.example.com")),
        "wider wildcard is an escalation"
    );
    assert!(!h("example.com").covers(&h("*.example.com")));
    assert!(h("example.com").covers(&h("example.com")));
    assert!(!h("example.com").covers(&h("example.org")));
}

#[test]
fn capability_lines() {
    let swap = |new: &str| with("cap = window", new);
    for bad in [
        "cap = fs.private extra",
        "cap = fs.grant documents",
        "cap = fs.grant /etc rw",
        "cap = fs.grant documents rwx",
        "cap = net tcp example.com",
        "cap = net tcp example.com 0",
        "cap = net tcp example.com 65536",
        "cap = net tcp example.com 080",
        "cap = net icmp example.com 1",
        "cap = net tcp  example.com 80",
        "cap = bogus",
        "cap = ",
        "cap = window ",
        "cap = connect",
        "cap = spawn org",
        "cap = Window",
    ] {
        assert!(parse(&swap(bad)).is_err(), "{bad:?} accepted");
    }
    assert_eq!(kind(&swap("cap = bogus")), Kind::UnknownCap);
    assert!(kind(&swap("cap = net tcp example.com 0")) == Kind::OutOfRange("net port"));
}

#[test]
fn capability_order_is_strict() {
    // swapped, duplicated
    assert_eq!(
        kind(&with(
            "cap = fs.private\ncap = fs.grant documents ro\n",
            "cap = fs.grant documents ro\ncap = fs.private\n"
        )),
        Kind::CapsNotSorted
    );
    assert_eq!(
        kind(&with("cap = window\n", "cap = window\ncap = window\n")),
        Kind::CapsNotSorted
    );
    // a read-only and a read-write grant of the same directory are two different entries, both allowed
    assert!(
        parse(&with(
            "cap = fs.grant documents ro\n",
            "cap = fs.grant documents ro\ncap = fs.grant documents rw\n"
        ))
        .is_ok()
    );
}

#[test]
fn too_many_caps() {
    let head = &GOOD[..GOOD.find("cap = ").unwrap()];
    let head = head.replace("limit.spawn-depth = 1", "limit.spawn-depth = 0");
    let line = |i: usize| format!("cap = net tcp h{i:02}.example.com 443\n");
    let mk = |n: usize| (0..n).map(line).fold(head.clone(), |a, l| a + &l);
    assert!(parse(&mk(MAX_CAPS)).is_ok());
    assert_eq!(kind(&mk(MAX_CAPS + 1)), Kind::TooManyCaps);
}

#[test]
fn cross_field_rules() {
    // spawn cap and spawn depth must agree
    assert_eq!(
        kind(&with("limit.spawn-depth = 1", "limit.spawn-depth = 0")),
        Kind::SpawnInconsistent
    );
    assert_eq!(
        kind(&with("cap = spawn org.example.helper\n", "")),
        Kind::SpawnInconsistent
    );
    assert_eq!(
        kind(&with(
            "cap = spawn org.example.helper",
            "cap = spawn org.example.notes"
        )),
        Kind::BadValue("spawn")
    );
    // a helper has no window
    assert_eq!(
        kind(&with("class = app", "class = helper")),
        Kind::BadValue("class")
    );
    assert!(parse(&with("class = app", "class = helper").replace("cap = window\n", "")).is_ok());
    assert_eq!(
        kind(&with("class = app", "class = daemon")),
        Kind::BadValue("class")
    );
    assert_eq!(
        kind(&with("class = app", "class = system")),
        Kind::BadValue("class")
    );
}

#[test]
fn every_truncation_and_single_byte_edit_is_handled() {
    let b = GOOD.as_bytes();
    for n in 0..b.len() {
        assert!(
            Manifest::parse(&b[..n]).is_err(),
            "prefix of {n} bytes accepted"
        );
    }
    // every single-byte replacement either fails or yields a manifest whose canonical text is the input
    for i in 0..b.len() {
        for repl in [
            0u8, b' ', b'\n', b'0', b'9', b'a', b'z', b'*', b'-', b'.', 0xff, b'#',
        ] {
            let mut m = b.to_vec();
            m[i] = repl;
            if let Ok(p) = Manifest::parse(&m) {
                assert_eq!(
                    p.to_text().as_bytes(),
                    &m[..],
                    "non-canonical text accepted at {i}"
                );
            }
        }
    }
}

// ---------------------------------------------------------------- generators

fn gen_host(r: &mut Rng) -> HostPat {
    let labels = ["a", "b", "mail", "cdn", "x1", "api"];
    let doms = [
        "example.com",
        "example.org",
        "svc.example.net",
        "b.example.com",
    ];
    let h = format!("{}.{}", r.pick(&labels), r.pick(&doms));
    HostPat::parse(&match r.below(3) {
        0 => format!("*.{}", r.pick(&doms)),
        1 => h,
        _ => r.pick(&doms).to_string(),
    })
    .unwrap()
}

fn gen_cap(r: &mut Rng) -> Cap {
    let dirs = [
        Dir::Documents,
        Dir::Downloads,
        Dir::Music,
        Dir::Pictures,
        Dir::Removable,
    ];
    let services = ["clipboard", "notify", "print", "speech"];
    let apps = ["org.example.helper", "org.example.viewer", "org.other.tool"];
    match r.below(6) {
        0 => Cap::FsPrivate,
        1 => Cap::FsGrant {
            dir: *r.pick(&dirs),
            write: r.below(2) == 0,
        },
        2 => Cap::Net {
            proto: if r.below(2) == 0 {
                Proto::Tcp
            } else {
                Proto::Udp
            },
            host: gen_host(r),
            port: *r.pick(&[53, 80, 443, 8080]),
        },
        3 => Cap::Window,
        4 => Cap::Connect(ServiceName::new(r.pick(&services)).unwrap()),
        _ => Cap::Spawn(AppId::new(r.pick(&apps)).unwrap()),
    }
}

fn gen_capset(r: &mut Rng) -> CapSet {
    let n = r.below(10);
    let mut v: Vec<Cap> = (0..n).map(|_| gen_cap(r)).collect();
    v.sort();
    v.dedup();
    CapSet::new(v).unwrap()
}

fn gen_limits(r: &mut Rng, spawn: bool) -> Limits {
    Limits::new([
        1 + r.below(65536) as u32,
        1 + r.below(64) as u32,
        1 + r.below(64) as u32,
        r.below(257) as u32,
        1 + r.below(1000) as u32,
        if spawn { 1 + r.below(3) as u32 } else { 0 },
        1 + r.below(10000) as u32,
    ])
    .unwrap()
}

fn gen_manifest(r: &mut Rng) -> Manifest {
    let ids = [
        "org.example.notes",
        "com.acme.app",
        "net.x.y.z",
        "io.a1.b-2",
    ];
    loop {
        let caps = gen_capset(r);
        let spawn = caps.as_slice().iter().any(|c| matches!(c, Cap::Spawn(_)));
        let class = if r.below(4) == 0 {
            Class::Helper
        } else {
            Class::App
        };
        let m = Manifest::new(
            AppId::new(r.pick(&ids)).unwrap(),
            Version {
                major: r.below(70000) as u16,
                minor: r.below(100) as u16,
                patch: r.below(100) as u16,
            },
            class,
            gen_limits(r, spawn),
            caps,
        );
        if let Ok(m) = m {
            return m;
        }
    }
}

/// A set covered by caps, made only by weakening: drop, rw to ro, wildcard to a name below it.
fn weaken(r: &mut Rng, caps: &CapSet) -> CapSet {
    let mut v = Vec::new();
    for c in caps.as_slice() {
        if r.below(3) == 0 {
            continue;
        }
        v.push(match c {
            Cap::FsGrant { dir, write: true } if r.below(2) == 0 => Cap::FsGrant {
                dir: *dir,
                write: false,
            },
            Cap::Net {
                proto,
                host: HostPat::Suffix(s),
                port,
            } if r.below(2) == 0 => Cap::Net {
                proto: *proto,
                host: HostPat::parse(&format!("w{}.{s}", r.below(5))).unwrap(),
                port: *port,
            },
            c => c.clone(),
        });
    }
    v.sort();
    v.dedup();
    CapSet::new(v).unwrap()
}

#[test]
fn property_text_round_trip() {
    let mut r = Rng(0x9e3779b97f4a7c15);
    for _ in 0..3000 {
        let m = gen_manifest(&mut r);
        let t = m.to_text();
        assert!(t.len() <= MAX_BYTES);
        let p = Manifest::parse(t.as_bytes()).unwrap_or_else(|e| panic!("{e:?}\n{t}"));
        assert_eq!(p, m);
        assert_eq!(p.to_text(), t, "encode(parse(x)) == x");
    }
}

#[test]
fn property_mutated_text_never_panics_and_accepts_only_canonical() {
    let mut r = Rng(42);
    let mut accepted = 0;
    for _ in 0..4000 {
        let mut t = gen_manifest(&mut r).to_text().into_bytes();
        for _ in 0..1 + r.below(4) {
            let i = r.below(t.len());
            match r.below(4) {
                0 => t[i] = r.next() as u8,
                1 => {
                    t.remove(i);
                }
                2 => t.insert(i, r.next() as u8),
                _ => {
                    let j = r.below(t.len());
                    t.swap(i, j);
                }
            }
            if t.is_empty() {
                t.push(b'\n');
            }
        }
        if let Ok(m) = Manifest::parse(&t) {
            accepted += 1;
            assert_eq!(m.to_text().as_bytes(), &t[..]);
        }
    }
    assert!(accepted < 4000);
    // random garbage
    for _ in 0..2000 {
        let n = r.below(300);
        let b: Vec<u8> = (0..n).map(|_| r.next() as u8).collect();
        assert!(Manifest::parse(&b).is_err());
    }
}

#[test]
fn property_covers_is_a_preorder() {
    let mut r = Rng(7);
    for _ in 0..3000 {
        let a = gen_capset(&mut r);
        assert!(a.covers(&a), "reflexive");
        assert!(a.covers(&CapSet::empty()));
        let b = weaken(&mut r, &a);
        let c = weaken(&mut r, &b);
        assert!(a.covers(&b));
        assert!(b.covers(&c));
        assert!(a.covers(&c), "transitive");
        assert!(!CapSet::empty().covers(&a) || a.is_empty());
        // a strictly smaller set never covers its parent unless nothing was lost
        if !b.covers(&a) {
            assert_ne!(a, b);
        }
    }
}

#[test]
fn property_unrelated_caps_do_not_cover() {
    let mut r = Rng(11);
    for _ in 0..3000 {
        let (x, y) = (gen_cap(&mut r), gen_cap(&mut r));
        if x.covers(&y) && y.covers(&x) {
            assert_eq!(x, y, "mutual cover means equal");
        }
        let set = CapSet::new(vec![x.clone()]).unwrap();
        assert_eq!(set.allows(&y), x.covers(&y));
    }
}

#[test]
fn grant_partitions_and_never_widens() {
    let mut r = Rng(99);
    for _ in 0..3000 {
        let m = gen_manifest(&mut r);
        let approved = if r.below(2) == 0 {
            weaken(&mut r, m.caps())
        } else {
            gen_capset(&mut r)
        };
        let g = m.grant(&approved);
        assert!(m.caps().covers(&g.granted), "granted is part of requested");
        assert!(approved.covers(&g.granted), "granted is part of approved");
        assert_eq!(
            g.granted.len() + g.denied.len(),
            m.caps().len(),
            "partition"
        );
        for d in g.denied.as_slice() {
            assert!(!approved.allows(d));
            assert!(!g.granted.as_slice().contains(d));
        }
        // approving nothing grants nothing; approving everything grants everything
        assert!(m.grant(&CapSet::empty()).granted.is_empty());
        assert_eq!(m.grant(m.caps()).granted, *m.caps());
    }
}

fn eff(m: &Manifest) -> Effective {
    Effective {
        caps: m.caps().clone(),
        limits: *m.limits(),
    }
}

fn child(caps: &str, depth: u32) -> Manifest {
    let t = format!(
        "manifest-version = 1\nid = org.example.helper\nversion = 0.1.0\nclass = helper\nlimit.memory-pages = 64\nlimit.threads = 2\nlimit.handles = 16\nlimit.shm-pages = 4\nlimit.cpu-permille = 100\nlimit.spawn-depth = {depth}\nlimit.ipc-per-sec = 100\n{caps}"
    );
    parse(&t).unwrap_or_else(|e| panic!("{e:?}\n{t}"))
}

#[test]
fn spawn_rules() {
    let parent = eff(&parse(GOOD).unwrap());
    // a child with a subset of the parent's authority and no spawn rights of its own
    let ok = spawn_check(
        &parent,
        &child(
            "cap = fs.grant documents ro\ncap = net tcp a.example.com 443\n",
            0,
        ),
    )
    .unwrap();
    assert_eq!(ok.limits.spawn_depth, 0);
    assert!(parent.caps.covers(&ok.caps));
    // no caps at all is fine
    assert!(spawn_check(&parent, &child("", 0)).is_ok());
    // escalations, each named
    assert_eq!(
        spawn_check(&parent, &child("cap = fs.grant documents rw\n", 0)).unwrap_err(),
        SpawnDenied::Escalation(Cap::FsGrant {
            dir: Dir::Documents,
            write: true
        })
    );
    assert!(matches!(
        spawn_check(&parent, &child("cap = fs.grant music ro\n", 0)),
        Err(SpawnDenied::Escalation(_))
    ));
    assert!(
        matches!(
            spawn_check(&parent, &child("cap = net tcp example.com 443\n", 0)),
            Err(SpawnDenied::Escalation(_))
        ),
        "bare domain is outside *.example.com"
    );
    assert!(matches!(
        spawn_check(&parent, &child("cap = net tcp a.example.com 444\n", 0)),
        Err(SpawnDenied::Escalation(_))
    ));
    assert!(matches!(
        spawn_check(&parent, &child("cap = net udp a.example.com 443\n", 0)),
        Err(SpawnDenied::Escalation(_))
    ));
    // not on the parent's spawn list
    let mut other = child("", 0);
    other = Manifest::new(
        AppId::new("org.example.viewer").unwrap(),
        other.version(),
        other.class(),
        *other.limits(),
        other.caps().clone(),
    )
    .unwrap();
    assert_eq!(
        spawn_check(&parent, &other).unwrap_err(),
        SpawnDenied::NotPermitted
    );
}

#[test]
fn spawn_depth_and_limits() {
    let parent = eff(&parse(GOOD).unwrap()); // depth 1
    // child depth must be strictly below: depth 1 is refused (and needs a spawn cap it cannot have anyway)
    let mut deep = child("cap = spawn org.other.tool\n", 1);
    assert!(
        matches!(
            spawn_check(&parent, &deep),
            Err(SpawnDenied::DepthNotDecreasing)
        ),
        "{deep:?}"
    );
    // a parent at depth 0 cannot spawn
    let mut p0 = parent.clone();
    p0.limits.spawn_depth = 0;
    assert_eq!(
        spawn_check(&p0, &child("", 0)).unwrap_err(),
        SpawnDenied::DepthExhausted
    );
    // limit comparison, field by field
    let base = child("", 0);
    let mut fields: Vec<Limits> = Vec::new();
    let l = *base.limits();
    for i in 0..7 {
        let mut a = [
            l.memory_pages,
            l.threads,
            l.handles,
            l.shm_pages,
            l.cpu_permille,
            l.spawn_depth,
            l.ipc_per_sec,
        ];
        a[i] += 1;
        if let Ok(x) = Limits::new(a) {
            fields.push(x);
        }
    }
    for over in fields {
        let mut p = parent.clone();
        // make the parent exactly the child's limits except spawn depth, then grow the child by one field
        p.limits = Limits {
            spawn_depth: 1,
            ..l
        };
        let c = Manifest::new(
            base.id().clone(),
            base.version(),
            base.class(),
            over,
            base.caps().clone(),
        );
        let Ok(c) = c else { continue };
        let r = spawn_check(&p, &c);
        if over.spawn_depth > 0 {
            continue; // fails the spawn-consistency rule or depth rule instead
        }
        assert_eq!(r.unwrap_err(), SpawnDenied::LimitExceeded, "{over:?}");
    }
    deep = child("", 0);
    assert!(spawn_check(&parent, &deep).is_ok());
}

#[test]
fn property_spawn_never_escalates_and_depth_terminates() {
    let mut r = Rng(2024);
    let (mut spawned, mut refused) = (0, 0);
    for _ in 0..6000 {
        let pm = gen_manifest(&mut r);
        let parent = eff(&pm);
        let ids: Vec<AppId> = parent
            .caps
            .as_slice()
            .iter()
            .filter_map(|c| {
                if let Cap::Spawn(i) = c {
                    Some(i.clone())
                } else {
                    None
                }
            })
            .collect();
        if ids.is_empty() {
            continue;
        }
        // child: weakened caps (sometimes widened by one random cap), limits at or below the parent's
        // (sometimes one field pushed over)
        let mut caps = weaken(&mut r, &parent.caps);
        caps = CapSet::new(
            caps.as_slice()
                .iter()
                .filter(|c| !matches!(c, Cap::Spawn(_)))
                .cloned()
                .collect(),
        )
        .unwrap();
        if r.below(3) == 0 {
            let mut v = caps.as_slice().to_vec();
            v.push(gen_cap(&mut r));
            v.sort();
            v.dedup();
            caps = CapSet::new(v).unwrap();
        }
        let p = parent.limits;
        let mut a = [
            p.memory_pages,
            p.threads,
            p.handles,
            p.shm_pages,
            p.cpu_permille,
            0,
            p.ipc_per_sec,
        ];
        for x in a.iter_mut() {
            *x = if *x == 0 {
                0
            } else {
                1 + (r.next() % *x as u64) as u32
            };
        }
        if r.below(4) == 0 {
            let i = r.below(5);
            a[i] = [65536, 64, 64, 256, 1000][i].min(a[i] + 1 + r.below(3) as u32);
        }
        a[5] = r.below(4) as u32; // spawn depth, possibly not below the parent's
        let spawns = caps.as_slice().iter().any(|c| matches!(c, Cap::Spawn(_)));
        if spawns != (a[5] > 0) {
            continue;
        }
        let Ok(limits) = Limits::new(a) else { continue };
        let id = r.pick(&ids).clone();
        let Ok(cm) = Manifest::new(
            id,
            Version {
                major: 1,
                minor: 0,
                patch: 0,
            },
            Class::Helper,
            limits,
            caps,
        ) else {
            continue;
        };
        match spawn_check(&parent, &cm) {
            Ok(e) => {
                spawned += 1;
                assert!(
                    parent.caps.covers(&e.caps),
                    "child authority within parent's"
                );
                assert!(e.limits.within(&parent.limits));
                assert!(
                    e.limits.spawn_depth < parent.limits.spawn_depth,
                    "depth strictly decreases"
                );
                assert!(parent.caps.allows(&Cap::Spawn(cm.id().clone())));
            }
            Err(_) => refused += 1,
        }
    }
    assert!(
        spawned > 50 && refused > 50,
        "generator reaches both paths ({spawned}/{refused})"
    );
}
