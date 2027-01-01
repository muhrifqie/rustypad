//! Picking lines out of a text: by what they contain and by the status their comment gives them.

use crate::find::Query;
use crate::notes::{self, Kind};

#[derive(Clone, Debug, Default)]
pub struct LineFilter {
    pub query: Option<Query>,
    /// The lines the query does not match.
    pub invert: bool,
    pub kind: Option<Kind>,
}

impl LineFilter {
    /// It asks for something: else every line would pass.
    pub fn is_set(&self) -> bool {
        self.query.is_some() || self.kind.is_some()
    }

    fn passes(&self, line: &str, sign: Option<&str>) -> bool {
        !line.trim().is_empty()
            && self.query.as_ref().is_none_or(|q| q.matches(line) != self.invert)
            && self.kind.is_none_or(|kind| sign.is_some_and(|sign| notes::kind(line, sign) == kind))
    }

    /// The lines that pass, without the blank ones.
    pub fn pick<'a>(&self, text: &'a str, sign: Option<&str>) -> Vec<&'a str> {
        if !self.is_set() { Vec::new() } else { text.split('\n').filter(|line| self.passes(line, sign)).collect() }
    }

    /// The text without the lines that pass, and how many went.
    pub fn without(&self, text: &str, sign: Option<&str>) -> (String, usize) {
        let all = text.split('\n').count();
        let kept: Vec<&str> = text.split('\n').filter(|line| !self.is_set() || !self.passes(line, sign)).collect();
        (kept.join("\n"), all - kept.len())
    }
}

#[cfg(test)]
mod tests {
    use super::LineFilter;
    use crate::find::{Options, Query};
    use crate::notes::{Kind, Status};

    const TEXT: &str = "// akun\nsatu|a //digunakan\n\ndua|b\ntiga|a";

    fn filter(text: &str, invert: bool, kind: Option<Kind>) -> LineFilter {
        LineFilter { query: Query::new(text, &Options::default()).unwrap(), invert, kind }
    }

    #[test]
    fn picks_by_word_and_by_status() {
        let sign = Some("//");
        assert_eq!(filter("|a", false, None).pick(TEXT, sign), ["satu|a //digunakan", "tiga|a"]);
        assert_eq!(filter("|a", true, None).pick(TEXT, sign), ["// akun", "dua|b"]);
        assert_eq!(filter("", false, Some(Kind::Open)).pick(TEXT, sign), ["dua|b", "tiga|a"]);
        assert_eq!(filter("|a", false, Some(Kind::Open)).pick(TEXT, sign), ["tiga|a"]);
        assert!(filter("", false, None).pick(TEXT, sign).is_empty());
    }

    #[test]
    fn removes_them_and_nothing_else() {
        let (left, n) = filter("", false, Some(Kind::Marked(Status::Used))).without(TEXT, Some("//"));
        assert_eq!((left.as_str(), n), ("// akun\n\ndua|b\ntiga|a", 1));
        assert_eq!(filter("", true, None).without(TEXT, None), (TEXT.to_string(), 0));
    }
}
