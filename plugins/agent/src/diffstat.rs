//! Counting and showing the lines that differ between two texts.

/// The most cells of the tables that compare two texts line by line, as the product of their
/// sizes. The counts and the shown lines share it so that they agree.
const MAX_DIFF_CELLS: usize = 4_000_000;

/// The characters that an ellipsis line takes.
const ELLIPSIS_COST: usize = 2;

/// The lines of two texts after the lines shared at their start and end are left out.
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

/// The lines added and removed between two texts. Lines shared at the start and at the end are
/// skipped. The lines in between are compared by longest common subsequence, or counted as
/// replaced when there are too many.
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

/// Characters a line of a shown diff takes: its mark, its text and the newline.
fn line_cost(line: &str) -> usize {
    line.chars().count() + 2
}

fn push_line(text: &mut String, mark: char, line: &str) {
    text.push(mark);
    text.push_str(line);
    text.push('\n');
}

/// The changed lines between two texts in diff syntax: `-` marks a removed line, `+` an added
/// line and a space an unchanged line between them. The unchanged start and end are left out.
/// The text is at most `limit` characters; a diff that does not fit shows the changed lines of
/// its first blocks in order, a block that does not fit showing both sides.
pub fn diff_lines(old: &str, new: &str, limit: usize) -> String {
    let (before, after) = changed(old, new);
    if before.is_empty() && after.is_empty() {
        return String::new();
    }
    let mut text = String::new();
    if before.is_empty() || after.is_empty() || before.len() * after.len() > MAX_DIFF_CELLS {
        append_replaced(&mut text, &before, &after, limit);
        return text;
    }
    let ops = lcs_ops(&before, &after);
    let total: usize = ops.iter().map(|(_, line)| line_cost(line)).sum();
    if total <= limit {
        for (mark, line) in &ops {
            push_line(&mut text, *mark, line);
        }
        return text;
    }
    append_blocks(&mut text, &ops, limit);
    text
}

/// Appends all removed and added lines, or the preview of both that fits.
fn append_replaced(text: &mut String, before: &[&str], after: &[&str], limit: usize) {
    let total: usize = before.iter().chain(after).map(|line| line_cost(line)).sum();
    if total <= limit {
        for line in before {
            push_line(text, '-', line);
        }
        for line in after {
            push_line(text, '+', line);
        }
        return;
    }
    let share = if before.is_empty() || after.is_empty() {
        limit
    } else {
        limit / 2
    };
    let mut budget = share;
    append_preview(text, '-', before.iter().copied(), &mut budget);
    let mut rest = limit - (share - budget);
    append_preview(text, '+', after.iter().copied(), &mut rest);
}

/// Appends the changed lines of the blocks of a diff that fit in `limit` characters, in order.
/// A block that does not fit shows the start of its removed and its added lines. An ellipsis
/// line marks the blocks that are left out.
fn append_blocks(text: &mut String, ops: &[(char, &str)], limit: usize) {
    let mut left = limit;
    let mut at = 0;
    while at < ops.len() {
        if ops[at].0 == ' ' {
            at += 1;
            continue;
        }
        let start = at;
        at += 1;
        while at < ops.len() && ops[at].0 != ' ' {
            at += 1;
        }
        let block = &ops[start..at];
        let need: usize = block.iter().map(|(_, line)| line_cost(line)).sum();
        let more = ops[at..].iter().any(|(mark, _)| *mark != ' ');
        let room = if more {
            left.saturating_sub(ELLIPSIS_COST)
        } else {
            left
        };
        if need <= room {
            for (mark, line) in block {
                push_line(text, *mark, line);
            }
            left -= need;
            continue;
        }
        let minus = block.iter().any(|(mark, _)| *mark == '-');
        let plus = block.iter().any(|(mark, _)| *mark == '+');
        let share = if minus && plus { room / 2 } else { room };
        let mut budget = share;
        if minus {
            append_preview(
                text,
                '-',
                block
                    .iter()
                    .filter(|(mark, _)| *mark == '-')
                    .map(|(_, line)| *line),
                &mut budget,
            );
        }
        let mut rest = room - (share - budget);
        if plus {
            append_preview(
                text,
                '+',
                block
                    .iter()
                    .filter(|(mark, _)| *mark == '+')
                    .map(|(_, line)| *line),
                &mut rest,
            );
        }
        if left >= ELLIPSIS_COST && !text.ends_with("…\n") {
            text.push_str("…\n");
        }
        return;
    }
}

