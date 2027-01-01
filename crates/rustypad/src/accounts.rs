//! Accounts that are listed more than once, in one text or in several.

use std::collections::HashMap;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Which of the texts.
    pub text: usize,
    /// From 0.
    pub line: usize,
    /// Where the account's name is, in the text.
    pub range: Range<usize>,
    /// The line and the name in it.
    pub shown: String,
    pub mark: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Double {
    pub name: String,
    pub places: Vec<Place>,
}

/// How much of a long line is shown.
const SHOWN: usize = 300;

/// The account a line is about: its first email address, else what stands before the first `|`.
pub fn name_in(line: &str) -> Option<Range<usize>> {
    let bytes = line.as_bytes();
    let local = |b: &u8| b.is_ascii_alphanumeric() || b"._%+-".contains(b);
    let domain = |b: &u8| b.is_ascii_alphanumeric() || b".-".contains(b);
    for (at, _) in line.match_indices('@') {
        let start = at - bytes[..at].iter().rev().take_while(|b| local(b)).count();
        let end = at + 1 + bytes[at + 1..].iter().take_while(|b| domain(b)).count();
        let host = line[at + 1..end].trim_end_matches(['.', '-']);
        if start < at && host.contains('.') && !host.starts_with('.') {
            return Some(start..at + 1 + host.len());
        }
    }
    let first = &line[..line.find('|')?];
    let name = first.trim();
    let start = first.len() - first.trim_start().len();
    (!name.is_empty()).then(|| start..start + name.len())
}

/// The most frequent first; upper and lower case are the same.
pub fn doubles(texts: &[String]) -> Vec<Double> {
    let mut all: Vec<Double> = Vec::new();
    let mut known: HashMap<String, usize> = HashMap::new();
    for (text, content) in texts.iter().enumerate() {
        let mut start = 0;
        for (line, full) in content.split('\n').enumerate() {
            if let Some(mark) = name_in(full) {
                let name = full[mark.clone()].to_lowercase();
                let i = *known.entry(name.clone()).or_insert_with(|| {
                    all.push(Double { name, places: Vec::new() });
                    all.len() - 1
                });
                let cut = full.char_indices().nth(SHOWN).map_or(full.len(), |(i, _)| i).max(mark.end);
                all[i].places.push(Place { text, line, range: start + mark.start..start + mark.end, shown: full[..cut].into(), mark });
            }
            start += full.len() + 1;
        }
    }
    all.retain(|d| d.places.len() > 1);
    all.sort_by_key(|d| std::cmp::Reverse(d.places.len()));
    all
}

#[cfg(test)]
mod accounts_tests {
    use super::*;

    #[test]
    fn finds_the_name_of_a_line() {
        let name = |l: &'static str| name_in(l).map(|r| &l[r]);
        assert_eq!(name("satu@contoh.com|abc"), Some("satu@contoh.com"));
        assert_eq!(name("2. Nama: a.b+c@contoh.co.id. sandi@x"), Some("a.b+c@contoh.co.id"));
        assert_eq!(name("sandi@123 dua@contoh.com"), Some("dua@contoh.com"));
        assert_eq!(name("  budi |rahasia"), Some("budi"));
        for none in ["", "catatan biasa", "@contoh.com", "a@b", "|x", "é@"] {
            assert_eq!(name(none), None, "{none}");
        }
    }

    #[test]
    fn finds_doubles_in_all_texts() {
        let texts = ["a@x.id|1\nb@x.id|2\n\nA@X.ID|9".to_string(), "é b@x.id\na@x.id //mati\nc@x.id".to_string()];
        let found = doubles(&texts);
        let brief: Vec<_> = found.iter().map(|d| (d.name.as_str(), d.places.iter().map(|p| (p.text, p.line)).collect::<Vec<_>>())).collect();
        assert_eq!(brief, [("a@x.id", vec![(0, 0), (0, 3), (1, 1)]), ("b@x.id", vec![(0, 1), (1, 0)])]);
        for p in found.iter().flat_map(|d| &d.places) {
            assert_eq!(texts[p.text][p.range.clone()], p.shown[p.mark.clone()]);
        }
    }
}
