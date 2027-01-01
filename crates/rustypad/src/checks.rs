//! Lists with boxes to tick, and lists that go on with the next line.

use std::ops::Range;

use crate::text_tools::Edit;

/// The line's indent, its bullet with the space behind it, and the rest.
fn bullet(line: &str) -> Option<(&str, &str, &str)> {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    let len = match body.as_bytes() {
        [b'-' | b'*' | b'+', b' ', ..] => 2,
        bytes => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            if !(1..=3).contains(&digits) || !body[digits..].starts_with(". ") {
                return None;
            }
            digits + 2
        }
    };
    Some((indent, &body[..len], &body[len..]))
}

/// The state of a box at the start, and what stands behind it.
fn ticked(rest: &str) -> Option<(bool, &str)> {
    [("[ ]", false), ("[x]", true), ("[X]", true)].into_iter().find_map(|(sign, on)| {
        let after = rest.strip_prefix(sign)?;
        (after.is_empty() || after.starts_with(' ')).then_some((on, after))
    })
}

/// Ticks the boxes of the lines, or clears them when all are ticked. Lines without one get it first.
pub fn toggle(block: &str) -> String {
    let boxes: Vec<Option<bool>> = block.split('\n').map(|l| bullet(l).and_then(|(_, _, r)| ticked(r)).map(|(on, _)| on)).collect();
    let many = boxes.len() > 1;
    let missing = boxes.iter().zip(block.split('\n')).any(|(b, l)| b.is_none() && !(many && l.trim().is_empty()));
    let all_on = boxes.iter().flatten().all(|on| *on);
    let lines = block.split('\n').zip(&boxes).map(|(line, state)| {
        if many && line.trim().is_empty() {
            return line.to_string();
        }
        match (bullet(line), state) {
            (Some((indent, mark, rest)), Some(_)) if !missing => {
                format!("{indent}{mark}[{}]{}", if all_on { ' ' } else { 'x' }, &rest[3..])
            }
            (Some(_), Some(_)) => line.to_string(),
            (Some((indent, mark, rest)), None) => format!("{indent}{mark}[ ] {rest}"),
            (None, _) => {
                let body = line.trim_start_matches([' ', '\t']);
                format!("{}- [ ] {body}", &line[..line.len() - body.len()])
            }
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// What Enter does in a list: the next line gets a bullet too; on an empty one, the list is over. `None`: not a list.
pub fn next_line(text: &str, caret: usize) -> Option<Edit> {
    let start = text[..caret].rfind('\n').map_or(0, |i| i + 1);
    let end = text[caret..].find('\n').map_or(text.len(), |i| caret + i);
    let (indent, mark, rest) = bullet(&text[start..end])?;
    let state = ticked(rest);
    let head = indent.len() + mark.len() + if state.is_some() { 3 } else { 0 };
    if caret < start + head {
        return None;
    }
    let edit = |range: Range<usize>, text: String| {
        let at = range.start + text.len();
        Edit { range, text, select: at..at }
    };
    if state.map_or(rest, |(_, after)| after).trim().is_empty() {
        return Some(edit(start..end, String::new()));
    }
    let mark = match mark.strip_suffix(". ").and_then(|n| n.parse::<u32>().ok()) {
        Some(n) => format!("{}. ", n + 1),
        None => mark.to_string(),
    };
    let tick = if state.is_some() { "[ ] " } else { "" };
    Some(edit(caret..caret, format!("\n{indent}{mark}{tick}")))
}

#[cfg(test)]
mod tests {
    use super::{next_line, toggle};

    #[test]
    fn ticks_and_clears() {
        assert_eq!(toggle("beli kopi"), "- [ ] beli kopi");
        assert_eq!(toggle("  - beli kopi"), "  - [ ] beli kopi");
        assert_eq!(toggle("- [ ] beli kopi"), "- [x] beli kopi");
        assert_eq!(toggle("- [x] beli kopi"), "- [ ] beli kopi");
        assert_eq!(toggle("- [x] a\n- [ ] b"), "- [x] a\n- [x] b");
        assert_eq!(toggle("a\n\n- [x] b"), "- [ ] a\n\n- [x] b");
        assert_eq!(toggle(""), "- [ ] ");
        assert_eq!(toggle("1. satu"), "1. [ ] satu");
        assert_eq!(toggle("- [x](tautan)"), "- [ ] [x](tautan)");
    }

    fn enter(text: &str) -> Option<String> {
        next_line(text, text.len()).map(|e| format!("{}{}{}", &text[..e.range.start], e.text, &text[e.range.end..]))
    }

    #[test]
    fn a_list_goes_on() {
        assert_eq!(enter("- a").as_deref(), Some("- a\n- "));
        assert_eq!(enter("  - [x] a").as_deref(), Some("  - [x] a\n  - [ ] "));
        assert_eq!(enter("9. a").as_deref(), Some("9. a\n10. "));
        assert_eq!(enter("- a\n- ").as_deref(), Some("- a\n"));
        assert_eq!(enter("- a\n- [ ] ").as_deref(), Some("- a\n"));
        assert_eq!(enter("halo"), None);
        assert_eq!(enter("-5 derajat"), None);
        assert_eq!(next_line("- abc", 0), None);
    }
}
