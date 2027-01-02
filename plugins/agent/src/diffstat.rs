//! Counting and showing the lines that differ between two texts.

use crate::page::cut_chars;

/// The most lines for which two texts are compared line by line, as the product of their sizes.
const MAX_DIFF_CELLS: usize = 4_000_000;

/// The same for the lines that are shown, which are compared each time the page is drawn.
const MAX_SHOWN_CELLS: usize = 250_000;

/// The most removed and the most added lines that are shown, and the most characters of each.
const MAX_SHOWN: usize = 10;
const MAX_SHOWN_WIDTH: usize = 96;

/// The most unchanged lines in a row that are shown between two changes.
const MAX_BETWEEN: usize = 2;

/// The lines of two texts without the lines they share at the start and at the end.
fn changed<'a>(old: &'a str, new: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
    let before: Vec<&str> = old.lines().collect();
    let after: Vec<&str> = new.lines().collect();
    let head = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| a == b)
        .count();
    let tail = before[head..]
        .iter()
        .rev()
        .zip(after[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    (
        before[head..before.len() - tail].to_vec(),
        after[head..after.len() - tail].to_vec(),
    )
}

/// The lines added and removed between two texts. They are compared by longest common
/// subsequence, or counted as replaced when there are too many.
pub fn line_stats(old: &str, new: &str) -> (usize, usize) {
    let (before, after) = changed(old, new);
    if before.is_empty() || after.is_empty() || before.len() * after.len() > MAX_DIFF_CELLS {
        return (after.len(), before.len());
    }
    let mut row = vec![0usize; after.len() + 1];
    for a in &before {
        let mut diagonal = 0;
        for (at, b) in after.iter().enumerate() {
            let above = row[at + 1];
            row[at + 1] = if a == b {
                diagonal + 1
            } else {
                above.max(row[at])
            };
            diagonal = above;
        }
    }
    let common = row[after.len()];
    (after.len() - common, before.len() - common)
}

/// The first changed lines between two texts in diff syntax. An ellipsis stands for the lines that
/// are left out.
pub fn diff_lines(old: &str, new: &str) -> String {
    let (before, after) = changed(old, new);
    let lines = marked(&before, &after);
    let mut text = String::new();
    let (mut removed, mut added, mut cut) = (0, 0, false);
    for run in lines.chunk_by(|a, b| a.0 == b.0) {
        let mark = run[0].0;
        let shown = match mark {
            ' ' if cut || run.len() > MAX_BETWEEN => 0,
            ' ' => run.len(),
            '-' => run.len().min(MAX_SHOWN - removed),
            _ => run.len().min(MAX_SHOWN - added),
        };
        for (_, line) in &run[..shown] {
            text.push(mark);
            text.push_str(&cut_chars(line, MAX_SHOWN_WIDTH));
            text.push('\n');
        }
        if shown < run.len() && !text.ends_with("…\n") {
            text.push_str("…\n");
        }
        match mark {
            ' ' if cut => break,
            ' ' => continue,
            '-' => removed += shown,
            _ => added += shown,
        }
        cut |= shown < run.len();
    }
    text
}

/// The lines of both texts with the mark of diff syntax, in the order of a diff.
fn marked<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(char, &'a str)> {
    let (rows, width) = (before.len(), after.len() + 1);
    if rows * width > MAX_SHOWN_CELLS {
        let removed = before.iter().map(|line| ('-', *line));
        return removed
            .chain(after.iter().map(|line| ('+', *line)))
            .collect();
    }
    // The longest common subsequence of the lines from each pair of positions on.
    let mut common = vec![0u32; (rows + 1) * width];
    for row in (0..rows).rev() {
        for at in (0..after.len()).rev() {
            common[row * width + at] = if before[row] == after[at] {
                common[(row + 1) * width + at + 1] + 1
            } else {
                common[(row + 1) * width + at].max(common[row * width + at + 1])
            };
        }
    }
    let mut lines = Vec::new();
    let (mut row, mut at) = (0, 0);
    while row < rows || at < after.len() {
        if row < rows && at < after.len() && before[row] == after[at] {
            lines.push((' ', before[row]));
            row += 1;
            at += 1;
        } else if at == after.len()
            || (row < rows && common[(row + 1) * width + at] >= common[row * width + at + 1])
        {
            lines.push(('-', before[row]));
            row += 1;
        } else {
            lines.push(('+', after[at]));
            at += 1;
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_lines_are_marked_in_order() {
        let new = "a\nB\nc\nd\ne\nf\ng\nh";
        assert_eq!(diff_lines("a\nb\nc\nd\ne\nf\ng", new), "-b\n+B\n…\n+h\n");
    }
}
