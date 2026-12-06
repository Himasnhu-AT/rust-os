//! Small backtracking regex engine (ERE-style): . * + ? {n,m} ^ $ [] () | \d \w \s.
use alloc::{boxed::Box, string::String, vec, vec::Vec};

#[derive(Debug, Clone)]
enum Node {
    Char(char),
    Any,
    Class(Vec<(char, char)>, bool),
    Start,
    End,
    Cat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat(Box<Node>, usize, usize),
}

pub struct Regex {
    node: Node,
    icase: bool,
}

struct Parser {
    s: Vec<char>,
    i: usize,
}

impl Parser {
    fn alt(&mut self) -> Result<Node, String> {
        let mut alts = vec![self.cat()?];
        while self.s.get(self.i) == Some(&'|') {
            self.i += 1;
            alts.push(self.cat()?);
        }
        Ok(if alts.len() == 1 {
            alts.pop().unwrap_or(Node::Cat(vec![]))
        } else {
            Node::Alt(alts)
        })
    }
    fn cat(&mut self) -> Result<Node, String> {
        let mut items = Vec::new();
        while let Some(&c) = self.s.get(self.i) {
            if c == '|' || c == ')' {
                break;
            }
            let atom = self.atom()?;
            items.push(self.postfix(atom)?);
        }
        Ok(Node::Cat(items))
    }
    fn postfix(&mut self, mut atom: Node) -> Result<Node, String> {
        loop {
            let (min, max) = match self.s.get(self.i) {
                Some('*') => (0, usize::MAX),
                Some('+') => (1, usize::MAX),
                Some('?') => (0, 1),
                Some('{') => {
                    let close = self.s[self.i..].iter().position(|&c| c == '}');
                    let Some(close) = close else { return Ok(atom) };
                    let body: String = self.s[self.i + 1..self.i + close].iter().collect();
                    let (a, b) = match body.split_once(',') {
                        Some((a, "")) => (a.parse().ok(), Some(usize::MAX)),
                        Some((a, b)) => (a.parse().ok(), b.parse().ok()),
                        None => (body.parse().ok(), body.parse().ok()),
                    };
                    let (Some(a), Some(b)) = (a, b) else {
                        return Ok(atom);
                    };
                    self.i += close;
                    (a, b)
                }
                _ => return Ok(atom),
            };
            self.i += 1;
            atom = Node::Repeat(Box::new(atom), min, max);
        }
    }
    fn atom(&mut self) -> Result<Node, String> {
        let c = self.s[self.i];
        self.i += 1;
        Ok(match c {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                let n = self.alt()?;
                if self.s.get(self.i) != Some(&')') {
                    return Err("unmatched (".into());
                }
                self.i += 1;
                n
            }
            '[' => self.class()?,
            '\\' => {
                let Some(&e) = self.s.get(self.i) else {
                    return Err("trailing backslash".into());
                };
                self.i += 1;
                match e {
                    'd' => Node::Class(vec![('0', '9')], false),
                    'D' => Node::Class(vec![('0', '9')], true),
                    'w' => Node::Class(vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], false),
                    'W' => Node::Class(vec![('a', 'z'), ('A', 'Z'), ('0', '9'), ('_', '_')], true),
                    's' => Node::Class(
                        vec![(' ', ' '), ('\t', '\t'), ('\n', '\n'), ('\r', '\r')],
                        false,
                    ),
                    'S' => Node::Class(
                        vec![(' ', ' '), ('\t', '\t'), ('\n', '\n'), ('\r', '\r')],
                        true,
                    ),
                    'n' => Node::Char('\n'),
                    't' => Node::Char('\t'),
                    o => Node::Char(o),
                }
            }
            '*' | '+' | '?' => return Err("nothing to repeat".into()),
            c => Node::Char(c),
        })
    }
    fn class(&mut self) -> Result<Node, String> {
        let mut neg = false;
        if self.s.get(self.i) == Some(&'^') {
            neg = true;
            self.i += 1;
        }
        let mut ranges = Vec::new();
        let mut first = true;
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return Err("unmatched [".into());
            };
            self.i += 1;
            if c == ']' && !first {
                break;
            }
            first = false;
            if c == '[' && self.s.get(self.i) == Some(&':') {
                let rest: String = self.s[self.i + 1..].iter().collect();
                if let Some(end) = rest.find(":]") {
                    let name = &rest[..end];
                    let r: &[(char, char)] = match name {
                        "alpha" => &[('a', 'z'), ('A', 'Z')],
                        "digit" => &[('0', '9')],
                        "alnum" => &[('a', 'z'), ('A', 'Z'), ('0', '9')],
                        "upper" => &[('A', 'Z')],
                        "lower" => &[('a', 'z')],
                        "space" => &[(' ', ' '), ('\t', '\r')],
                        "punct" => &[('!', '/'), (':', '@'), ('[', '\u{60}'), ('{', '~')],
                        "xdigit" => &[('0', '9'), ('a', 'f'), ('A', 'F')],
                        _ => return Err("bad character class".into()),
                    };
                    ranges.extend_from_slice(r);
                    self.i += 1 + end + 2;
                    continue;
                }
            }
            let c = if c == '\\' {
                let e = *self.s.get(self.i).ok_or("trailing backslash")?;
                self.i += 1;
                e
            } else {
                c
            };
            if self.s.get(self.i) == Some(&'-') && self.s.get(self.i + 1).is_some_and(|&n| n != ']')
            {
                let hi = self.s[self.i + 1];
                self.i += 2;
                ranges.push((c, hi));
            } else {
                ranges.push((c, c));
            }
        }
        Ok(Node::Class(ranges, neg))
    }
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