/// Appends the lines that fit in `budget` characters, cutting the line that exceeds what is
/// left.
fn append_preview<'a>(
    text: &mut String,
    mark: char,
    lines: impl Iterator<Item = &'a str>,
    budget: &mut usize,
) {
    for line in lines {
        let need = line_cost(line);
        if need <= *budget {
            push_line(text, mark, line);
            *budget -= need;
            continue;
        }
        if *budget < 3 {
            return;
        }
        let room = *budget - 2;
        text.push(mark);
        text.extend(line.chars().take(room - 1));
        text.push('…');
        text.push('\n');
        *budget = 0;
        return;
    }
}

/// The operations that turn `before` into `after`: a space for a shared line, `-` for a removed
/// line and `+` for an added line. The longest common subsequence is found in linear memory.
fn lcs_ops<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(char, &'a str)> {
    let mut ops = Vec::new();
    lcs_split(before, after, &mut ops);
    ops
}

fn lcs_split<'a>(before: &[&'a str], after: &[&'a str], ops: &mut Vec<(char, &'a str)>) {
    if before.is_empty() {
        ops.extend(after.iter().map(|line| ('+', *line)));
        return;
    }
    if after.is_empty() {
        ops.extend(before.iter().map(|line| ('-', *line)));
        return;
    }
    if before.len() == 1 {
        if let Some(at) = after.iter().position(|line| *line == before[0]) {
            ops.extend(after[..at].iter().map(|line| ('+', *line)));
            ops.push((' ', before[0]));
            ops.extend(after[at + 1..].iter().map(|line| ('+', *line)));
        } else {
            ops.push(('-', before[0]));
            ops.extend(after.iter().map(|line| ('+', *line)));
        }
        return;
    }
    let mid = before.len() / 2;
    let (head, tail) = before.split_at(mid);
    let mut forward = vec![0usize; after.len() + 1];
    for line in head {
        let mut diagonal = 0;
        for (at, other) in after.iter().enumerate() {
            let above = forward[at + 1];
            forward[at + 1] = if line == other {
                diagonal + 1
            } else {
                above.max(forward[at])
            };
            diagonal = above;
        }
    }
    let mut backward = vec![0usize; after.len() + 1];
    for line in tail.iter().rev() {
        let mut diagonal = 0;
        for (at, other) in after.iter().rev().enumerate() {
            let below = backward[at + 1];
            backward[at + 1] = if line == other {
                diagonal + 1
            } else {
                below.max(backward[at])
            };
            diagonal = below;
        }
    }
    let mut split = 0;
    let mut best = 0;
    for k in 0..=after.len() {
        let total = forward[k] + backward[after.len() - k];
        if total > best {
            best = total;
            split = k;
        }
    }
    lcs_split(head, &after[..split], ops);
    lcs_split(tail, &after[split..], ops);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_lines_marks_the_changed_lines() {
        assert_eq!(
            diff_lines("let x = 1;", "let x = 2;", 100),
            "-let x = 1;\n+let x = 2;\n"
        );
        assert_eq!(diff_lines("a\nb\nc", "a\nB\nc", 100), "-b\n+B\n");
        assert_eq!(diff_lines("a\nc", "a\nb\nc", 100), "+b\n");
        assert_eq!(diff_lines("a\nb\nc", "a\nb\nc\nd", 100), "+d\n");
        assert_eq!(diff_lines("a\n", "a", 100), "");
        assert_eq!(diff_lines("", "new", 100), "+new\n");
        assert_eq!(diff_lines("old", "", 100), "-old\n");
    }

    #[test]
    fn the_counts_match_the_lines_of_a_diff_that_fits() {
        let old: String = (0..80).map(|n| format!("line {n}\n")).collect();
        let new: String = (0..80)
            .map(|n| {
                if n % 7 == 0 {
                    format!("changed {n}\n")
                } else {
                    format!("line {n}\n")
                }
            })
            .collect();
        let (added, removed) = line_stats(&old, &new);
        let shown = diff_lines(&old, &new, 20_000);
        let minus = shown.lines().filter(|line| line.starts_with('-')).count();
        let plus = shown.lines().filter(|line| line.starts_with('+')).count();
        assert_eq!((plus, minus), (added, removed));
        assert!(added > 0 && removed > 0);
        assert!(shown.lines().any(|line| line.starts_with(' ')));
    }

    #[test]
    fn a_diff_too_large_to_compare_counts_and_shows_every_line_as_replaced() {
        let old: String = (0..2100).map(|n| format!("old {n}\n")).collect();
        let new: String = (0..2100).map(|n| format!("new {n}\n")).collect();
        assert_eq!(line_stats(&old, &new), (2100, 2100));
        let shown = diff_lines(&old, &new, 200);
        assert!(shown.chars().count() <= 200);
        assert!(shown.lines().any(|line| line.starts_with('-')));
        assert!(shown.lines().any(|line| line.starts_with('+')));
    }

    #[test]
    fn a_long_diff_keeps_both_sides_within_the_limit() {
        let old: String = (0..1200).map(|n| format!("old {n}\n")).collect();
        let new: String = (0..1200).map(|n| format!("new {n}\n")).collect();
        let shown = diff_lines(&old, &new, 199);
        assert_eq!(shown.chars().count(), 199);
        let lines: Vec<&str> = shown.lines().collect();
        assert!(lines.iter().any(|line| line.starts_with('-')));
        assert!(lines.iter().any(|line| line.starts_with('+')));
        assert!(lines.iter().any(|line| line.ends_with('…')));
    }

    #[test]
    fn a_preview_keeps_the_blocks_in_order() {
        let old: String = (0..300).map(|n| format!("line {n}\n")).collect();
        let new: String = (0..300)
            .map(|n| match n {
                0 => "zero\n".to_owned(),
                299 => "end\n".to_owned(),
                _ => format!("line {n}\n"),
            })
            .collect();
        let shown = diff_lines(&old, &new, 100);
        let lines: Vec<&str> = shown.lines().collect();
        assert_eq!(lines, ["-line 0", "+zero", "-line 299", "+end"]);
    }

    #[test]
    fn a_preview_marks_the_blocks_it_leaves_out() {
        let old: String = (0..40).map(|n| format!("line {n}\n")).collect();
        let new: String = (0..40)
            .map(|n| {
                if n % 2 == 0 {
                    format!("changed {n}\n")
                } else {
                    format!("line {n}\n")
                }
            })
            .collect();
        let shown = diff_lines(&old, &new, 60);
        assert!(shown.chars().count() <= 60);
        assert!(shown.ends_with("…\n"));
    }

    #[test]
    fn a_large_write_shows_the_start_of_its_added_lines() {
        let new: String = (0..300).map(|n| format!("line {n}\n")).collect();
        let shown = diff_lines("", &new, 100);
        assert!(shown.chars().count() <= 100);
        assert!(shown.lines().count() > 1);
        assert!(shown.lines().all(|line| line.starts_with('+')));
    }

    #[test]
    fn a_long_line_is_cut_to_the_limit_with_an_ellipsis() {
        let old = "a".repeat(500);
        let new = "b".repeat(500);
        let shown = diff_lines(&old, &new, 100);
        assert_eq!(shown.chars().count(), 100);
        let lines: Vec<&str> = shown.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with('-') && lines[0].ends_with('…'));
        assert!(lines[1].starts_with('+') && lines[1].ends_with('…'));
    }
}
