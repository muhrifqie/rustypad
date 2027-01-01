//! Comments in text that no highlighter reads, and what they say of their line: `akun@contoh.com //sudah dipakai`.

use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Used,
    Dead,
    Active,
}

/// The word a mark writes comes first.
const USED: [&str; 8] = ["digunakan", "dipakai", "terpakai", "kepakai", "terjual", "laku", "sold", "used"];
const DEAD: [&str; 14] = [
    "mati", "nonaktif", "banned", "ban", "diban", "suspend", "suspended", "disuspend", "expired", "kedaluwarsa", "kadaluarsa", "invalid", "dead", "rusak",
];
const ACTIVE: [&str; 7] = ["aktif", "active", "hidup", "valid", "live", "ready", "tersedia"];
const NOT: [&str; 13] = ["belum", "blm", "tidak", "tak", "tdk", "gak", "ga", "gk", "nggak", "ngga", "enggak", "bukan", "not"];
const ALREADY: [&str; 5] = ["sudah", "udah", "sdh", "udh", "telah"];

impl Status {
    pub const ALL: [Status; 3] = [Status::Used, Status::Dead, Status::Active];

    pub fn word(self) -> &'static str {
        match self {
            Status::Used => USED[0],
            Status::Dead => DEAD[0],
            Status::Active => ACTIVE[0],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Status::Used => "Digunakan",
            Status::Dead => "Mati",
            Status::Active => "Aktif",
        }
    }

    fn of(word: &str) -> Option<Self> {
        let is = |list: &[&str]| list.contains(&word);
        if is(&USED) {
            Some(Status::Used)
        } else if is(&DEAD) {
            Some(Status::Dead)
        } else {
            is(&ACTIVE).then_some(Status::Active)
        }
    }

    /// "belum dipakai" is still good, "tidak aktif" is not.
    fn negated(self) -> Self {
        if self == Status::Active { Status::Dead } else { Status::Active }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Blank,
    /// Nothing but a comment: a heading, not an entry with a status.
    Comment,
    Open,
    Marked(Status),
}

/// One line with a comment: what stands before it, and the comment itself.
pub struct Note {
    pub entry: Range<usize>,
    pub comment: Range<usize>,
    pub status: Option<Status>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// In the order of `Status::ALL`.
    pub marked: [usize; 3],
    pub open: usize,
}

/// The sign counts only at a line's start or after a space, so a web address has none.
pub fn comment_at(line: &str, sign: &str) -> Option<usize> {
    line.match_indices(sign).map(|(i, _)| i).find(|i| line[..*i].chars().next_back().is_none_or(char::is_whitespace))
}

/// The first status a comment names, and the words that say it ("sudah dipakai").
fn status_in(comment: &str) -> Option<(Status, Range<usize>)> {
    let mut before: [Option<(String, usize)>; 2] = [None, None];
    let mut at = 0;
    for part in comment.split_inclusive(|c: char| !c.is_alphanumeric()) {
        let word = part.trim_end_matches(|c: char| !c.is_alphanumeric());
        if !word.is_empty() {
            let lower = word.to_lowercase();
            if let Some(status) = Status::of(&lower) {
                let said = |list: &[&str]| before.iter().flatten().find(|(w, _)| list.contains(&w.as_str())).map(|(_, i)| *i);
                let (not, already) = (said(&NOT), said(&ALREADY));
                let start = not.into_iter().chain(already).min().unwrap_or(at);
                return Some((if not.is_some() { status.negated() } else { status }, start..at + word.len()));
            }
            before = [before[1].take(), Some((lower, at))];
        }
        at += part.len();
    }
    None
}

pub fn kind(line: &str, sign: &str) -> Kind {
    if line.trim().is_empty() {
        return Kind::Blank;
    }
    match comment_at(line, sign) {
        Some(at) if line[..at].trim().is_empty() => Kind::Comment,
        Some(at) => status_in(&line[at..]).map_or(Kind::Open, |(s, _)| Kind::Marked(s)),
        None => Kind::Open,
    }
}

/// The comments, at most `most` of them, and the count of every line.
pub fn scan(text: &str, sign: &str, most: usize) -> (Vec<Note>, Counts) {
    let (mut notes, mut counts) = (Vec::new(), Counts::default());
    let mut start = 0;
    for line in text.split('\n') {
        let kind = kind(line, sign);
        let status = if let Kind::Marked(s) = kind { Some(s) } else { None };
        match status {
            Some(s) => counts.marked[s as usize] += 1,
            None => counts.open += usize::from(kind == Kind::Open),
        }
        if let Some(at) = comment_at(line, sign).filter(|_| notes.len() < most) {
            notes.push(Note { entry: start..start + line[..at].trim_end().len(), comment: start + at..start + line.trim_end().len(), status });
        }
        start += line.len() + 1;
    }
    (notes, counts)
}

