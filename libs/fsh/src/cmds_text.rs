//! Text-processing commands (filters).
use crate::opts::Opts;
use crate::regex::Regex;
use crate::util::{base64_decode, base64_encode, hex, sha256};
use crate::{CmdFn, Host, Io, Shell};
use alloc::{
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};

pub(crate) const TABLE: &[(&str, CmdFn)] = &[
    ("head", head),
    ("tail", tail),
    ("wc", wc),
    ("nl", nl),
    ("rev", rev),
    ("tac", tac),
    ("sort", sort),
    ("uniq", uniq),
    ("cut", cut),
    ("tr", tr),
    ("tee", tee),
    ("grep", grep),
    ("egrep", grep),
    ("fgrep", grep),
    ("sed", sed),
    ("awk", awk),
    ("paste", paste),
    ("fold", fold),
    ("seq", seq),
    ("echo", echo),
    ("printf", printf),
    ("yes", yes),
    ("diff", diff),
    ("cmp", cmp),
    ("comm", comm),
    ("xxd", xxd),
    ("hexdump", xxd),
    ("base64", base64),
    ("sha256sum", sha256sum),
    ("strings", strings),
    ("column", column),
    ("expand", expand),
];

pub(crate) fn read_inputs(
    sh: &Shell,
    io: &mut Io,
    cmd: &str,
    files: &[String],
) -> (Vec<(String, Vec<u8>)>, i32) {
    let mut v = Vec::new();
    let mut st = 0;
    if files.is_empty() {
        v.push(("-".to_string(), core::mem::take(&mut io.stdin)));
    }
    for f in files {
        if f == "-" {
            v.push((f.clone(), core::mem::take(&mut io.stdin)));
        } else {
            match sh.vfs.read_file(&sh.cwd, f) {
                Ok(d) => v.push((f.clone(), d)),
                Err(e) => {
                    io.error(cmd, &format!("{f}: {}", e.msg()));
                    st = 1;
                }
            }
        }
    }
    (v, st)
}

pub(crate) fn lines_of(data: &[u8]) -> Vec<String> {
    let t = String::from_utf8_lossy(data);
    let mut v: Vec<String> = t.split('\n').map(|s| s.to_string()).collect();
    if v.last().is_some_and(|l| l.is_empty()) {
        v.pop();
    }
    v
}

// ------------------------------------------------------------------ head / tail / wc

fn head(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "head", &argv[1..], "nc", "qv");
    let (ins, mut st) = read_inputs(sh, io, "head", &o.pos);
    let multi = ins.len() > 1 && !o.has('q') || o.has('v');
    for (i, (name, data)) in ins.iter().enumerate() {
        if multi {
            io.line(&format!(
                "{}==> {} <==",
                if i > 0 { "\n" } else { "" },
                if name == "-" { "standard input" } else { name }
            ));
        }
        if let Some(c) = o.val('c') {
            let Ok(n) = c.parse::<usize>() else {
                io.error("head", &format!("invalid number of bytes: '{c}'"));
                return 1;
            };
            io.out.extend_from_slice(&data[..n.min(data.len())]);
        } else {
            let n = o.val('n').unwrap_or("10");
            let ls = lines_of(data);
            let parsed = n.strip_prefix('-').unwrap_or(n).parse::<usize>();
            let Ok(k) = parsed else {
                io.error("head", &format!("invalid number of lines: '{n}'"));
                return 1;
            };
            let take = if n.starts_with('-') {
                ls.len().saturating_sub(k)
            } else {
                k
            };
            for l in ls.iter().take(take) {
                io.line(l);
            }
        }
    }
    if ins.is_empty() {
        st = 1;
    }
    st
}

fn tail(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "tail", &argv[1..], "nc", "qvf");
    let (ins, st) = read_inputs(sh, io, "tail", &o.pos);
    let multi = ins.len() > 1 && !o.has('q') || o.has('v');
    for (i, (name, data)) in ins.iter().enumerate() {
        if multi {
            io.line(&format!(
                "{}==> {} <==",
                if i > 0 { "\n" } else { "" },
                if name == "-" { "standard input" } else { name }
            ));
        }
        if let Some(c) = o.val('c') {
            let Ok(n) = c.trim_start_matches('+').parse::<usize>() else {
                io.error("tail", &format!("invalid number of bytes: '{c}'"));
                return 1;
            };
            let start = if c.starts_with('+') {
                n.saturating_sub(1).min(data.len())
            } else {
                data.len().saturating_sub(n)
            };
            io.out.extend_from_slice(&data[start..]);
        } else {
            let n = o.val('n').unwrap_or("10");
            let ls = lines_of(data);
            let Ok(k) = n.trim_start_matches('+').parse::<usize>() else {
                io.error("tail", &format!("invalid number of lines: '{n}'"));
                return 1;
            };
            let start = if n.starts_with('+') {
                k.saturating_sub(1).min(ls.len())
            } else {
                ls.len().saturating_sub(k)
            };
            for l in &ls[start..] {
                io.line(l);
            }
        }
    }
    st
}

fn wc(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "wc", &argv[1..], "", "lwcmL");
    let (ins, st) = read_inputs(sh, io, "wc", &o.pos);
    let any = o.has('l') || o.has('w') || o.has('c') || o.has('m') || o.has('L');
    let (l, w, c, m, mx) = if any {
        (o.has('l'), o.has('w'), o.has('c'), o.has('m'), o.has('L'))
    } else {
        (true, true, true, false, false)
    };
    let mut rows: Vec<(Vec<usize>, String)> = Vec::new();
    let mut total = vec![0usize; 5];
    for (name, d) in &ins {
        let t = String::from_utf8_lossy(d);
        let vals = [
            d.iter().filter(|&&b| b == b'\n').count(),
            t.split_whitespace().count(),
            d.len(),
            t.chars().count(),
            t.split('\n').map(|x| x.chars().count()).max().unwrap_or(0),
        ];
        for i in 0..5 {
            if i == 4 {
                total[4] = total[4].max(vals[4]);
            } else {
                total[i] += vals[i];
            }
        }
        let sel: Vec<usize> = [(l, 0), (w, 1), (c, 2), (m, 3), (mx, 4)]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, i)| vals[*i])
            .collect();
        rows.push((
            sel,
            if name == "-" && o.pos.is_empty() {
                String::new()
            } else {
                name.clone()
            },
        ));
    }
    if ins.len() > 1 {
        let sel: Vec<usize> = [(l, 0), (w, 1), (c, 2), (m, 3), (mx, 4)]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, i)| total[*i])
            .collect();
        rows.push((sel, "total".into()));
    }
    let width = if rows.len() == 1 && rows[0].0.len() == 1 {
        0
    } else {
        rows.iter()
            .flat_map(|r| r.0.iter())
            .map(|v| v.to_string().len())
            .max()
            .unwrap_or(1)
            .max(if ins.len() > 1 || rows.iter().any(|r| r.0.len() > 1) {
                1
            } else {
                0
            })
    };
    for (vals, name) in rows {
        let cols: Vec<String> = vals.iter().map(|v| format!("{v:>width$}")).collect();
        let mut line = cols.join(" ");
        if !name.is_empty() {
            line.push(' ');
            line.push_str(&name);
        }
        io.line(&line);
    }
    st
}

