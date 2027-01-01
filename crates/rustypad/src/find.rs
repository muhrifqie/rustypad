//! What is searched for, and finding and replacing it in a text. The same engine serves the open text and the files of
//! a folder. Texts have `\n` line ends here, as in the editor.

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use regex::{Captures, Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Normal,
    /// `\n`, `\t`, `\0`, `\xNN` and `\\` stand for the character.
    Extended,
    Regex,
}

/// The find window's choices, remembered between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub match_case: bool,
    pub whole_word: bool,
    pub mode: Mode,
    /// In a regular expression, `.` matches a line end too.
    pub dot_newline: bool,
    pub see_through: bool,
    pub folder: Option<PathBuf>,
    pub filter: String,
    pub subfolders: bool,
    pub hidden: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            match_case: false,
            whole_word: false,
            mode: Mode::Normal,
            dot_newline: false,
            see_through: false,
            folder: None,
            filter: String::new(),
            subfolders: true,
            hidden: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Query {
    regex: Arc<Regex>,
}

/// What a match becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Replacement {
    Text(String),
    /// `$1` and `${name}` stand for what the groups matched.
    Template(String),
}

impl Query {
    /// `None` for an empty search; an error is for the user.
    pub fn new(text: &str, o: &Options) -> Result<Option<Query>, String> {
        if text.is_empty() {
            return Ok(None);
        }
        let mut pattern = match o.mode {
            Mode::Normal => regex::escape(text),
            Mode::Extended => regex::escape(&unescape(text)),
            Mode::Regex => text.replace(r"\r\n", r"\n"),
        };
        if o.whole_word {
            // a search that starts or ends with a sign has no word edge there
            let word = |c: Option<char>| o.mode == Mode::Regex || c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            let start = if word(text.chars().next()) { r"\b" } else { "" };
            let end = if word(text.chars().next_back()) { r"\b" } else { "" };
            pattern = format!("{start}(?:{pattern}){end}");
        }
        RegexBuilder::new(&pattern)
            .case_insensitive(!o.match_case)
            .multi_line(true)
            .dot_matches_new_line(o.dot_newline)
            .build()
            .map(|r| Some(Query { regex: Arc::new(r) }))
            .map_err(|e| {
                let text = e.to_string();
                let last = text.lines().last().unwrap_or_default().trim().trim_start_matches("error: ");
                format!("Pola belum benar: {last}")
            })
    }

    pub fn ranges(&self, text: &str) -> Vec<Range<usize>> {
        self.regex.find_iter(text).map(|m| m.range()).collect()
    }

    pub fn matches(&self, text: &str) -> bool {
        self.regex.is_match(text)
    }

    pub fn count(&self, text: &str) -> usize {
        self.regex.find_iter(text).count()
    }

    /// The text with every match replaced, and how many there were.
    pub fn replace_all(&self, text: &str, with: &Replacement) -> (String, usize) {
        let with = &self.known(with);
        let mut n = 0;
        let out = self.regex.replace_all(text, |c: &Captures| {
            n += 1;
            expand(c, with)
        });
        (out.into_owned(), n)
    }

    /// What the match at `range` becomes; `None` when there is no match there (any more).
    pub fn replace_at(&self, text: &str, range: &Range<usize>, with: &Replacement) -> Option<String> {
        let c = self.regex.captures_at(text, range.start)?;
        (c.get(0)?.range() == *range).then(|| expand(&c, &self.known(with)))
    }

    /// A `$name` that is no group of the pattern stays as typed; the regex crate would leave it out.
    fn known(&self, with: &Replacement) -> Replacement {
        let Replacement::Template(t) = with else { return with.clone() };
        let names = Regex::new(r"\$(?:\$|\{([^}]*)\}|(\w+))").expect("a fixed pattern");
        let out = names.replace_all(t, |c: &Captures| {
            let all = c[0].to_string();
            let Some(name) = c.get(1).or(c.get(2)).map(|m| m.as_str()) else { return all };
            let group = name.parse().map_or_else(|_| self.regex.capture_names().flatten().any(|n| n == name), |i: usize| i < self.regex.captures_len());
            match name.parse::<usize>() {
                _ if group => all,
                // `group_refs` put the braces there, so they are not shown
                Ok(i) => format!("$${i}"),
                Err(_) => format!("${all}"),
            }
        });
        Replacement::Template(out.into_owned())
    }
}

fn expand(c: &Captures, with: &Replacement) -> String {
    match with {
        Replacement::Text(t) => t.clone(),
        Replacement::Template(t) => {
            let mut out = String::new();
            c.expand(t, &mut out);
            out
        }
    }
}

impl Replacement {
    pub fn new(text: &str, mode: Mode) -> Self {
        match mode {
            Mode::Normal => Replacement::Text(text.to_string()),
            Mode::Extended => Replacement::Text(unescape(text)),
            Mode::Regex => Replacement::Template(unescape(&group_refs(text))),
        }
    }
}