impl Regex {
    pub fn new(pat: &str, icase: bool) -> Result<Regex, String> {
        let pat: String = if icase {
            pat.chars().map(lower).collect()
        } else {
            pat.into()
        };
        let mut p = Parser {
            s: pat.chars().collect(),
            i: 0,
        };
        let node = p.alt()?;
        if p.i < p.s.len() {
            return Err("unmatched )".into());
        }
        Ok(Regex { node, icase })
    }

    /// Finds the leftmost match, returning (start, end) as char indices.
    pub fn find_at(&self, text: &[char], from: usize) -> Option<(usize, usize)> {
        let t: Vec<char>;
        let text = if self.icase {
            t = text.iter().map(|&c| lower(c)).collect();
            &t[..]
        } else {
            text
        };
        for start in from..=text.len() {
            let mut end = None;
            if m(&self.node, text, start, &mut |j| {
                end = Some(j);
                true
            }) {
                return end.map(|e| (start, e));
            }
        }
        None
    }

    pub fn is_match(&self, text: &str) -> bool {
        let chars: Vec<char> = text.chars().collect();
        self.find_at(&chars, 0).is_some()
    }
}

fn m(n: &Node, s: &[char], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
    match n {
        Node::Char(c) => i < s.len() && s[i] == *c && k(i + 1),
        Node::Any => i < s.len() && k(i + 1),
        Node::Class(r, neg) => {
            i < s.len() && (r.iter().any(|&(a, b)| a <= s[i] && s[i] <= b) != *neg) && k(i + 1)
        }
        Node::Start => i == 0 && k(i),
        Node::End => i == s.len() && k(i),
        Node::Cat(v) => cat(v, 0, s, i, k),
        Node::Alt(v) => {
            for b in v {
                if m(b, s, i, k) {
                    return true;
                }
            }
            false
        }
        Node::Repeat(b, min, max) => rep(b, *min, *max, 0, s, i, k),
    }
}

fn cat(v: &[Node], idx: usize, s: &[char], i: usize, k: &mut dyn FnMut(usize) -> bool) -> bool {
    if idx == v.len() {
        return k(i);
    }
    m(&v[idx], s, i, &mut |j| cat(v, idx + 1, s, j, k))
}

fn rep(
    b: &Node,
    min: usize,
    max: usize,
    count: usize,
    s: &[char],
    i: usize,
    k: &mut dyn FnMut(usize) -> bool,
) -> bool {
    if count < max
        && m(b, s, i, &mut |j| {
            if j == i && count >= min {
                false
            } else {
                rep(b, min, max, count + 1, s, j, k)
            }
        })
    {
        return true;
    }
    count >= min && k(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(p: &str, s: &str) -> bool {
        Regex::new(p, false).unwrap().is_match(s)
    }

    #[test]
    fn basics() {
        assert!(t("abc", "xxabcxx"));
        assert!(t("^abc$", "abc"));
        assert!(!t("^abc$", "abcd"));
        assert!(t("a.c", "abc"));
        assert!(t("ab*c", "ac"));
        assert!(t("ab+c", "abbbc"));
        assert!(!t("ab+c", "ac"));
        assert!(t("colou?r", "color"));
        assert!(t("(foo|bar)baz", "barbaz"));
        assert!(t("[0-9]{3}-[0-9]{4}", "call 555-1234 now"));
        assert!(t("\\d+\\.\\d+", "v1.25"));
        assert!(t("[[:alpha:]]+", "abc"));
        assert!(!t("[^a-z]", "abc"));
    }

    #[test]
    fn find_positions() {
        let r = Regex::new("b+", false).unwrap();
        let text: Vec<char> = "aabbbc".chars().collect();
        assert_eq!(r.find_at(&text, 0), Some((2, 5)));
        assert!(Regex::new("(", false).is_err());
        assert!(Regex::new("*a", false).is_err());
        assert!(Regex::new("HeLLo", true).unwrap().is_match("say hello"));
    }

    #[test]
    fn no_catastrophic_empty_loops() {
        assert!(t("(a*)*b", "aaab"));
        assert!(!t("(a*)*b", "aaac"));
    }
}
