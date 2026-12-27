//! Line breaking of text annotations, with the rule that Winc uses on screen.

use std::ops::Range;

const OPENING: &str = "（［｛《〈【〔〖「『“‘([{";
const CLOSING: &str = "，。！？：；、％）］｝》〉】〕〗」』”’…,.!?:%)]}";

/// Splits a paragraph into lines no wider than `width`. A unit is the first character and the
/// width of a cluster. Lines break before a whole word, and inside a word that is wider than the
/// box. `None` when a single unit is too wide.
pub fn wrap(units: &[(char, f64)], width: f64) -> Option<Vec<Range<usize>>> {
    let width = width + 1e-6;
    if units.iter().any(|unit| unit.1 > width) {
        return None;
    }
    let mut positions = vec![0.0];
    for unit in units {
        positions.push(positions[positions.len() - 1] + unit.1);
    }
    let mut lines = Vec::new();
    let (mut start, mut split, mut word) = (0, 0, 0);
    for i in 0..units.len() {
        if i < start {
            continue;
        }
        if i > start {
            let (previous, current) = (units[i - 1].0, units[i].0);
            if !OPENING.contains(previous) && !CLOSING.contains(current) {
                split = i;
                if !(previous.is_ascii_alphanumeric() && current.is_ascii_alphanumeric()) {
                    word = i;
                }
            }
        }
        let fits = |at: usize| positions[i + 1] - positions[at] <= width;
        if fits(start) {
            continue;
        }
        let end = [word, split]
            .into_iter()
            .find(|&at| at > start && fits(at))
            .unwrap_or(i);
        lines.push(start..end);
        start = end;
        while start < units.len() && units[start].0 == ' ' {
            start += 1;
        }
    }
    if start < units.len() || lines.is_empty() {
        lines.push(start..units.len());
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, width: f64) -> Vec<String> {
        let units: Vec<_> = text
            .chars()
            .map(|c| (c, if c.is_ascii() { 5.0 } else { 10.0 }))
            .collect();
        wrap(&units, width)
            .unwrap()
            .into_iter()
            .map(|line| units[line].iter().map(|unit| unit.0).collect())
            .collect()
    }

    #[test]
    fn lines_break_at_spaces_and_split_words_that_do_not_fit() {
        assert_eq!(lines("aa bb cc", 12.0), ["aa", "bb", "cc"]);
        assert_eq!(lines("abcdefgh", 20.0), ["abcd", "efgh"]);
        assert_eq!(lines("a bcdefghij,,", 50.0), ["a ", "bcdefghi", "j,,"]);
        assert_eq!(lines("", 20.0), [""]);
    }

    #[test]
    fn closing_punctuation_stays_with_the_preceding_character() {
        assert_eq!(lines("一二三，四五", 40.0), ["一二三，", "四五"]);
        assert_eq!(lines("甲（乙丙）丁", 20.0), ["甲", "（乙", "丙）", "丁"]);
    }
}