/// `\1` as `${1}`: Notepad++ takes both spellings. `$1` is braced too, or `$1a` would name a group "1a".
fn group_refs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\' | '$', Some(d)) if d.is_ascii_digit() => {
                out.push_str("${");
                while let Some(d) = chars.next_if(char::is_ascii_digit) {
                    out.push(d);
                }
                out.push('}');
            }
            ('\\', Some('\\')) => {
                chars.next();
                out.push_str(r"\\");
            }
            _ => out.push(c),
        }
    }
    out
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let (c, used) = match after.chars().next() {
            Some('n') => ('\n', 1),
            Some('r') => ('\r', 1),
            Some('t') => ('\t', 1),
            Some('0') => ('\0', 1),
            Some('\\') => ('\\', 1),
            Some('x') => match after.get(1..3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                Some(b) => (b as char, 3),
                None => ('\\', 0),
            },
            _ => ('\\', 0),
        };
        out.push(c);
        rest = &after[used..];
    }
    out.push_str(rest);
    crate::document::to_lf(out)
}

/// The match to go to from the selection: the next one after it, the one before it, or (`Here`) the first that starts at
/// it or later. Goes round at the ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Here,
    Next,
    Prev,
}

pub fn pick(hits: &[Range<usize>], selection: &Range<usize>, step: Step) -> Option<usize> {
    if hits.is_empty() {
        return None;
    }
    Some(match step {
        Step::Here => hits.partition_point(|h| h.start < selection.start) % hits.len(),
        Step::Next => {
            let i = hits.partition_point(|h| h.start < selection.end);
            let same = hits.get(i).is_some_and(|h| h == selection);
            (i + same as usize) % hits.len()
        }
        Step::Prev => hits.partition_point(|h| h.start < selection.start).checked_sub(1).unwrap_or(hits.len() - 1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranges(q: &str, o: Options, text: &str) -> Vec<Range<usize>> {
        Query::new(q, &o).unwrap().unwrap().ranges(text)
    }

    #[test]
    fn normal_takes_signs_literally() {
        assert_eq!(ranges("a.b(", Options::default(), "axb( A.B("), [5..9]);
        assert_eq!(ranges("a.b(", Options { match_case: true, ..Default::default() }, "A.B("), Vec::<std::ops::Range<usize>>::new());
    }

    #[test]
    fn whole_word_works_next_to_signs() {
        let o = Options { whole_word: true, ..Default::default() };
        assert_eq!(ranges("kopi", o.clone(), "kopi kopinya (kopi)"), [0..4, 14..18]);
        assert_eq!(ranges("f(", o, "f( af("), [0..2]);
    }

    #[test]
    fn extended_knows_line_ends_and_tabs() {
        let o = Options { mode: Mode::Extended, ..Default::default() };
        assert_eq!(ranges(r"a\r\nb", o.clone(), "a\nb"), [0..3]);
        assert_eq!(ranges(r"\x41\t", o, "A\t"), [0..2]);
        assert_eq!(unescape(r"C:\\new\q"), r"C:\new\q");
    }

    #[test]
    fn regex_groups_come_back_in_the_replacement() {
        let o = Options { mode: Mode::Regex, ..Default::default() };
        let q = Query::new(r"(\w+)=(\w+)", &o).unwrap().unwrap();
        assert_eq!(q.replace_all("a=1\nb=2", &Replacement::new(r"$2x:\1", o.mode)), ("1x:a\n2x:b".into(), 2));
        assert_eq!(q.replace_at("a=1 b=2", &(4..7), &Replacement::new("$1", o.mode)).as_deref(), Some("b"));
        assert_eq!(q.replace_at("a=1 b=2", &(3..7), &Replacement::new("$1", o.mode)), None);
        let start = Query::new("^", &o).unwrap().unwrap();
        assert_eq!(start.replace_all("a\nb", &Replacement::new("> ", o.mode)).0, "> a\n> b");
    }

    #[test]
    fn a_bad_pattern_is_told() {
        let o = Options { mode: Mode::Regex, ..Default::default() };
        assert!(Query::new("(a", &o).unwrap_err().starts_with("Pola belum benar: "));
        assert!(Query::new("", &o).unwrap().is_none());
    }

    #[test]
    fn steps_go_round() {
        let hits = [2..4, 6..8];
        assert_eq!(pick(&hits, &(2..4), Step::Next), Some(1));
        assert_eq!(pick(&hits, &(6..8), Step::Next), Some(0));
        assert_eq!(pick(&hits, &(2..4), Step::Prev), Some(1));
        assert_eq!(pick(&hits, &(5..5), Step::Here), Some(1));
        assert_eq!(pick(&hits, &(9..9), Step::Here), Some(0));
        // an empty match (`^`) is stepped over, not stayed on
        assert_eq!(pick(&[0..0, 2..2], &(0..0), Step::Next), Some(1));
        assert_eq!(pick(&[], &(0..0), Step::Next), None);
    }

    #[test]
    fn a_dollar_that_names_no_group_stays() {
        let o = Options { mode: Mode::Regex, ..Default::default() };
        let q = Query::new("(harga)", &o).unwrap().unwrap();
        let with = |t: &str| q.replace_all("harga", &Replacement::new(t, Mode::Regex)).0;
        assert_eq!(with("Rp$total $5 $$ [$1]"), "Rp$total $5 $ [harga]");
    }
}
