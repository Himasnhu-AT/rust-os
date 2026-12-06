//! Option parsing shared by the commands (short bundles like -la, values like -n5 / -n 5, -NUM, --long).
use alloc::{string::String, vec::Vec};

/// Parses options for a command or returns from the command with an error / usage.
macro_rules! opts {
    ($io:expr, $name:expr, $args:expr, $valued:expr, $allowed:expr) => {
        match $crate::opts::Opts::parse($args, $valued, $allowed) {
            Ok(o) => {
                if o.has('?') {
                    $io.put(&alloc::format!(
                        "Usage: {} [OPTION]... [ARG]...\nSee 'help' for the list of commands.\n",
                        $name
                    ));
                    return 0;
                }
                o
            }
            Err(e) => {
                $io.error($name, &e);
                return 2;
            }
        }
    };
}

/// Numeric option with a default; an invalid number returns exit status 2 from the command.
macro_rules! numopt {
    ($io:expr, $argv:expr, $o:expr, $c:expr, $d:expr) => {
        match $o.count($c) {
            Ok(v) => v.unwrap_or($d),
            Err(e) => {
                $io.error(&$argv[0], &e);
                return 2;
            }
        }
    };
}

#[derive(Default, Debug)]
pub struct Opts {
    pub flags: Vec<char>,
    pub vals: Vec<(char, String)>,
    pub pos: Vec<String>,
}

const LONG: &[(&str, char)] = &[
    ("all", 'a'),
    ("almost-all", 'A'),
    ("recursive", 'r'),
    ("force", 'f'),
    ("human-readable", 'h'),
    ("parents", 'p'),
    ("verbose", 'v'),
    ("ignore-case", 'i'),
    ("line-number", 'n'),
    ("count", 'c'),
    ("reverse", 'r'),
    ("unique", 'u'),
    ("long", 'l'),
    ("summarize", 's'),
    ("symbolic", 's'),
    ("quiet", 'q'),
    ("silent", 'q'),
    ("invert-match", 'v'),
    ("no-newline", 'n'),
    ("decode", 'd'),
    ("help", '?'),
];

impl Opts {
    /// valued: option letters that take an argument; allowed: every accepted letter (valued included).
    pub fn parse(args: &[String], valued: &str, allowed: &str) -> Result<Opts, String> {
        let mut o = Opts::default();
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            i += 1;
            if a == "--" {
                o.pos.extend(args[i..].iter().cloned());
                break;
            }
            if let Some(long) = a.strip_prefix("--") {
                let (name, val) = match long.split_once('=') {
                    Some((n, v)) => (n, Some(v)),
                    None => (long, None),
                };
                if let Some(&(_, c)) = LONG.iter().find(|(n, _)| *n == name) {
                    if c == '?' || allowed.contains(c) {
                        o.flags.push(c);
                        if let Some(v) = val {
                            o.vals.push((c, v.into()));
                        }
                        continue;
                    }
                }
                return Err(alloc::format!("unrecognized option '{a}'"));
            }
            if a.len() > 1 && a.starts_with('-') {
                let body = &a[1..];
                if valued.contains('n') && body.chars().all(|c| c.is_ascii_digit()) {
                    o.vals.push(('n', body.into()));
                    continue;
                }
                let chars: Vec<char> = body.chars().collect();
                let mut j = 0;
                while j < chars.len() {
                    let c = chars[j];
                    j += 1;
                    if !allowed.contains(c) && !valued.contains(c) {
                        return Err(alloc::format!("invalid option -- '{c}'"));
                    }
                    if valued.contains(c) {
                        let rest: String = chars[j..].iter().collect();
                        if !rest.is_empty() {
                            o.vals.push((c, rest));
                        } else if i < args.len() {
                            o.vals.push((c, args[i].clone()));
                            i += 1;
                        } else {
                            return Err(alloc::format!("option requires an argument -- '{c}'"));
                        }
                        break;
                    }
                    o.flags.push(c);
                }
                continue;
            }
            o.pos.push(a.clone());
        }
        Ok(o)
    }

    /// Numeric value of option c: Ok(None) if absent, Err if present but not a non-negative integer.
    pub fn count(&self, c: char) -> Result<Option<usize>, String> {
        self.val(c)
            .map(|v| {
                v.trim_start_matches('+')
                    .parse::<usize>()
                    .map_err(|_| alloc::format!("invalid argument for -{c}: '{v}'"))
            })
            .transpose()
    }

    pub fn has(&self, c: char) -> bool {
        self.flags.contains(&c)
    }
    pub fn val(&self, c: char) -> Option<&str> {
        self.vals
            .iter()
            .rev()
            .find(|(k, _)| *k == c)
            .map(|(_, v)| v.as_str())
    }
    pub fn vals_of(&self, c: char) -> Vec<&str> {
        self.vals
            .iter()
            .filter(|(k, _)| *k == c)
            .map(|(_, v)| v.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn bundles_and_values() {
        let o = Opts::parse(&a(&["-la", "x", "-n5", "y"]), "n", "la").unwrap();
        assert!(o.has('l') && o.has('a'));
        assert_eq!(o.val('n'), Some("5"));
        assert_eq!(o.pos, ["x", "y"]);
        let o = Opts::parse(&a(&["-n", "7", "--", "-z"]), "n", "").unwrap();
        assert_eq!(o.val('n'), Some("7"));
        assert_eq!(o.pos, ["-z"]);
        let o = Opts::parse(&a(&["-20"]), "n", "").unwrap();
        assert_eq!(o.val('n'), Some("20"));
        assert!(Opts::parse(&a(&["-q"]), "", "l").is_err());
        let o = Opts::parse(&a(&["--all", "--recursive"]), "", "ar").unwrap();
        assert!(o.has('a') && o.has('r'));
    }
}