fn nl(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "nl", &argv[1..], "b", "");
    let all = o.val('b') == Some("a");
    let (ins, st) = read_inputs(sh, io, "nl", &o.pos);
    let mut n = 1;
    for (_, d) in ins {
        for l in lines_of(&d) {
            if all || !l.is_empty() {
                io.line(&format!("{n:>6}\t{l}"));
                n += 1;
            } else {
                io.line("");
            }
        }
    }
    st
}

fn rev(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let (ins, st) = read_inputs(sh, io, "rev", &argv[1..]);
    for (_, d) in ins {
        for l in lines_of(&d) {
            io.line(&l.chars().rev().collect::<String>());
        }
    }
    st
}

fn tac(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let (ins, st) = read_inputs(sh, io, "tac", &argv[1..]);
    for (_, d) in ins {
        for l in lines_of(&d).iter().rev() {
            io.line(l);
        }
    }
    st
}

// ------------------------------------------------------------------ sort / uniq / cut / tr / tee

fn leading_number(s: &str) -> f64 {
    let t = s.trim_start();
    let mut end = 0;
    let b = t.as_bytes();
    if end < b.len() && (b[end] == b'-' || b[end] == b'+') {
        end += 1;
    }
    let ds = end;
    while end < b.len() && b[end].is_ascii_digit() {
        end += 1;
    }
    if end < b.len() && b[end] == b'.' {
        end += 1;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
    }
    if end == ds {
        return 0.0;
    }
    t[..end].parse().unwrap_or(0.0)
}

fn sort(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "sort", &argv[1..], "ktoT", "rnufbcsh");
    let (ins, st) = read_inputs(sh, io, "sort", &o.pos);
    let mut lines: Vec<String> = ins.iter().flat_map(|(_, d)| lines_of(d)).collect();
    let sep: Option<char> = o.val('t').and_then(|t| t.chars().next());
    let key_spec = match o.val('k') {
        None => None,
        Some(spec) => {
            let k = spec.trim_end_matches(|c: char| c.is_ascii_alphabetic());
            let field = |s: &str| match s.split('.').next().unwrap_or("").parse::<usize>() {
                Ok(0) => Err("field number is zero: invalid field specification".to_string()),
                Ok(n) => Ok(n),
                Err(_) => Err(format!("invalid number at field start: '{spec}'")),
            };
            let parsed = match k.split_once(',') {
                Some((a, b)) => field(a).and_then(|a| Ok((a, Some(field(b)?)))),
                None => field(k).map(|a| (a, None)),
            };
            match parsed {
                Ok(v) => Some(v),
                Err(e) => {
                    io.error("sort", &e);
                    return 2;
                }
            }
        }
    };
    let key = |l: &str| -> String {
        match key_spec {
            None => l.to_string(),
            Some((a, b)) => {
                let fields: Vec<&str> = match sep {
                    Some(c) => l.split(c).collect(),
                    None => l.split_whitespace().collect(),
                };
                let end = b.unwrap_or(a).min(fields.len());
                if a == 0 || a > fields.len() {
                    String::new()
                } else {
                    fields[a - 1..end]
                        .join(&sep.map(|c| c.to_string()).unwrap_or_else(|| " ".into()))
                }
            }
        }
    };
    let numeric = o.has('n') || o.has('h');
    let cmp = |a: &String, b: &String| -> core::cmp::Ordering {
        let (ka, kb) = (key(a), key(b));
        let (ka, kb) = if o.has('b') {
            (ka.trim_start().to_string(), kb.trim_start().to_string())
        } else {
            (ka, kb)
        };
        let r = if numeric {
            leading_number(&ka)
                .partial_cmp(&leading_number(&kb))
                .unwrap_or(core::cmp::Ordering::Equal)
        } else if o.has('f') {
            ka.to_lowercase().cmp(&kb.to_lowercase())
        } else {
            ka.cmp(&kb)
        };
        let r = if o.has('r') { r.reverse() } else { r };
        if r == core::cmp::Ordering::Equal && !o.has('s') && !o.has('u') {
            a.cmp(b)
        } else {
            r
        }
    };
    if o.has('c') {
        for w in lines.windows(2) {
            if cmp(&w[0], &w[1]) == core::cmp::Ordering::Greater {
                io.error("sort", &format!("-:2: disorder: {}", w[1]));
                return 1;
            }
        }
        return 0;
    }
    lines.sort_by(&cmp);
    if o.has('u') {
        lines.dedup_by(|b, a| cmp(a, b) == core::cmp::Ordering::Equal);
    }
    let mut text = String::new();
    for l in &lines {
        text.push_str(l);
        text.push('\n');
    }
    if let Some(f) = o.val('o') {
        if let Err(e) = sh.write_target(f, text.as_bytes(), false) {
            io.error("sort", &format!("open failed: {f}: {}", e.msg()));
            return 2;
        }
    } else {
        io.put(&text);
    }
    st
}

fn uniq(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "uniq", &argv[1..], "", "cduif");
    let (ins, st) = read_inputs(
        sh,
        io,
        "uniq",
        &o.pos.iter().take(1).cloned().collect::<Vec<_>>(),
    );
    let mut groups: Vec<(String, usize)> = Vec::new();
    for (_, d) in ins {
        for l in lines_of(&d) {
            let same = groups.last().is_some_and(|(p, _)| {
                if o.has('i') {
                    p.to_lowercase() == l.to_lowercase()
                } else {
                    *p == l
                }
            });
            if same {
                if let Some(g) = groups.last_mut() {
                    g.1 += 1;
                }
            } else {
                groups.push((l, 1));
            }
        }
    }
    for (l, n) in groups {
        if (o.has('d') && n < 2) || (o.has('u') && n > 1) {
            continue;
        }
        if o.has('c') {
            io.line(&format!("{n:>7} {l}"));
        } else {
            io.line(&l);
        }
    }
    st
}

fn parse_list(spec: &str) -> Result<Vec<(usize, usize)>, String> {
    let bad = || format!("invalid byte, character or field list: '{spec}'");
    let num = |s: &str| match s.parse::<usize>() {
        Ok(0) => Err("fields and positions are numbered from 1".to_string()),
        Ok(n) => Ok(n),
        Err(_) => Err(bad()),
    };
    spec.split(',')
        .map(|p| {
            let (a, b) = p.split_once('-').unwrap_or((p, p));
            if p.is_empty() || (a.is_empty() && b.is_empty()) {
                return Err(bad());
            }
            let a = if a.is_empty() { 1 } else { num(a)? };
            let b = if b.is_empty() { usize::MAX } else { num(b)? };
            if a > b {
                return Err("invalid decreasing range".to_string());
            }
            Ok((a, b))
        })
        .collect()
}

fn cut(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "cut", &argv[1..], "dfcb", "s");
    let spec = o.val('f').or(o.val('c')).or(o.val('b'));
    let Some(spec) = spec else {
        io.error(
            "cut",
            "you must specify a list of bytes, characters, or fields",
        );
        return 1;
    };
    let ranges = match parse_list(spec) {
        Ok(r) => r,
        Err(e) => {
            io.error("cut", &e);
            return 1;
        }
    };
    let pick = |i: usize| ranges.iter().any(|&(a, b)| i >= a && i <= b);
    let (ins, st) = read_inputs(sh, io, "cut", &o.pos);
    let delim = o.val('d').and_then(|d| d.chars().next()).unwrap_or('\t');
    for (_, d) in ins {
        for l in lines_of(&d) {
            if o.val('f').is_some() {
                if !l.contains(delim) {
                    if !o.has('s') {
                        io.line(&l);
                    }
                    continue;
                }
                let sel: Vec<&str> = l
                    .split(delim)
                    .enumerate()
                    .filter(|(i, _)| pick(i + 1))
                    .map(|(_, f)| f)
                    .collect();
                io.line(&sel.join(&delim.to_string()));
            } else {
                io.line(
                    &l.chars()
                        .enumerate()
                        .filter(|(i, _)| pick(i + 1))
                        .map(|(_, c)| c)
                        .collect::<String>(),
                );
            }
        }
    }
    st
}

