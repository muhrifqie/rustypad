//! What the caret points at elsewhere in the text: the other bracket, and the same words as the selected one.

use std::ops::Range;

/// A bracket's partner is looked for this far.
const REACH: usize = 200_000;
const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];

/// The bracket before or after the caret, and its partner.
pub fn brackets(text: &str, caret: usize) -> Option<[Range<usize>; 2]> {
    let before = text[..caret].chars().next_back().map(|c| (caret - c.len_utf8(), c));
    let after = text[caret..].chars().next().map(|c| (caret, c));
    before.into_iter().chain(after).find_map(|(at, c)| partner(text, at, c).map(|other| [at..at + 1, other..other + 1]))
}

fn partner(text: &str, at: usize, c: char) -> Option<usize> {
    let (open, close) = PAIRS.into_iter().find(|(open, close)| c == *open || c == *close)?;
    let mut depth = 0;
    let mut count = |(i, x): (usize, char)| {
        if x == c {
            depth += 1;
        } else if x == open || x == close {
            depth -= 1;
        }
        (depth == 0).then_some(i)
    };
    if c == open {
        text[at..].char_indices().take(REACH).find_map(&mut count).map(|i| at + i)
    } else {
        text[..at + 1].char_indices().rev().take(REACH).find_map(&mut count)
    }
}

/// The other places with the selected text.
pub fn same(text: &str, selected: &Range<usize>, most: usize) -> Vec<Range<usize>> {
    let word = &text[selected.clone()];
    if word.trim().chars().count() < 2 || word.len() > 200 || word.contains('\n') {
        return Vec::new();
    }
    text.match_indices(word).map(|(i, _)| i..i + word.len()).filter(|r| r != selected).take(most).collect()
}

/// Line marks after the lines `start..=old_end` became `start..=new_end`. `whole`: the change began at a line's start and
/// took nothing away, so it pushes that line down too.
pub fn shift(rows: impl IntoIterator<Item = usize>, start: usize, old_end: usize, new_end: usize, whole: bool) -> Vec<usize> {
    let moved = rows.into_iter().filter_map(|row| {
        if row < start || (row == start && !whole) {
            Some(row)
        } else if row > old_end || whole {
            Some(row - old_end + new_end)
        } else {
            (row <= new_end).then_some(row)
        }
    });
    moved.collect()
}

#[cfg(test)]
mod tests {
    use super::{brackets, same, shift};

    #[test]
    fn finds_the_other_bracket() {
        let text = "f(a[1], (b))";
        assert_eq!(brackets(text, 1), Some([1..2, 11..12]));
        assert_eq!(brackets(text, 12), Some([11..12, 1..2]));
        assert_eq!(brackets(text, 4), Some([3..4, 5..6]));
        assert_eq!(brackets("(é", 1), None);
        assert_eq!(brackets("é", 2), None);
    }

    #[test]
    fn finds_the_same_words() {
        assert_eq!(same("kopi teh kopi", &(0..4), 9), [9..13]);
        assert!(same("a b a", &(0..1), 9).is_empty());
        assert!(same("  x  ", &(0..2), 9).is_empty());
    }

    #[test]
    fn marks_move_with_their_lines() {
        // a new line in the middle of line 2, then at its start
        assert_eq!(shift([1, 2, 3], 2, 2, 3, false), [1, 2, 4]);
        assert_eq!(shift([1, 2, 3], 2, 2, 3, true), [1, 3, 4]);
        // lines 1 to 3 joined into one
        assert_eq!(shift([0, 1, 2, 5], 1, 3, 1, false), [0, 1, 3]);
        // rewritten in place
        assert_eq!(shift([0, 1, 2], 0, 2, 2, false), [0, 1, 2]);
    }
}
