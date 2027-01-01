//! Lines such as `email|sandi|catatan` taken apart into columns.

use std::ops::Range;

use crate::notes::{self, Kind};

pub const SEPARATORS: [(char, &str); 5] = [('|', "|"), ('\t', "Tab"), (';', ";"), (',', ","), (':', ":")];
/// Enough lines to tell the separator by.
const SAMPLE: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// From 0.
    pub line: usize,
    pub cells: Vec<String>,
    pub note: String,
    pub kind: Kind,
}

/// The separator most lines agree on.
pub fn guess(text: &str, sign: Option<&str>) -> Option<char> {
    let entries: Vec<&str> = text.split('\n').filter_map(|l| entry(l, sign)).take(SAMPLE).collect();
    let agreed = |separator: char| {
        let mut counts: Vec<usize> = entries.iter().map(|e| split(e, separator).len()).filter(|n| *n > 1).collect();
        counts.sort_unstable();
        counts.chunk_by(|a, b| a == b).map(<[usize]>::len).max().unwrap_or(0)
    };
    let mut best = (0, None);
    for (separator, _) in SEPARATORS {
        let n = agreed(separator);
        if n > best.0 {
            best = (n, Some(separator));
        }
    }
    best.1
}

pub fn rows(text: &str, separator: char, sign: Option<&str>) -> Vec<Row> {
    let lines = text.split('\n').enumerate();
    let rows = lines.filter_map(|(line, text)| {
        let entry = entry(text, sign)?;
        let note = sign.map_or("", |sign| text[entry.len()..].trim().trim_start_matches(sign).trim());
        let kind = sign.map_or(Kind::Open, |sign| notes::kind(text, sign));
        Some(Row { line, cells: split(entry, separator).into_iter().map(|r| clean(&entry[r])).collect(), note: note.into(), kind })
    });
    rows.collect()
}

/// The first row names the columns: nothing in it looks like data, but something below does.
pub fn has_titles(rows: &[Row]) -> bool {
    let data = |r: &Row| r.cells.iter().any(|c| c.contains(|c: char| c == '@' || c.is_ascii_digit()));
    rows.len() > 1 && !data(&rows[0]) && rows[0].cells.iter().all(|c| !c.is_empty()) && rows[1..].iter().take(SAMPLE).any(data)
}

/// The line without its comment; `None` for a blank line or a heading.
fn entry<'a>(line: &'a str, sign: Option<&str>) -> Option<&'a str> {
    let end = sign.and_then(|sign| notes::comment_at(line, sign)).unwrap_or(line.len());
    let entry = line[..end].trim_end();
    (!entry.trim().is_empty()).then_some(entry)
}

/// In quotes a comma or semicolon is part of the cell, as in CSV.
fn split(line: &str, separator: char) -> Vec<Range<usize>> {
    let quotes = matches!(separator, ',' | ';');
    let (mut cells, mut start, mut quoted) = (Vec::new(), 0, false);
    for (i, c) in line.char_indices() {
        if c == '"' && quotes && (quoted || line[start..i].trim().is_empty()) {
            quoted = !quoted;
        } else if c == separator && !quoted {
            cells.push(start..i);
            start = i + c.len_utf8();
        }
    }
    cells.push(start..line.len());
    cells
}

fn clean(cell: &str) -> String {
    let cell = cell.trim();
    match cell.strip_prefix('"').and_then(|c| c.strip_suffix('"')) {
        Some(inner) => inner.replace("\"\"", "\""),
        None => cell.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::{guess, has_titles, rows};
    use crate::notes::{Kind, Status};

    #[test]
    fn takes_accounts_apart() {
        let text = "// akun\na@b.c|x:1|satu //digunakan\n\nd@e.f|y:2|dua";
        let sign = Some("//");
        assert_eq!(guess(text, sign), Some('|'));
        let rows = rows(text, '|', sign);
        assert_eq!(rows.iter().map(|r| r.line).collect::<Vec<_>>(), [1, 3]);
        assert_eq!(rows[0].cells, ["a@b.c", "x:1", "satu"]);
        assert_eq!((rows[0].note.as_str(), rows[0].kind), ("digunakan", Kind::Marked(Status::Used)));
        assert_eq!((rows[1].note.as_str(), rows[1].kind), ("", Kind::Open));
        assert!(!has_titles(&rows));
    }

    #[test]
    fn reads_csv() {
        let text = "nama,kota\n\"Budi, S.T.\",Solo 1\n\"kata \"\"ini\"\"\",Tegal";
        assert_eq!(guess(text, None), Some(','));
        let rows = rows(text, ',', None);
        assert_eq!(rows[1].cells, ["Budi, S.T.", "Solo 1"]);
        assert_eq!(rows[2].cells[0], "kata \"ini\"");
        assert!(has_titles(&rows));
    }

    #[test]
    fn plain_prose_has_no_separator() {
        assert_eq!(guess("halo dunia\nini teks", None), None);
    }
}