fn expand_set(s: &str) -> Vec<char> {
    let cs: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '[' && cs.get(i + 1) == Some(&':') {
            let rest: String = cs[i + 2..].iter().collect();
            if let Some(end) = rest.find(":]") {
                let set: Vec<char> = match &rest[..end] {
                    "upper" => ('A'..='Z').collect(),
                    "lower" => ('a'..='z').collect(),
                    "digit" => ('0'..='9').collect(),
                    "alpha" => ('a'..='z').chain('A'..='Z').collect(),
                    "alnum" => ('a'..='z').chain('A'..='Z').chain('0'..='9').collect(),
                    "space" => vec![' ', '\t', '\n', '\r', '\x0b', '\x0c'],
                    "punct" => "!\"#$%&'()*+,-./:;<=>?@[\\]^_{|}~".chars().collect(),
                    _ => vec![],
                };
                out.extend(set);
                i += 2 + end + 2;
                continue;
            }
        }
        let c = if cs[i] == '\\' && i + 1 < cs.len() {
            i += 1;
            match cs[i] {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '\\' => '\\',
                o => o,
            }
        } else {
            cs[i]
        };
        if cs.get(i + 1) == Some(&'-') && i + 2 < cs.len() {
            let hi = cs[i + 2];
            let mut x = c;
            while x <= hi {
                out.push(x);
                match char::from_u32(x as u32 + 1) {
                    Some(n) => x = n,
                    None => break,
                }
            }
            i += 3;
        } else {
            out.push(c);
            i += 1;
        }
    }
    out
}

fn tr(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "tr", &argv[1..], "", "dsc");
    if o.pos.is_empty() {
        io.error("tr", "missing operand");
        return 1;
    }
    let mut set1 = expand_set(&o.pos[0]);
    if o.has('c') {
        let neg: Vec<char> = (0u8..=127)
            .map(|b| b as char)
            .filter(|c| !set1.contains(c))
            .collect();
        set1 = neg;
    }
    let set2 = o.pos.get(1).map(|s| expand_set(s)).unwrap_or_default();
    if !o.has('d') && !o.has('s') && set2.is_empty() {
        io.error("tr", "missing operand after the first set");
        return 1;
    }
    let text = String::from_utf8_lossy(&core::mem::take(&mut io.stdin)).to_string();
    let mut out = String::new();
    let mut last: Option<char> = None;
    for c in text.chars() {
        let idx = set1.iter().position(|&x| x == c);
        let mapped = match idx {
            Some(i) if o.has('d') => {
                let _ = i;
                continue;
            }
            Some(i) if !set2.is_empty() => Some(*set2.get(i).unwrap_or(&set2[set2.len() - 1])),
            Some(_) => Some(c),
            None => None,
        };
        let r = mapped.unwrap_or(c);
        if o.has('s') && mapped.is_some() && last == Some(r) {
            continue;
        }
        last = if mapped.is_some() { Some(r) } else { None };
        out.push(r);
    }
    io.put(&out);
    0
}

fn tee(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "tee", &argv[1..], "", "ai");
    let data = core::mem::take(&mut io.stdin);
    let mut st = 0;
    for f in &o.pos {
        if let Err(e) = sh.write_target(f, &data, o.has('a')) {
            io.error("tee", &format!("{f}: {}", e.msg()));
            st = 1;
        }
    }
    io.out.extend(data);
    st
}

// ------------------------------------------------------------------ grep

