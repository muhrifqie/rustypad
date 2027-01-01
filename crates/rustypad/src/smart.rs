//! What a text could be used for: looked at a moment after typing stops, and offered as buttons under it.

use crate::notes::Kind;
use crate::{accounts, columns};

/// Longer texts are not looked through.
pub const LONGEST: usize = 4_000_000;
const COLUMNS_SHOWN: usize = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    pub separator: Option<char>,
    pub titles: Option<Vec<String>>,
    pub doubles: usize,
    /// Accounts without a status.
    pub free: usize,
    /// JSON that is all on one line.
    pub json: bool,
}

pub fn look(text: &str, sign: Option<&str>) -> Findings {
    let separator = columns::guess(text, sign).filter(|_| sign.is_some());
    let rows = separator.map(|s| columns::rows(text, s, sign)).unwrap_or_default();
    let wide = rows.iter().filter(|r| r.cells.len() > 1).count();
    // prose has commas and colons too: nearly every line has to be a row
    let table = wide >= 2 && wide * 10 >= rows.len() * 8;
    let titles = (table && columns::has_titles(&rows)).then(|| rows[0].cells.clone());
    let free = match sign {
        Some(sign) => free(text, sign).count(),
        None => 0,
    };
    let start = text.trim_start();
    let json = start.starts_with(['{', '[']) && start.trim_end().lines().count() == 1 && start.len() > 40 && serde_json::from_str::<serde::de::IgnoredAny>(start).is_ok();
    Findings { separator: separator.filter(|_| table), titles, doubles: accounts::doubles(&[text.to_string()]).len(), free, json }
}

/// The rows of accounts that no comment marks yet.
pub fn free<'a>(text: &'a str, sign: &'a str) -> impl Iterator<Item = (usize, &'a str)> {
    text.split('\n').enumerate().filter(move |(_, line)| {
        crate::notes::kind(line, sign) == Kind::Open && line.contains('@') && accounts::name_in(line).is_some()
    })
}

/// A row's cells with their names: the table's own titles, or what an account's first two cells usually are.
pub fn cells(line: &str, found: &Findings, sign: Option<&str>) -> Vec<(String, String)> {
    let Some(separator) = found.separator.or_else(|| line.contains('|').then_some('|')) else { return Vec::new() };
    let Some(row) = columns::rows(line, separator, sign).into_iter().next().filter(|r| r.cells.len() > 1) else { return Vec::new() };
    if found.titles.as_ref() == Some(&row.cells) {
        return Vec::new();
    }
    let account = row.cells[0].contains('@');
    let name = |i: usize| match &found.titles {
        Some(titles) => titles.get(i).filter(|t| !t.is_empty()).cloned(),
        None if account => ["Email", "Password"].get(i).map(|n| n.to_string()),
        None => None,
    };
    let named = row.cells.into_iter().enumerate().filter(|(_, c)| !c.is_empty());
    named.filter_map(|(i, cell)| Some((name(i)?, cell))).take(COLUMNS_SHOWN).collect()
}

/// An account as it is sent to someone: "Email: …" and so on, one to a line.
pub fn message(line: &str, found: &Findings, sign: &str) -> String {
    let Some(separator) = found.separator.or_else(|| line.contains('|').then_some('|')) else { return line.trim().to_string() };
    let Some(row) = columns::rows(line, separator, Some(sign)).into_iter().next() else { return line.trim().to_string() };
    let name = |i: usize| match &found.titles {
        Some(titles) => titles.get(i).cloned().unwrap_or_default(),
        None => ["Email", "Password"].get(i).map(|n| n.to_string()).unwrap_or_default(),
    };
    let lines = row.cells.iter().enumerate().filter(|(_, c)| !c.is_empty());
    lines.map(|(i, c)| if name(i).is_empty() { c.clone() } else { format!("{}: {c}", name(i)) }).collect::<Vec<_>>().join("\n")
}