/// Where the next such line after the one at `from` starts, from the top again past the end.
pub fn next(text: &str, sign: &str, from: usize, wanted: Kind) -> Option<usize> {
    let mut start = 0;
    let mut first = None;
    for line in text.split('\n') {
        if kind(line, sign) == wanted {
            if start > from {
                return Some(start);
            }
            first.get_or_insert(start);
        }
        start += line.len() + 1;
    }
    first
}

/// The line with this status in place of the one it had; the rest of its comment stays. `None` takes the status out.
pub fn with_status(line: &str, sign: &str, status: Option<Status>) -> String {
    let Some(at) = comment_at(line, sign) else {
        return status.map_or_else(|| line.to_string(), |s| format!("{} {sign}{}", line.trim_end(), s.word()));
    };
    let (entry, comment) = (&line[..at], line[at..].trim_end());
    let said = status_in(comment).map(|(_, r)| r);
    match (status, said) {
        (Some(s), Some(r)) => format!("{entry}{}{}{}", &comment[..r.start], s.word(), &comment[r.end..]),
        (Some(s), None) if comment.len() == sign.len() => format!("{entry}{sign}{}", s.word()),
        (Some(s), None) => format!("{entry}{comment}, {}", s.word()),
        (None, None) => line.to_string(),
        (None, Some(r)) => {
            let edge = |c: char| c == ',' || c.is_whitespace();
            let (before, after) = (comment[sign.len()..r.start].trim_end_matches(edge), comment[r.end..].trim_start_matches(edge));
            let gap = if before.is_empty() || after.is_empty() { "" } else { ", " };
            if before.is_empty() && after.is_empty() { entry.trim_end().to_string() } else { format!("{entry}{sign}{before}{gap}{after}") }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Counts, Kind, Status, kind, next, scan, with_status};

    #[test]
    fn comments_but_not_addresses() {
        let text = "Teks contoh //Komentar\nhttps://a.com/b\n// satu baris  \nhttps://a.com //mati\nsandi//x\n";
        let (notes, counts) = scan(text, "//", 99);
        let found: Vec<&str> = notes.iter().map(|n| &text[n.comment.clone()]).collect();
        assert_eq!(found, ["//Komentar", "// satu baris", "//mati"]);
        assert_eq!(&text[notes[2].entry.clone()], "https://a.com");
        assert_eq!(counts, Counts { marked: [0, 1, 0], open: 3 });
        assert_eq!(scan(text, "//", 2).0.len(), 2);
    }

    #[test]
    fn what_a_comment_says() {
        let says = |comment: &str| match kind(&format!("a@b.c //{comment}"), "//") {
            Kind::Marked(s) => Some(s),
            _ => None,
        };
        for used in ["digunakan", "sudah digunakan", " Udah Dipakai 12 Jan", "SOLD"] {
            assert_eq!(says(used), Some(Status::Used), "{used}");
        }
        for dead in ["mati", "kena ban", "tidak aktif", "gak bisa aktif", "Expired!"] {
            assert_eq!(says(dead), Some(Status::Dead), "{dead}");
        }
        for active in ["aktif", "belum dipakai", "belum pernah dipakai", "masih hidup"] {
            assert_eq!(says(active), Some(Status::Active), "{active}");
        }
        // part of a word is no status
        for none in ["Komentar", "matikan dulu", "bank bca", ""] {
            assert_eq!(says(none), None, "{none}");
        }
        assert_eq!(kind("// akun aktif", "//"), Kind::Comment);
    }

    #[test]
    fn marking_keeps_the_rest_of_the_comment() {
        let mark = |line: &str, s| with_status(line, "//", s);
        assert_eq!(mark("a|b  ", Some(Status::Used)), "a|b //digunakan");
        assert_eq!(mark("a|b //sudah dipakai 12 Jan", Some(Status::Dead)), "a|b //mati 12 Jan");
        assert_eq!(mark("a|b //punya Budi", Some(Status::Used)), "a|b //punya Budi, digunakan");
        assert_eq!(mark("a|b //punya Budi, digunakan", None), "a|b //punya Budi");
        assert_eq!(mark("a|b //digunakan", None), "a|b");
        assert_eq!(mark("a|b //x mati y", None), "a|b //x, y");
        assert_eq!(mark("a|b //x", None), "a|b //x");
    }

    #[test]
    fn goes_round_the_lines_of_one_kind() {
        let text = "a //mati\nb\nc //mati";
        let dead = Kind::Marked(Status::Dead);
        assert_eq!(next(text, "//", 0, dead), Some(11));
        assert_eq!(next(text, "//", 11, dead), Some(0));
        assert_eq!(next(text, "//", 0, Kind::Open), Some(9));
        assert_eq!(next(text, "//", 0, Kind::Marked(Status::Used)), None);
    }
}