fn escape_re(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if ".[]()*+?{}|^$\\".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn grep(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let name = argv[0].as_str();
    let o = opts!(io, "grep", &argv[1..], "emABC", "ivnclLHhrRwxFEoqsy");
    let mut pats: Vec<String> = o.vals_of('e').iter().map(|s| s.to_string()).collect();
    let mut pos = o.pos.clone();
    if pats.is_empty() {
        if pos.is_empty() {
            io.error("grep", "no pattern given");
            return 2;
        }
        pats.push(pos.remove(0));
    }
    let fixed = o.has('F') || name == "fgrep";
    let icase = o.has('i') || o.has('y');
    let mut regs = Vec::new();
    for p in pats.iter().flat_map(|p| p.split('\n')) {
        let src = if fixed { escape_re(p) } else { p.to_string() };
        let src = if o.has('x') {
            format!("^({src})$")
        } else {
            src
        };
        match Regex::new(&src, icase) {
            Ok(r) => regs.push(r),
            Err(e) => {
                io.error("grep", &format!("invalid regex '{p}': {e}"));
                return 2;
            }
        }
    }
    let find = |chars: &[char], from: usize| -> Option<(usize, usize)> {
        let mut best: Option<(usize, usize)> = None;
        for r in &regs {
            let mut start = from;
            while let Some((s, e)) = r.find_at(chars, start) {
                let ok = !o.has('w')
                    || ((s == 0 || !is_word(chars[s - 1]))
                        && (e >= chars.len() || !is_word(chars[e]))
                        && e > s);
                if ok {
                    if best.is_none_or(|b| s < b.0) {
                        best = Some((s, e));
                    }
                    break;
                }
                start = s + 1;
                if start > chars.len() {
                    break;
                }
            }
        }
        best
    };
    let after = numopt!(io, argv, o, 'A', numopt!(io, argv, o, 'C', 0));
    let before = numopt!(io, argv, o, 'B', numopt!(io, argv, o, 'C', 0));
    let maxc = match o.val('m') {
        None => None,
        Some(m) => match m.parse::<usize>() {
            Ok(n) => Some(n),
            Err(_) => {
                io.error(&argv[0], &format!("invalid max count: '{m}'"));
                return 2;
            }
        },
    };
    // gather inputs (recursive directory walk with -r)
    let recursive = o.has('r') || o.has('R');
    let mut files: Vec<String> = pos.clone();
    if recursive {
        if files.is_empty() {
            files.push(".".into());
        }
        let mut exp = Vec::new();
        for f in &files {
            walk_files(sh, f, &mut exp);
        }
        files = exp;
    }
    let (ins, mut st) = read_inputs(sh, io, "grep", &files);
    if st != 0 && o.has('s') {
        st = 0;
    }
    let with_name = (ins.len() > 1 || recursive) && !o.has('h') || o.has('H');
    let mut any = false;
    for (fname, data) in &ins {
        let ls = lines_of(data);
        let mut count = 0usize;
        let mut last_printed: Option<usize> = None;
        let mut matched_lines: Vec<bool> = vec![false; ls.len()];
        for (i, l) in ls.iter().enumerate() {
            let chars: Vec<char> = l.chars().collect();
            matched_lines[i] = find(&chars, 0).is_some() != o.has('v');
        }
        let mut printed_any_group = false;
        for (i, l) in ls.iter().enumerate() {
            if !matched_lines[i] {
                continue;
            }
            if maxc.is_some_and(|m| count >= m) {
                break;
            }
            count += 1;
            any = true;
            if o.has('q') {
                return 0;
            }
            if o.has('l') || o.has('L') || o.has('c') {
                continue;
            }
            let lo = i.saturating_sub(before);
            let from = last_printed.map(|p| p + 1).unwrap_or(0).max(lo);
            if (before > 0 || after > 0)
                && printed_any_group
                && from > last_printed.map(|p| p + 1).unwrap_or(0)
            {
                io.line("--");
            }
            for j in from..i {
                emit(io, &o, fname, with_name, j, &ls[j], '-');
            }
            if o.has('o') && !o.has('v') {
                let chars: Vec<char> = l.chars().collect();
                let mut pos = 0;
                while let Some((s, e)) = find(&chars, pos) {
                    if e == s {
                        pos = s + 1;
                        if pos > chars.len() {
                            break;
                        }
                        continue;
                    }
                    let m: String = chars[s..e].iter().collect();
                    emit(io, &o, fname, with_name, i, &m, ':');
                    pos = e;
                }
            } else {
                emit(io, &o, fname, with_name, i, l, ':');
            }
            last_printed = Some(i);
            printed_any_group = true;
            for j in i + 1..(i + 1 + after).min(ls.len()) {
                if matched_lines[j] {
                    break;
                }
                emit(io, &o, fname, with_name, j, &ls[j], '-');
                last_printed = Some(j);
            }
        }
        if o.has('c') {
            if with_name {
                io.line(&format!("{fname}:{count}"));
            } else {
                io.line(&count.to_string());
            }
        }
        if o.has('l') && count > 0 {
            io.line(fname);
        }
        if o.has('L') && count == 0 {
            io.line(fname);
        }
    }
    if st != 0 {
        2
    } else if any {
        0
    } else {
        1
    }
}

fn emit(io: &mut Io, o: &Opts, fname: &str, with_name: bool, idx: usize, line: &str, sep: char) {
    let mut s = String::new();
    if with_name {
        s.push_str(fname);
        s.push(sep);
    }
    if o.has('n') {
        s.push_str(&(idx + 1).to_string());
        s.push(sep);
    }
    s.push_str(line);
    io.line(&s);
}

fn walk_files(sh: &Shell, path: &str, out: &mut Vec<String>) {
    match sh.vfs.stat(&sh.cwd, path, true) {
        Ok(s) if s.kind == 'd' => {
            if let Ok(ino) = sh.vfs.resolve(&sh.cwd, path, true)
                && let Ok(es) = sh.vfs.readdir(ino)
            {
                for (n, _) in es {
                    walk_files(sh, &format!("{}/{n}", path.trim_end_matches('/')), out);
                }
            }
        }
        _ => out.push(path.to_string()),
    }
}

// ------------------------------------------------------------------ sed

#[derive(Clone)]
enum Addr {
    None,
    Line(usize),
    Last,
    Re(usize),
    Range(usize, usize),
}

struct SedCmd {
    addr: Addr,
    cmd: char,
    re: Option<usize>,
    rep: String,
    global: bool,
    print: bool,
}

fn sed(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "sed", &argv[1..], "e", "nis");
    let mut scripts: Vec<String> = o.vals_of('e').iter().map(|s| s.to_string()).collect();
    let mut pos = o.pos.clone();
    if scripts.is_empty() {
        if pos.is_empty() {
            io.error("sed", "no script given");
            return 1;
        }
        scripts.push(pos.remove(0));
    }
    let mut regs: Vec<Regex> = Vec::new();
    let mut cmds: Vec<SedCmd> = Vec::new();
    for script in &scripts {
        for part in script.split([';', '\n']) {
            let p = part.trim();
            if p.is_empty() {
                continue;
            }
            let cs: Vec<char> = p.chars().collect();
            let mut i = 0;
            let mut addr = Addr::None;
            if cs[0] == '/' {
                let end = cs[1..].iter().position(|&c| c == '/').map(|x| x + 1);
                let Some(end) = end else {
                    io.error("sed", "unterminated address regex");
                    return 1;
                };
                let pat: String = cs[1..end].iter().collect();
                match Regex::new(&pat, false) {
                    Ok(r) => {
                        regs.push(r);
                        addr = Addr::Re(regs.len() - 1);
                    }
                    Err(e) => {
                        io.error("sed", &e);
                        return 1;
                    }
                }
                i = end + 1;
            } else if cs[0].is_ascii_digit() || cs[0] == '$' {
                let st = i;
                while i < cs.len() && (cs[i].is_ascii_digit() || cs[i] == '$' || cs[i] == ',') {
                    i += 1;
                }
                let t: String = cs[st..i].iter().collect();
                let line_no = |s: &str| -> Result<usize, String> {
                    match s.parse::<usize>() {
                        Ok(0) => Err("invalid usage of line address 0".into()),
                        Ok(n) => Ok(n),
                        Err(_) => Err(format!("invalid line address '{s}' in '{t}'")),
                    }
                };
                let parsed = match t.split_once(',') {
                    Some((a, b)) => line_no(a).and_then(|a| {
                        let b = if b == "$" { Ok(usize::MAX) } else { line_no(b) }?;
                        Ok(Addr::Range(a, b))
                    }),
                    None if t == "$" => Ok(Addr::Last),
                    None => line_no(&t).map(Addr::Line),
                };
                match parsed {
                    Ok(a) => addr = a,
                    Err(e) => {
                        io.error("sed", &e);
                        return 1;
                    }
                }
            }
            let Some(&c) = cs.get(i) else {
                io.error("sed", "missing command");
                return 1;
            };
            match c {
                's' => {
                    let d = *cs.get(i + 1).unwrap_or(&'/');
                    let rest: Vec<char> = cs[i + 2..].to_vec();
                    let mut parts: Vec<String> = vec![String::new()];
                    let mut k = 0;
                    while k < rest.len() {
                        if rest[k] == '\\' && k + 1 < rest.len() {
                            if rest[k + 1] == d {
                                parts.last_mut().map(|s| s.push(d));
                            } else {
                                parts.last_mut().map(|s| {
                                    s.push('\\');
                                    s.push(rest[k + 1])
                                });
                            }
                            k += 2;
                            continue;
                        }
                        if rest[k] == d && parts.len() < 3 {
                            parts.push(String::new());
                        } else {
                            parts.last_mut().map(|s| s.push(rest[k]));
                        }
                        k += 1;
                    }
                    if parts.len() < 3 {
                        io.error("sed", "unterminated 's' command");
                        return 1;
                    }
                    let flags = &parts[2];
                    match Regex::new(&parts[0], flags.contains('i')) {
                        Ok(r) => regs.push(r),
                        Err(e) => {
                            io.error("sed", &e);
                            return 1;
                        }
                    }
                    cmds.push(SedCmd {
                        addr,
                        cmd: 's',
                        re: Some(regs.len() - 1),
                        rep: parts[1].clone(),
                        global: flags.contains('g'),
                        print: flags.contains('p'),
                    });
                }
                'd' | 'p' | 'q' | '=' => cmds.push(SedCmd {
                    addr,
                    cmd: c,
                    re: None,
                    rep: String::new(),
                    global: false,
                    print: false,
                }),
                _ => {
                    io.error("sed", &format!("unknown command: '{c}'"));
                    return 1;
                }
            }
        }
    }
    let (ins, st) = read_inputs(sh, io, "sed", &pos);
    let mut result: Vec<(String, String)> = Vec::new(); // (file name, output)
    for (fname, data) in &ins {
        let ls = lines_of(data);
        let n = ls.len();
        let mut out = String::new();
        'lines: for (idx, line) in ls.iter().enumerate() {
            let ln = idx + 1;
            let mut cur = line.clone();
            let mut autoprint = !o.has('n');
            for c in &cmds {
                let hit = match &c.addr {
                    Addr::None => true,
                    Addr::Line(x) => ln == *x,
                    Addr::Last => ln == n,
                    Addr::Re(r) => regs[*r].is_match(&cur),
                    Addr::Range(a, b) => ln >= *a && ln <= *b,
                };
                if !hit {
                    continue;
                }
                match c.cmd {
                    'd' => continue 'lines,
                    'p' => {
                        out.push_str(&cur);
                        out.push('\n');
                    }
                    '=' => {
                        out.push_str(&ln.to_string());
                        out.push('\n');
                    }
                    'q' => {
                        if autoprint {
                            out.push_str(&cur);
                            out.push('\n');
                        }
                        break 'lines;
                    }
                    _ => {
                        let r = &regs[c.re.unwrap_or(0)];
                        let chars: Vec<char> = cur.chars().collect();
                        let mut res = String::new();
                        let mut pos = 0;
                        let mut changed = false;
                        while let Some((s, e)) = r.find_at(&chars, pos) {
                            res.extend(&chars[pos..s]);
                            let m: String = chars[s..e].iter().collect();
                            res.push_str(
                                &c.rep
                                    .replace("\\&", "\u{1}")
                                    .replace('&', &m)
                                    .replace('\u{1}', "&"),
                            );
                            changed = true;
                            if e == s {
                                if s < chars.len() {
                                    res.push(chars[s]);
                                }
                                pos = s + 1;
                            } else {
                                pos = e;
                            }
                            if !c.global || pos > chars.len() {
                                break;
                            }
                        }
                        if changed {
                            if pos <= chars.len() {
                                res.extend(&chars[pos.min(chars.len())..]);
                            }
                            cur = res;
                            if c.print {
                                out.push_str(&cur);
                                out.push('\n');
                            }
                        }
                    }
                }
            }
            if autoprint {
                out.push_str(&cur);
                out.push('\n');
            }
            autoprint = false;
            let _ = autoprint;
        }
        result.push((fname.clone(), out));
    }
    for (fname, out) in result {
        if o.has('i') && fname != "-" {
            if let Err(e) = sh.write_target(&fname, out.as_bytes(), false) {
                io.error("sed", &format!("{fname}: {}", e.msg()));
                return 1;
            }
        } else {
            io.put(&out);
        }
    }
    st
}

