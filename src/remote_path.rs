//! A remote path, stored as a list of decoded segments.
//!
//! dufs paths are URL paths: anything that came off the wire is already
//! percent-decoded, and anything going back on the wire must be encoded
//! segment by segment. Keeping the decoded segments as the single source of
//! truth means no `encode`/`decode` calls scattered through the UI code, and
//! no chance of double-encoding a `%` that was part of a file name.

use std::fmt;

/// Absolute path on the server, starting at `/`.
///
/// Invariants: no empty segments, no `.` or `..` segments. Constructors
/// enforce this by dropping invalid segments rather than erroring, because a
/// listing can legitimately contain a name like `..` only if dufs allowed it,
/// and dropping is safer than propagating it into a request.
#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RemotePath {
    segments: Vec<String>,
}

impl RemotePath {
    /// The root of the share, `/`.
    pub fn root() -> Self {
        Self::default()
    }

    /// Parse a decoded absolute path such as `/media/movies`.
    pub fn parse(path: &str) -> Self {
        let mut out = Self::default();
        for seg in path.split('/') {
            out.push_segment(seg);
        }
        out
    }

    fn push_segment(&mut self, seg: &str) {
        if seg.is_empty() || seg == "." || seg == ".." {
            return;
        }
        // A decoded segment can still carry a slash if it came from a weird
        // source; treat it as a nested path so the invariant holds.
        if seg.contains('/') {
            for part in seg.split('/') {
                self.push_segment(part);
            }
            return;
        }
        self.segments.push(seg.to_owned());
    }

    /// The decoded segments. Used by tests and by callers that need to reason
    /// about path depth; the rest of the code goes through `Display`/URL forms.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    pub fn is_root(&self) -> bool {
        self.segments.is_empty()
    }

    /// Last segment, i.e. the display name. `None` at the root.
    pub fn name(&self) -> Option<&str> {
        self.segments.last().map(String::as_str)
    }

    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        let mut p = self.clone();
        p.segments.pop();
        Some(p)
    }

    pub fn join(&self, name: &str) -> Self {
        let mut p = self.clone();
        p.push_segment(name);
        p
    }

    /// Path to a sibling: replace the last segment.
    pub fn with_name(&self, name: &str) -> Self {
        let mut p = self.clone();
        p.segments.pop();
        p.push_segment(name);
        p
    }

    /// Encoded URL path, always with a trailing slash so dufs treats it as a
    /// directory. `/` at the root.
    pub fn to_url_path(&self) -> String {
        if self.segments.is_empty() {
            return "/".into();
        }
        let mut out = String::new();
        for seg in &self.segments {
            out.push('/');
            out.push_str(&percent_encode(seg));
        }
        out.push('/');
        out
    }

    /// Encoded URL path for a file, i.e. without the trailing slash.
    pub fn to_file_url_path(&self) -> String {
        let mut s = self.to_url_path();
        if s.len() > 1 {
            s.pop();
        }
        s
    }

    /// Ancestors from the root down to (but excluding) self.
    pub fn ancestors(&self) -> impl Iterator<Item = RemotePath> + '_ {
        (0..self.segments.len()).map(|n| RemotePath {
            segments: self.segments[..n].to_vec(),
        })
    }

    /// Build from a path relative to this directory, as returned by dufs
    /// search (`folder1/folder/hello.asp`).
    pub fn join_relative(&self, rel: &str) -> Self {
        let mut p = self.clone();
        for seg in rel.split('/') {
            p.push_segment(seg);
        }
        p
    }

    /// Breadcrumb segments starting from the root.
    pub fn breadcrumbs(&self) -> impl Iterator<Item = (RemotePath, &str)> + '_ {
        self.segments
            .iter()
            .enumerate()
            .map(|(i, seg)| {
                (
                    RemotePath {
                        segments: self.segments[..=i].to_vec(),
                    },
                    seg.as_str(),
                )
            })
    }
}

/// Percent-encode one path segment, leaving `/` out of it (it is a separator).
///
/// `url`'s path segment serialiser is the reference implementation for which
/// bytes need escaping; dufs hands out names decoded, so this must be exactly
/// reversible.
fn percent_encode(seg: &str) -> String {
    const KEEP: &[u8] = b"-._~!$&'()*+,;=:@";
    let mut out = String::with_capacity(seg.len());
    for &b in seg.as_bytes() {
        if b.is_ascii_alphanumeric() || KEEP.contains(&b) {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

impl fmt::Debug for RemotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RemotePath({})", self)
    }
}

impl fmt::Display for RemotePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.segments.is_empty() {
            return f.write_str("/");
        }
        for seg in &self.segments {
            write!(f, "/{seg}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_display_roundtrip() {
        let p = RemotePath::parse("/media/movies/");
        assert_eq!(p.to_string(), "/media/movies");
        assert_eq!(p.segments(), ["media", "movies"]);
        assert_eq!(p.name(), Some("movies"));
    }

    #[test]
    fn drops_dot_segments() {
        let p = RemotePath::parse("/a/./b/../c");
        assert_eq!(p.to_string(), "/a/b/c");
    }

    #[test]
    fn encodes_unicode_and_spaces() {
        let p = RemotePath::parse("/中文 空格/测试#1.txt");
        assert_eq!(
            p.to_url_path(),
            "/%E4%B8%AD%E6%96%87%20%E7%A9%BA%E6%A0%BC/%E6%B5%8B%E8%AF%95%231.txt/"
        );
        assert_eq!(
            p.to_file_url_path(),
            "/%E4%B8%AD%E6%96%87%20%E7%A9%BA%E6%A0%BC/%E6%B5%8B%E8%AF%95%231.txt"
        );
    }

    #[test]
    fn parents_and_breadcrumbs() {
        let p = RemotePath::parse("/a/b/c");
        assert_eq!(p.parent().unwrap().to_string(), "/a/b");
        let crumbs: Vec<_> = p.breadcrumbs().map(|(_, n)| n.to_owned()).collect();
        assert_eq!(crumbs, ["a", "b", "c"]);
        assert_eq!(RemotePath::root().parent(), None);
    }

    #[test]
    fn url_paths_end_in_slash_for_dirs() {
        assert_eq!(RemotePath::root().to_url_path(), "/");
        assert_eq!(RemotePath::parse("/a").to_url_path(), "/a/");
    }

    #[test]
    fn join_relative_from_search() {
        let base = RemotePath::parse("/media");
        assert_eq!(
            base.join_relative("folder/x.txt").to_string(),
            "/media/folder/x.txt"
        );
    }
}
