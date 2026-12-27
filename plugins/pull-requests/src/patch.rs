//! Reads the hunks of a unified diff.

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Hunk,
    Added,
    Removed,
    Context,
}

/// A line of a patch, with its numbers in the old and the new file.
pub struct Line<'a> {
    pub kind: Kind,
    pub old: Option<u64>,
    pub new: Option<u64>,
    pub text: &'a str,
}

/// The first numbers of the ranges in `@@ -3,4 +5,6 @@`.
fn starts(header: &str) -> Option<(u64, u64)> {
    let mut ranges = header.strip_prefix("@@ -")?.split(' ');
    let start = |range: &str| range.split(',').next()?.parse().ok();
    let old = start(ranges.next()?)?;
    Some((old, start(ranges.next()?.strip_prefix('+')?)?))
}

pub fn lines(patch: &str) -> Vec<Line<'_>> {
    let (mut old, mut new) = (0, 0);
    let mut lines = Vec::new();
    for text in patch.lines() {
        let mut line = Line {
            kind: Kind::Context,
            old: None,
            new: None,
            text,
        };
        if let Some(start) = starts(text) {
            (old, new) = start;
            line.kind = Kind::Hunk;
        } else if text.starts_with('\\') {
            line.kind = Kind::Hunk;
        } else {
            line.kind = match text.as_bytes().first() {
                Some(b'+') => Kind::Added,
                Some(b'-') => Kind::Removed,
                _ => Kind::Context,
            };
            if line.kind != Kind::Added {
                line.old = Some(old);
                old += 1;
            }
            if line.kind != Kind::Removed {
                line.new = Some(new);
                new += 1;
            }
        }
        lines.push(line);
    }
    lines
}

/// The added and the removed lines of `patch`.
pub fn counts(patch: &str) -> (u64, u64) {
    lines(patch)
        .iter()
        .fold((0, 0), |(added, removed), line| match line.kind {
            Kind::Added => (added + 1, removed),
            Kind::Removed => (added, removed + 1),
            _ => (added, removed),
        })
}