// ------------------------------------------------------------------ awk (print-only subset)

fn awk(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "awk", &argv[1..], "F", "");
    let mut pos = o.pos.clone();
    if pos.is_empty() {
        io.error("awk", "no program given");
        return 1;
    }
    let prog = pos.remove(0);
    let fs = o.val('F').map(String::from);
    // program := [pattern] '{' print-list '}' | 'END' '{' ... '}'
    let (pattern, body) = match prog.find('{') {
        Some(i) => (
            prog[..i].trim().to_string(),
            prog[i + 1..]
                .trim_end()
                .trim_end_matches('}')
                .trim()
                .to_string(),
        ),
        None => (prog.trim().to_string(), "print".to_string()),
    };
    let (is_end, is_begin) = (pattern == "END", pattern == "BEGIN");
    let items: Vec<String> = if let Some(rest) = body.strip_prefix("print") {
        split_print_items(rest.trim())
    } else {
        vec![]
    };
    let re = if pattern.starts_with('/') && pattern.ends_with('/') && pattern.len() > 1 {
        match Regex::new(&pattern[1..pattern.len() - 1], false) {
            Ok(r) => Some(r),
            Err(e) => {
                io.error("awk", &format!("invalid regex in pattern '{pattern}': {e}"));
                return 1;
            }
        }
    } else {
        None
    };
    // Numeric record-number patterns: (operator, operand). Anything else is rejected
    // instead of silently matching every line.
    let mut nr_pat: Option<(char, usize)> = None;
    if re.is_none() && !pattern.is_empty() && !is_begin && !is_end {
        let (op, num) = if let Some(n) = pattern.strip_prefix("NR==") {
            ('=', n)
        } else if let Some(n) = pattern.strip_prefix("NR>") {
            ('>', n)
        } else if let Some(n) = pattern.strip_prefix("NR<") {
            ('<', n)
        } else {
            io.error("awk", &format!("unsupported pattern '{pattern}'"));
            return 1;
        };
        match num.trim().parse::<usize>() {
            Ok(n) => nr_pat = Some((op, n)),
            Err(_) => {
                io.error(
                    "awk",
                    &format!("invalid number '{}' in pattern '{pattern}'", num.trim()),
                );
                return 1;
            }
        }
    }
    for it in &items {
        let it = it.trim();
        if let Some(n) = it.strip_prefix('$')
            && n != "NF"
            && (n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()))
        {
            io.error("awk", &format!("unsupported field expression '{it}'"));
            return 1;
        }
    }
    let (ins, st) = read_inputs(sh, io, "awk", &pos);
    let mut nr = 0usize;
    let mut last_fields: Vec<String> = Vec::new();
    let mut last_line = String::new();
    let render = |items: &[String], line: &str, fields: &[String], nr: usize| -> String {
        if items.is_empty() {
            return line.to_string();
        }
        let mut parts: Vec<String> = Vec::new();
        for it in items {
            let it = it.trim();
            let v = if it == "$0" {
                line.to_string()
            } else if it == "NR" {
                nr.to_string()
            } else if it == "NF" {
                fields.len().to_string()
            } else if it == "$NF" {
                fields.last().cloned().unwrap_or_default()
            } else if let Some(n) = it.strip_prefix('$') {
                n.parse::<usize>()
                    .ok()
                    .and_then(|n| fields.get(n.wrapping_sub(1)))
                    .cloned()
                    .unwrap_or_default()
            } else if it.starts_with('"') && it.ends_with('"') && it.len() >= 2 {
                it[1..it.len() - 1]
                    .replace("\\t", "\t")
                    .replace("\\n", "\n")
            } else {
                it.to_string()
            };
            parts.push(v);
        }
        parts.join(" ")
    };
    if is_begin {
        io.line(&render(&items, "", &[], 0));
        return 0;
    }
    for (_, d) in ins {
        for l in lines_of(&d) {
            nr += 1;
            let fields: Vec<String> = match fs.as_deref() {
                Some(f) if !f.is_empty() && f != " " => l.split(f).map(|s| s.to_string()).collect(),
                _ => l.split_whitespace().map(|s| s.to_string()).collect(),
            };
            last_fields = fields.clone();
            last_line = l.clone();
            if is_end {
                continue;
            }
            let ok = if let Some(r) = &re {
                r.is_match(&l)
            } else {
                match nr_pat {
                    Some(('=', n)) => nr == n,
                    Some(('>', n)) => nr > n,
                    Some(('<', n)) => nr < n,
                    _ => true,
                }
            };
            if ok {
                io.line(&render(&items, &l, &fields, nr));
            }
        }
    }
    if is_end {
        io.line(&render(&items, &last_line, &last_fields, nr));
    }
    st
}

