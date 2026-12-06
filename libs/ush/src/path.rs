//! Absolute-path handling. The file service has no working directory, so the shell joins and
//! normalises every path itself and sends only absolute, normalised paths.
use crate::E;
use alloc::string::String;
use alloc::vec::Vec;
use fsproto::wire::{EINVAL, ENAMETOOLONG, MAX_PATH};

/// Joins `arg` onto `cwd` (unless absolute) and normalises: no `.`, `..` or empty components;
/// `..` at the root stays at the root. Errors: empty path or NUL (EINVAL), longer than the file
/// service accepts (ENAMETOOLONG; MAX_PATH bytes are allowed).
pub fn resolve(cwd: &str, arg: &str) -> Result<String, E> {
    if arg.is_empty() || arg.contains('\0') {
        return Err(EINVAL);
    }
    let mut parts: Vec<&str> = Vec::new();
    let base = if arg.starts_with('/') { "" } else { cwd };
    for src in [base, arg] {
        for c in src.split('/') {
            match c {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                c => parts.push(c),
            }
        }
    }
    let mut out = String::new();
    for p in &parts {
        out.push('/');
        out.push_str(p);
    }
    if out.is_empty() {
        out.push('/');
    }
    if out.len() > MAX_PATH {
        return Err(ENAMETOOLONG);
    }
    Ok(out)
}

/// Last component of a normalised path ("" for the root).
pub fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or("")
}

/// Appends a name to a normalised directory path.
pub fn join(dir: &str, name: &str) -> Result<String, E> {
    let mut s = String::from(dir);
    if !s.ends_with('/') {
        s.push('/');
    }
    s.push_str(name);
    if s.len() > MAX_PATH {
        return Err(ENAMETOOLONG);
    }
    Ok(s)
}

/// True if `ancestor` is `path` or one of its parent directories (both normalised).
pub fn is_ancestor_or_same(ancestor: &str, path: &str) -> bool {
    ancestor == "/"
        || path == ancestor
        || (path.starts_with(ancestor) && path.as_bytes().get(ancestor.len()) == Some(&b'/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises() {
        assert_eq!(resolve("/", "a").unwrap(), "/a");
        assert_eq!(resolve("/x/y", "../z/./w//").unwrap(), "/x/z/w");
        assert_eq!(resolve("/x", "/abs/../b").unwrap(), "/b");
        assert_eq!(resolve("/", "..").unwrap(), "/");
        assert_eq!(resolve("/a", "../../..").unwrap(), "/");
        assert_eq!(resolve("/a", ".").unwrap(), "/a");
        assert_eq!(resolve("/a", "//").unwrap(), "/");
    }

    #[test]
    fn rejects() {
        assert_eq!(resolve("/", ""), Err(EINVAL));
        assert_eq!(resolve("/", "a\0b"), Err(EINVAL));
    }

    #[test]
    fn length_limit() {
        let ok = alloc::format!("/{}", "a".repeat(MAX_PATH - 1));
        assert_eq!(resolve("/", &ok).unwrap().len(), MAX_PATH);
        let long = alloc::format!("/{}", "a".repeat(MAX_PATH));
        assert_eq!(resolve("/", &long), Err(ENAMETOOLONG));
        // a long name that normalises away is fine
        let dots = alloc::format!("/{}/..", "a".repeat(MAX_PATH + 5));
        assert_eq!(resolve("/", &dots).unwrap(), "/");
        assert_eq!(join(&ok[..MAX_PATH - 2], "xy"), Err(ENAMETOOLONG));
    }

    #[test]
    fn helpers() {
        assert_eq!(basename("/a/b"), "b");
        assert_eq!(basename("/"), "");
        assert_eq!(join("/", "x").unwrap(), "/x");
        assert_eq!(join("/a", "x").unwrap(), "/a/x");
        assert!(is_ancestor_or_same("/a", "/a"));
        assert!(is_ancestor_or_same("/a", "/a/b"));
        assert!(!is_ancestor_or_same("/a", "/ab"));
        assert!(is_ancestor_or_same("/", "/q"));
    }
}