/// The web address at or after the caret's place in its line, otherwise the first.
pub fn link(line: &str, at: usize) -> Option<&str> {
    let mut best = None;
    for (start, _) in line.match_indices("http") {
        let rest = &line[start..];
        if !(rest.starts_with("http://") || rest.starts_with("https://")) {
            continue;
        }
        let end = rest.find(|c: char| c.is_whitespace() || c.is_control() || "|\"'<>`".contains(c)).unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(['.', ',', ';', ')', ']', '}']);
        if host(url).is_empty() {
            continue;
        }
        if best.is_none() || at >= start {
            best = Some(url);
        }
    }
    best
}

pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let place = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    // what stands before an @ is a user name, and can pose as the site
    place.rsplit('@').next().unwrap_or(place)
}

/// "Rp1.500.000", "25000".
fn amount(text: &str) -> Option<u64> {
    let digits = text.trim_start_matches("Rp").trim_start_matches('.').trim();
    let groups: Vec<&str> = digits.split('.').collect();
    let grouped = groups.len() == 1 || (groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3));
    let good = grouped && groups.iter().all(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit()));
    if good { groups.concat().parse().ok() } else { None }
}

/// The amount a line ends with: "kopi 25.000", "2 x 300 = 600". A bare number could be a year or a phone number.
fn last_amount(line: &str) -> Option<u64> {
    if line.contains(['|', '@']) {
        return None;
    }
    let (before, last) = match line.rsplit_once('=') {
        Some((_, last)) => ("=", last.trim()),
        None => line.rsplit_once(char::is_whitespace)?,
    };
    let sure = before == "=" || last.starts_with("Rp") || last.contains('.') || before.trim_end().ends_with("Rp");
    amount(last).filter(|_| sure)
}

/// The sum of selected lines that all are, or end with, an amount.
pub fn sum(text: &str) -> Option<(usize, u64)> {
    let mut count = 0;
    let mut total = 0u64;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        total = total.checked_add(amount(line).or_else(|| last_amount(line))?)?;
        count += 1;
    }
    (count > 1).then_some((count, total))
}

pub fn ago(at: u64, now: u64, offset: i64) -> String {
    match now.saturating_sub(at) / 60_000 {
        0 => "baru saja".into(),
        n @ 1..60 => format!("{n} menit lalu"),
        n @ 60..1440 => format!("{} jam lalu", n / 60),
        _ => crate::history::when(at, now, offset),
    }
}

#[cfg(test)]
mod tests {
    use super::{Findings, cells, host, link, look, message, sum};

    const LIST: &str = "Email|Password|Akses\nsatu@contoh.com|abc|contoh.com\ndua@contoh.com|def|contoh.com //digunakan\n";

    #[test]
    fn a_list_of_accounts() {
        let found = look(LIST, Some("//"));
        assert_eq!((found.separator, found.free, found.doubles), (Some('|'), 1, 0));
        let line = LIST.lines().nth(1).unwrap();
        assert_eq!(message(line, &found, "//"), "Email: satu@contoh.com\nPassword: abc\nAkses: contoh.com");
        assert_eq!(cells(line, &found, Some("//"))[1], ("Password".into(), "abc".into()));
        assert!(cells("halo, apa kabar", &Findings::default(), Some("//")).is_empty());
    }

    #[test]
    fn links_and_sums() {
        assert_eq!(link("lihat https://contoh.com/a, ya", 0), Some("https://contoh.com/a"));
        assert_eq!(host("https://bank.com@jahat.com/x"), "jahat.com");
        assert_eq!(sum("Rp1.500.000\n25000\n"), Some((2, 1_525_000)));
        assert_eq!(sum("1.5\n2"), None);
        assert_eq!(sum("kopi 25.000\n- gula Rp 5000\n2 x 300 = 600"), Some((3, 30_600)));
        assert_eq!(sum("Budi 08123456789\nAni 08123456780"), None);
        assert_eq!(sum("a@contoh.com|12.000\nb@contoh.com|12.000"), None);
    }
}