fn split_print_items(s: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_str = false;
    for c in s.chars() {
        match c {
            '"' => {
                in_str = !in_str;
                cur.push(c);
            }
            ',' if !in_str => items.push(core::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    if !cur.trim().is_empty() {
        items.push(cur);
    }
    items
        .into_iter()
        .map(|s| s.trim().trim_end_matches(';').to_string())
        .collect()
}

// ------------------------------------------------------------------ misc text tools

fn paste(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "paste", &argv[1..], "d", "s");
    let delim = o
        .val('d')
        .and_then(|d| d.chars().next())
        .unwrap_or('\t')
        .to_string();
    let (ins, st) = read_inputs(sh, io, "paste", &o.pos);
    let cols: Vec<Vec<String>> = ins.iter().map(|(_, d)| lines_of(d)).collect();
    if o.has('s') {
        for c in cols {
            io.line(&c.join(&delim));
        }
    } else {
        let n = cols.iter().map(|c| c.len()).max().unwrap_or(0);
        for i in 0..n {
            let row: Vec<&str> = cols
                .iter()
                .map(|c| c.get(i).map(String::as_str).unwrap_or(""))
                .collect();
            io.line(&row.join(&delim));
        }
    }
    st
}

fn fold(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "fold", &argv[1..], "w", "s");
    let w = numopt!(io, argv, o, 'w', 80).max(1);
    let (ins, st) = read_inputs(sh, io, "fold", &o.pos);
    for (_, d) in ins {
        for l in lines_of(&d) {
            let cs: Vec<char> = l.chars().collect();
            if cs.is_empty() {
                io.line("");
            }
            let mut i = 0;
            while i < cs.len() {
                let mut end = (i + w).min(cs.len());
                if o.has('s') && end < cs.len() {
                    if let Some(sp) = cs[i..end].iter().rposition(|c| *c == ' ') {
                        end = i + sp + 1;
                    }
                }
                io.line(&cs[i..end].iter().collect::<String>());
                i = end;
            }
        }
    }
    st
}

fn expand(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "expand", &argv[1..], "t", "");
    let ts = numopt!(io, argv, o, 't', 8).max(1);
    let (ins, st) = read_inputs(sh, io, "expand", &o.pos);
    for (_, d) in ins {
        for l in lines_of(&d) {
            let mut out = String::new();
            for c in l.chars() {
                if c == '\t' {
                    let n = ts - out.chars().count() % ts;
                    out.push_str(&" ".repeat(n));
                } else {
                    out.push(c);
                }
            }
            io.line(&out);
        }
    }
    st
}

fn seq(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "seq", &argv[1..], "s", "w");
    let nums: Vec<i64> = o.pos.iter().filter_map(|s| s.parse().ok()).collect();
    if nums.is_empty() || nums.len() != o.pos.len() {
        io.error("seq", "invalid or missing operand");
        return 1;
    }
    let (first, step, last) = match nums.len() {
        1 => (1, 1, nums[0]),
        2 => (nums[0], 1, nums[1]),
        _ => (nums[0], nums[1], nums[2]),
    };
    if step == 0 {
        io.error("seq", "invalid Zero increment value: '0'");
        return 1;
    }
    let sep = o
        .val('s')
        .unwrap_or("\n")
        .replace("\\n", "\n")
        .replace("\\t", "\t");
    let width = if o.has('w') {
        first.to_string().len().max(last.to_string().len())
    } else {
        0
    };
    let mut v = first;
    let mut count = 0;
    let mut out = String::new();
    while (step > 0 && v <= last) || (step < 0 && v >= last) {
        if count > 0 {
            out.push_str(&sep);
        }
        out.push_str(&format!("{v:0>width$}"));
        v += step;
        count += 1;
        if count > 1_000_000 {
            break;
        }
    }
    out.push('\n');
    io.put(&out);
    0
}

fn unescape(s: &str, allow_c: bool) -> (String, bool) {
    let cs: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] != '\\' || i + 1 >= cs.len() {
            out.push(cs[i]);
            i += 1;
            continue;
        }
        i += 1;
        match cs[i] {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'e' => out.push('\x1b'),
            'v' => out.push('\x0b'),
            'f' => out.push('\x0c'),
            '\\' => out.push('\\'),
            'c' if allow_c => return (out, true),
            'x' => {
                let h: String = cs[i + 1..]
                    .iter()
                    .take(2)
                    .take_while(|c| c.is_ascii_hexdigit())
                    .collect();
                if let Ok(v) = u8::from_str_radix(&h, 16) {
                    out.push(v as char);
                    i += h.len();
                } else {
                    out.push_str("\\x");
                }
            }
            '0'..='7' => {
                let d: String = cs[i..]
                    .iter()
                    .take(3)
                    .take_while(|c| ('0'..='7').contains(c))
                    .collect();
                if let Ok(v) = u8::from_str_radix(&d, 8) {
                    out.push(v as char);
                }
                i += d.len() - 1;
            }
            o => {
                out.push('\\');
                out.push(o);
            }
        }
        i += 1;
    }
    (out, false)
}

fn echo(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let (mut nl, mut esc) = (true, false);
    let mut i = 1;
    while i < argv.len() {
        let a = &argv[i];
        if a.len() > 1 && a.starts_with('-') && a[1..].chars().all(|c| matches!(c, 'n' | 'e' | 'E'))
        {
            for c in a[1..].chars() {
                match c {
                    'n' => nl = false,
                    'e' => esc = true,
                    _ => esc = false,
                }
            }
            i += 1;
        } else {
            break;
        }
    }
    let text = argv[i..].join(" ");
    let (text, stop) = if esc {
        unescape(&text, true)
    } else {
        (text, false)
    };
    io.put(&text);
    if nl && !stop {
        io.put("\n");
    }
    0
}

fn printf(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let Some(fmt) = argv.get(1) else {
        io.error("printf", "usage: printf FORMAT [ARGUMENT]...");
        return 1;
    };
    let args = &argv[2..];
    let mut pst = 0;
    let mut ai = 0;
    let (fmt_u, _) = unescape(fmt, false);
    let fc: Vec<char> = fmt_u.chars().collect();
    let mut out = String::new();
    loop {
        let start_ai = ai;
        let mut i = 0;
        while i < fc.len() {
            if fc[i] != '%' {
                out.push(fc[i]);
                i += 1;
                continue;
            }
            i += 1;
            if fc.get(i) == Some(&'%') {
                out.push('%');
                i += 1;
                continue;
            }
            let (mut left, mut zero, mut plus, mut space) = (false, false, false, false);
            while let Some(&c) = fc.get(i) {
                match c {
                    '-' => left = true,
                    '0' => zero = true,
                    '+' => plus = true,
                    ' ' => space = true,
                    _ => break,
                }
                i += 1;
            }
            let mut width = 0usize;
            while let Some(d) = fc.get(i).and_then(|c| c.to_digit(10)) {
                width = width * 10 + d as usize;
                i += 1;
            }
            let mut prec: Option<usize> = None;
            if fc.get(i) == Some(&'.') {
                i += 1;
                let mut p = 0;
                while let Some(d) = fc.get(i).and_then(|c| c.to_digit(10)) {
                    p = p * 10 + d as usize;
                    i += 1;
                }
                prec = Some(p);
            }
            let Some(&conv) = fc.get(i) else { break };
            i += 1;
            let arg = args.get(ai).map(String::as_str);
            ai += 1;
            // Numeric conversions: a non-numeric argument is reported and the conversion
            // prints 0 with a non-zero final status, like bash. A missing argument is 0.
            let mut iv: i64 = 0;
            let mut fv: f64 = 0.0;
            if let Some(a) = arg {
                if matches!(conv, 'd' | 'i' | 'u' | 'x' | 'X' | 'o') {
                    match parse_printf_int(a) {
                        Ok(v) => iv = v,
                        Err(e) => {
                            io.error("printf", &e);
                            pst = 1;
                        }
                    }
                } else if matches!(conv, 'f' | 'F') {
                    match parse_printf_float(a) {
                        Ok(v) => fv = v,
                        Err(e) => {
                            io.error("printf", &e);
                            pst = 1;
                        }
                    }
                }
            }
            let body = match conv {
                's' => {
                    let s = arg.unwrap_or("");
                    match prec {
                        Some(p) => s.chars().take(p).collect(),
                        None => s.to_string(),
                    }
                }
                'b' => unescape(arg.unwrap_or(""), true).0,
                'c' => arg
                    .and_then(|s| s.chars().next())
                    .map(|c| c.to_string())
                    .unwrap_or_default(),
                'd' | 'i' => {
                    let v = iv;
                    let s = v.unsigned_abs().to_string();
                    let sign = if v < 0 {
                        "-"
                    } else if plus {
                        "+"
                    } else if space {
                        " "
                    } else {
                        ""
                    };
                    if zero && !left && width > s.len() + sign.len() {
                        format!("{sign}{}{s}", "0".repeat(width - s.len() - sign.len()))
                    } else {
                        format!("{sign}{s}")
                    }
                }
                'u' => (iv as u64).to_string(),
                'x' => format!("{iv:x}"),
                'X' => format!("{iv:X}"),
                'o' => format!("{iv:o}"),
                'f' | 'F' => format!("{:.*}", prec.unwrap_or(6), fv),
                other => {
                    io.error(
                        "printf",
                        &format!("invalid conversion specification: '%{other}'"),
                    );
                    return 1;
                }
            };
            let len = body.chars().count();
            if len >= width {
                out.push_str(&body);
            } else if left {
                out.push_str(&body);
                out.push_str(&" ".repeat(width - len));
            } else if zero && matches!(conv, 'x' | 'X' | 'o' | 'u' | 'f') {
                out.push_str(&"0".repeat(width - len));
                out.push_str(&body);
            } else {
                out.push_str(&" ".repeat(width - len));
                out.push_str(&body);
            }
        }
        if ai >= args.len() || ai == start_ai {
            break;
        }
    }
    io.put(&out);
    pst
}

/// Parses a printf integer argument the way bash does: decimal, 0x hex, leading-0 octal,
/// optional sign, or a quote-prefixed character constant ('A gives 65).
fn parse_printf_int(s: &str) -> Result<i64, String> {
    let bad = || format!("{s}: invalid number");
    if s.is_empty() {
        return Ok(0);
    }
    if let Some(c) = s.strip_prefix(['\'', '"']) {
        return c.chars().next().map(|c| c as i64).ok_or_else(bad);
    }
    let (neg, body) = match s.as_bytes()[0] {
        b'-' => (true, &s[1..]),
        b'+' => (false, &s[1..]),
        _ => (false, s),
    };
    let (radix, digits) =
        if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
            (16, h)
        } else if body.len() > 1 && body.starts_with('0') {
            (8, &body[1..])
        } else {
            (10, body)
        };
    if digits.is_empty() || !digits.bytes().all(|b| (b as char).is_digit(radix)) {
        return Err(bad());
    }
    let range = || format!("{s}: Numerical result out of range");
    let mag = u64::from_str_radix(digits, radix).map_err(|_| range())?;
    if neg {
        0i64.checked_sub_unsigned(mag)
    } else {
        i64::try_from(mag).ok()
    }
    .ok_or_else(range)
}

fn parse_printf_float(s: &str) -> Result<f64, String> {
    if s.is_empty() {
        return Ok(0.0);
    }
    s.parse::<f64>().map_err(|_| format!("{s}: invalid number"))
}

fn yes(_sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let s = if argv.len() > 1 {
        argv[1..].join(" ")
    } else {
        "y".to_string()
    };
    for _ in 0..5000 {
        io.line(&s);
    }
    0
}

// ------------------------------------------------------------------ diff / cmp / comm

#[derive(Clone, Copy, PartialEq)]
enum Op {
    Keep,
    Del,
    Add,
}

fn edit_script(a: &[String], b: &[String]) -> Vec<(Op, usize, usize)> {
    // (op, index in a, index in b)
    let (n, m) = (a.len(), b.len());
    let mut t = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i][j] = if a[i] == b[j] {
                t[i + 1][j + 1] + 1
            } else {
                t[i + 1][j].max(t[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((Op::Keep, i, j));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            out.push((Op::Del, i, j));
            i += 1;
        } else {
            out.push((Op::Add, i, j));
            j += 1;
        }
    }
    while i < n {
        out.push((Op::Del, i, j));
        i += 1;
    }
    while j < m {
        out.push((Op::Add, i, j));
        j += 1;
    }
    out
}

fn diff(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "diff", &argv[1..], "U", "uqi");
    if o.pos.len() != 2 {
        io.error("diff", "missing operand");
        return 2;
    }
    let (ins, st) = read_inputs(sh, io, "diff", &o.pos);
    if st != 0 || ins.len() != 2 {
        return 2;
    }
    let (a, b) = (lines_of(&ins[0].1), lines_of(&ins[1].1));
    let script = edit_script(&a, &b);
    if script.iter().all(|s| s.0 == Op::Keep) {
        return 0;
    }
    if o.has('q') {
        io.line(&format!("Files {} and {} differ", o.pos[0], o.pos[1]));
        return 1;
    }
    if o.has('u') || o.val('U').is_some() {
        let ctx = numopt!(io, argv, o, 'U', 3);
        io.line(&format!("--- {}", o.pos[0]));
        io.line(&format!("+++ {}", o.pos[1]));
        let mut i = 0;
        while i < script.len() {
            if script[i].0 == Op::Keep {
                i += 1;
                continue;
            }
            let start = i.saturating_sub(ctx);
            let mut end = i;
            let mut last_change = i;
            while end < script.len() && end <= last_change + ctx * 2 {
                if script[end].0 != Op::Keep {
                    last_change = end;
                }
                end += 1;
            }
            let end = (last_change + ctx + 1).min(script.len());
            let hunk = &script[start..end];
            let (a0, b0) = (hunk[0].1, hunk[0].2);
            let acount = hunk.iter().filter(|x| x.0 != Op::Add).count();
            let bcount = hunk.iter().filter(|x| x.0 != Op::Del).count();
            io.line(&format!(
                "@@ -{},{} +{},{} @@",
                a0 + 1,
                acount,
                b0 + 1,
                bcount
            ));
            for (op, ia, ib) in hunk {
                match op {
                    Op::Keep => io.line(&format!(" {}", a[*ia])),
                    Op::Del => io.line(&format!("-{}", a[*ia])),
                    Op::Add => io.line(&format!("+{}", b[*ib])),
                }
            }
            i = end;
        }
        return 1;
    }
    // normal format
    let mut i = 0;
    while i < script.len() {
        if script[i].0 == Op::Keep {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < script.len() && script[j].0 != Op::Keep {
            j += 1;
        }
        let blk = &script[i..j];
        let dels: Vec<usize> = blk.iter().filter(|x| x.0 == Op::Del).map(|x| x.1).collect();
        let adds: Vec<usize> = blk.iter().filter(|x| x.0 == Op::Add).map(|x| x.2).collect();
        let rng = |v: &[usize]| {
            if v.len() <= 1 {
                format!("{}", v[0] + 1)
            } else {
                format!("{},{}", v[0] + 1, v[v.len() - 1] + 1)
            }
        };
        let (a_at, b_at) = (blk[0].1, blk[0].2);
        let kind = match (dels.is_empty(), adds.is_empty()) {
            (false, true) => {
                io.line(&format!("{}d{}", rng(&dels), b_at));
                'd'
            }
            (true, false) => {
                io.line(&format!("{}a{}", a_at, rng(&adds)));
                'a'
            }
            _ => {
                io.line(&format!("{}c{}", rng(&dels), rng(&adds)));
                'c'
            }
        };
        for d in &dels {
            io.line(&format!("< {}", a[*d]));
        }
        if kind == 'c' {
            io.line("---");
        }
        for ad in &adds {
            io.line(&format!("> {}", b[*ad]));
        }
        i = j;
    }
    1
}

fn cmp(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "cmp", &argv[1..], "", "sl");
    if o.pos.len() < 2 {
        io.error("cmp", "missing operand");
        return 2;
    }
    let (ins, st) = read_inputs(sh, io, "cmp", &o.pos[..2]);
    if st != 0 || ins.len() != 2 {
        return 2;
    }
    let (a, b) = (&ins[0].1, &ins[1].1);
    for i in 0..a.len().min(b.len()) {
        if a[i] != b[i] {
            if !o.has('s') {
                let line = a[..i].iter().filter(|&&c| c == b'\n').count() + 1;
                io.line(&format!(
                    "{} {} differ: byte {}, line {}",
                    o.pos[0],
                    o.pos[1],
                    i + 1,
                    line
                ));
            }
            return 1;
        }
    }
    if a.len() != b.len() {
        if !o.has('s') {
            io.line(&format!(
                "cmp: EOF on {}",
                if a.len() < b.len() {
                    &o.pos[0]
                } else {
                    &o.pos[1]
                }
            ));
        }
        return 1;
    }
    0
}

fn comm(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "comm", &argv[1..], "", "123");
    if o.pos.len() != 2 {
        io.error("comm", "missing operand");
        return 1;
    }
    let (ins, st) = read_inputs(sh, io, "comm", &o.pos);
    if ins.len() != 2 {
        return st.max(1);
    }
    let (a, b) = (lines_of(&ins[0].1), lines_of(&ins[1].1));
    let (mut i, mut j) = (0, 0);
    let col = |n: u8, l: &str, io: &mut Io| {
        if o.has((b'0' + n) as char) {
            return;
        }
        let tabs = (1..n).filter(|k| !o.has((b'0' + k) as char)).count();
        io.line(&format!("{}{l}", "\t".repeat(tabs)));
    };
    while i < a.len() || j < b.len() {
        if j >= b.len() || (i < a.len() && a[i] < b[j]) {
            col(1, &a[i], io);
            i += 1;
        } else if i >= a.len() || b[j] < a[i] {
            col(2, &b[j], io);
            j += 1;
        } else {
            col(3, &a[i], io);
            i += 1;
            j += 1;
        }
    }
    0
}

// ------------------------------------------------------------------ binary tools

fn xxd(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let canonical = argv[0] == "hexdump";
    let o = opts!(io, &argv[0], &argv[1..], "lc", "pCb");
    let limit = match o.val('l') {
        None => usize::MAX,
        Some(l) => match l.parse::<usize>() {
            Ok(v) => v,
            Err(_) => {
                io.error(&argv[0], &format!("invalid length: '{l}'"));
                return 2;
            }
        },
    };
    let (ins, st) = read_inputs(sh, io, &argv[0], &o.pos);
    for (_, d) in ins {
        if o.has('p') {
            let h = hex(&d);
            for chunk in h.as_bytes().chunks(60) {
                io.line(&String::from_utf8_lossy(chunk));
            }
            continue;
        }
        for (n, chunk) in d.chunks(16).enumerate() {
            if n * 16 >= limit {
                break;
            }
            let ascii: String = chunk
                .iter()
                .map(|&b| {
                    if (32..127).contains(&b) {
                        b as char
                    } else {
                        '.'
                    }
                })
                .collect();
            if canonical || o.has('C') {
                let mut hx = String::new();
                for (i, b) in chunk.iter().enumerate() {
                    hx.push_str(&format!("{b:02x} "));
                    if i == 7 {
                        hx.push(' ');
                    }
                }
                io.line(&format!("{:08x}  {:<49}|{ascii}|", n * 16, hx));
            } else {
                let mut hx = String::new();
                for (i, pair) in chunk.chunks(2).enumerate() {
                    if i > 0 {
                        hx.push(' ');
                    }
                    for b in pair {
                        hx.push_str(&format!("{b:02x}"));
                    }
                }
                io.line(&format!("{:08x}: {:<39} {ascii}", n * 16, hx));
            }
        }
        if canonical || o.has('C') {
            io.line(&format!("{:08x}", d.len()));
        }
    }
    st
}

fn base64(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "base64", &argv[1..], "w", "d");
    let (ins, st) = read_inputs(sh, io, "base64", &o.pos);
    let wrap = numopt!(io, argv, o, 'w', 76);
    for (_, d) in ins {
        if o.has('d') {
            match base64_decode(&String::from_utf8_lossy(&d)) {
                Some(b) => io.out.extend(b),
                None => {
                    io.error("base64", "invalid input");
                    return 1;
                }
            }
        } else {
            let e = base64_encode(&d);
            if wrap == 0 {
                io.line(&e);
            } else {
                for c in e.as_bytes().chunks(wrap) {
                    io.line(&String::from_utf8_lossy(c));
                }
            }
        }
    }
    st
}

fn sha256sum(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let (ins, st) = read_inputs(sh, io, "sha256sum", &argv[1..]);
    for (n, d) in ins {
        io.line(&format!("{}  {}", hex(&sha256(&d)), n));
    }
    st
}

fn strings(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "strings", &argv[1..], "n", "");
    let min = numopt!(io, argv, o, 'n', 4);
    let (ins, st) = read_inputs(sh, io, "strings", &o.pos);
    for (_, d) in ins {
        let mut cur = String::new();
        for &b in d.iter().chain(core::iter::once(&0u8)) {
            if (32..127).contains(&b) || b == b'\t' {
                cur.push(b as char);
            } else {
                if cur.len() >= min {
                    io.line(&cur);
                }
                cur.clear();
            }
        }
    }
    st
}

fn column(sh: &mut Shell, _h: &mut dyn Host, argv: &[String], io: &mut Io) -> i32 {
    let o = opts!(io, "column", &argv[1..], "s", "t");
    let (ins, st) = read_inputs(sh, io, "column", &o.pos);
    let sep = o.val('s').map(String::from);
    let mut rows: Vec<Vec<String>> = Vec::new();
    for (_, d) in ins {
        for l in lines_of(&d) {
            rows.push(match &sep {
                Some(s) => l.split(s.as_str()).map(|x| x.to_string()).collect(),
                None => l.split_whitespace().map(|x| x.to_string()).collect(),
            });
        }
    }
    if !o.has('t') {
        for r in rows {
            io.line(&r.join(" "));
        }
        return st;
    }
    let ncols = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..ncols)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(|s| s.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    for r in rows {
        let mut line = String::new();
        for (i, c) in r.iter().enumerate() {
            line.push_str(c);
            if i + 1 < r.len() {
                line.push_str(&" ".repeat(widths[i] - c.chars().count() + 2));
            }
        }
        io.line(&line);
    }
    st
}
