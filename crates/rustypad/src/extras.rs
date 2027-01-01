//! Pure logic behind the smaller helpers: lists taken out of a text, dates, quick texts, counting, and what the veil hides.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

/// A list made from the whole text (or the selection), for a tab of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Extract {
    Emails,
    Links,
    Phones,
    Doubles,
    Tally,
}

impl Extract {
    pub const ALL: [Extract; 5] = [Extract::Emails, Extract::Links, Extract::Phones, Extract::Doubles, Extract::Tally];

    pub fn label(self) -> &'static str {
        match self {
            Extract::Emails => "Ambil semua email",
            Extract::Links => "Ambil semua tautan",
            Extract::Phones => "Ambil semua nomor HP",
            Extract::Doubles => "Ambil baris yang dobel",
            Extract::Tally => "Hitung baris yang sama",
        }
    }

    /// The name of the tab it fills.
    pub fn title(self) -> &'static str {
        match self {
            Extract::Emails => "Daftar email",
            Extract::Links => "Daftar tautan",
            Extract::Phones => "Daftar nomor HP",
            Extract::Doubles => "Baris dobel",
            Extract::Tally => "Jumlah baris sama",
        }
    }

    /// Each thing once, in the order of the text.
    pub fn run(self, text: &str) -> Vec<String> {
        static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)+").unwrap());
        static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"https?://[^\s<>"'|]+"#).unwrap());
        static PHONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\+?62|\b0)[ \-]?8[0-9](?:[ \-]?[0-9]){6,10}\b").unwrap());
        match self {
            Extract::Emails => once(EMAIL.find_iter(text).map(|m| m.as_str().to_string()), |s| s.to_lowercase()),
            Extract::Links => once(LINK.find_iter(text).map(|m| m.as_str().trim_end_matches(['.', ',', ')', ';']).to_string()), str::to_string),
            Extract::Phones => once(PHONE.find_iter(text).map(|m| m.as_str().to_string()), |s| {
                let digits: String = s.chars().filter(char::is_ascii_digit).collect();
                digits.strip_prefix("62").or(digits.strip_prefix('0')).unwrap_or(&digits).to_string()
            }),
            Extract::Doubles => tally(text).into_iter().filter(|(_, n)| *n > 1).map(|(line, _)| line.to_string()).collect(),
            Extract::Tally => {
                let mut all = tally(text);
                all.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
                all.into_iter().map(|(line, n)| format!("{n}\t{line}")).collect()
            }
        }
    }
}

fn once(all: impl Iterator<Item = String>, key: impl Fn(&str) -> String) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    all.filter(|s| seen.insert(key(s))).collect()
}

fn tally(text: &str) -> Vec<(&str, usize)> {
    let (mut at, mut all) = (HashMap::new(), Vec::<(&str, usize)>::new());
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let i = *at.entry(line).or_insert_with(|| {
            all.push((line, 0));
            all.len() - 1
        });
        all[i].1 += 1;
    }
    all
}

// ---- dates and quick texts -----------------------------------------------------------------------------------------

const DAYS: [&str; 7] = ["Kamis", "Jumat", "Sabtu", "Minggu", "Senin", "Selasa", "Rabu"];
const MONTHS: [&str; 12] =
    ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];

/// A moment (milliseconds since 1970, and the minutes the local clock is ahead) as people write it.
pub struct Moment {
    pub day: &'static str,
    /// "1 Januari 2027"
    pub date: String,
    /// "14.05"
    pub time: String,
}

pub fn moment(at: u64, offset: i64) -> Moment {
    let minutes = (at / 60_000) as i64 + offset;
    let (days, minute) = (minutes.div_euclid(1440), minutes.rem_euclid(1440));
    // civil date from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let year = yoe + era * 400 + i64::from(month <= 2);
    Moment {
        day: DAYS[days.rem_euclid(7) as usize],
        date: format!("{day} {} {year}", MONTHS[month as usize - 1]),
        time: format!("{:02}.{:02}", minute / 60, minute % 60),
    }
}

/// Fills in `{tanggal}`, `{jam}`, `{hari}` and `{salinan}`.
pub fn fill_in(text: &str, now: &Moment, clipboard: &str) -> String {
    // (the clipboard last: what it holds is not looked through)
    text.replace("{tanggal}", &now.date).replace("{jam}", &now.time).replace("{hari}", now.day).replace("{salinan}", clipboard)
}

// ---- counting ------------------------------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub struct Stats {
    pub words: usize,
    pub letters: usize,
    pub lines: usize,
    /// Lines with something on them.
    pub filled: usize,
    /// Minutes to read it aloud in one's head, at 200 words a minute.
    pub minutes: usize,
}

pub fn stats(text: &str) -> Stats {
    let words = text.split_whitespace().count();
    Stats {
        words,
        letters: text.chars().filter(|c| *c != '\n').count(),
        lines: text.split('\n').count(),
        filled: text.lines().filter(|l| !l.trim().is_empty()).count(),
        minutes: words.div_ceil(200),
    }
}

// ---- the veil ------------------------------------------------------------------------------------------------------

/// What is left of `range` without the parts in `hidden`, which are in order.
pub fn outside(range: Range<usize>, hidden: &[Range<usize>]) -> Vec<Range<usize>> {
    let (mut from, mut left) = (range.start, Vec::new());
    for h in &hidden[hidden.partition_point(|h| h.end <= range.start)..] {
        if h.start >= range.end {
            break;
        }
        if h.start > from {
            left.push(from..h.start);
        }
        from = from.max(h.end);
    }
    if from < range.end {
        left.push(from..range.end);
    }
    left
}

/// The parts that are secret: what follows an account's name on its line, and what stands after a label such as
/// "Password:". At most `most` of them.
pub fn secrets(text: &str, most: usize) -> Vec<Range<usize>> {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)\b(?:password|passwd|pass|pwd|sandi|kata sandi|pin|token|secret|api[ _\-]?key|key|otp|2fa|cookie)["']?\s*[:=]\s*"#).unwrap()
    });
    let (mut found, mut start) = (Vec::new(), 0);
    for line in text.split('\n') {
        if found.len() >= most {
            break;
        }
        let from = match line.find(['|', '\t', ';']) {
            Some(i) => Some(i + 1),
            None => LABEL.find(line).map(|m| m.end()).or_else(|| line.find(':').filter(|i| line[..*i].contains('@')).map(|i| i + 1)),
        };
        if let Some(from) = from {
            // a remark that only says how the account is doing ("//mati") stays readable
            let says = crate::notes::comment_at(line, "//").filter(|at| {
                *at >= from && matches!(crate::notes::kind(line, "//"), crate::notes::Kind::Marked(_)) && !line[*at..].contains(['|', ':', '=', '@'])
            });
            let rest = &line[from..says.unwrap_or(line.len())];
            let head = rest.len() - rest.trim_start().len();
            let end = from + rest.trim_end().len();
            if from + head < end {
                found.push(start + from + head..start + end);
            }
        }
        start += line.len() + 1;
    }
    found
}

#[cfg(any(windows, test))]
/// A random password of 16 characters. Left out: letters and digits that look alike, and the signs that part columns.
pub fn password(mut fill: impl FnMut(&mut [u8]) -> bool) -> Option<String> {
    const FROM: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    // (the bytes over the last full round would favour the first letters)
    let fair = 256 - 256 % FROM.len();
    for _ in 0..200 {
        let mut bytes = [0u8; 64];
        if !fill(&mut bytes) {
            return None;
        }
        let new: String = bytes.iter().filter(|b| (**b as usize) < fair).take(16).map(|b| FROM[*b as usize % FROM.len()] as char).collect();
        let has = |kind: fn(&char) -> bool| new.chars().any(|c| kind(&c));
        if new.len() == 16 && has(char::is_ascii_digit) && has(char::is_ascii_lowercase) && has(char::is_ascii_uppercase) {
            return Some(new);
        }
    }
    None
}

/// The text as a page that opens the browser's print window.
pub fn page(title: &str, text: &str) -> String {
    let safe = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        "<!doctype html><html lang=\"id\"><meta charset=\"utf-8\"><title>{}</title><style>@page{{margin:16mm}}body{{margin:0;color:#000;background:#fff}}pre{{margin:0;font:10.5pt/1.5 Consolas,monospace;white-space:pre-wrap;overflow-wrap:anywhere;tab-size:4}}</style><pre>\n{}</pre><script>onload=()=>print()</script></html>",
        safe(title),
        safe(text)
    )
}

/// The text with its secrets as dots.
pub fn cover(text: &str) -> String {
    let mut out = text.to_string();
    for r in secrets(text, usize::MAX).into_iter().rev() {
        out.replace_range(r, "••••••");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_and_pages() {
        let mut n = 7u8;
        let new = super::password(|b| {
            b.iter_mut().for_each(|b| {
                n = n.wrapping_mul(73).wrapping_add(41);
                *b = n;
            });
            true
        })
        .unwrap();
        assert!(new.len() == 16 && !new.contains(['0', 'O', 'l', 'I', '1', '|', ':']), "{new}");
        assert_eq!(super::password(|_| false), None);
        assert!(super::page("a", "<script>&").contains("&lt;script&gt;&amp;"));
    }

    #[test]
    fn lists_hold_each_thing_once() {
        let text = "A@x.id|1\na@x.id|2\nb.c@y.co.id, https://x.id/a?b=1).\n0812-3456-7890 dan +62 812 3456 7890\nhttps://x.id/a?b=1";
        assert_eq!(Extract::Emails.run(text), ["A@x.id", "b.c@y.co.id"]);
        assert_eq!(Extract::Links.run(text), ["https://x.id/a?b=1"]);
        assert_eq!(Extract::Phones.run(text), ["0812-3456-7890"]);
        assert_eq!(Extract::Doubles.run("a\nb\n a \n\nc"), ["a"]);
        assert_eq!(Extract::Tally.run("b\na\na"), ["2\ta", "1\tb"]);
    }

    #[test]
    fn a_moment_is_in_local_words() {
        // 2026-12-31 18:30 UTC is the new year in Jakarta already
        let m = moment(1_798_741_800_000, 420);
        assert_eq!((m.day, m.date.as_str(), m.time.as_str()), ("Jumat", "1 Januari 2027", "01.30"));
        assert_eq!(moment(951_782_400_000, 0).date, "29 Februari 2000");
        assert_eq!(fill_in("{hari}, {tanggal} {jam}: {salinan}", &m, "{jam}"), "Jumat, 1 Januari 2027 01.30: {jam}");
    }

    #[test]
    fn a_status_colours_around_what_is_secret() {
        assert_eq!(outside(0..20, &[5..8, 12..15]), [0..5, 8..12, 15..20]);
        assert_eq!(outside(6..14, &[0..2, 5..8, 12..15, 30..31]), [8..12]);
        assert!(outside(5..8, &[4..9]).is_empty());
        assert_eq!(outside(3..4, &[]), [3..4]);
        let line = "andi@contoh.id|melati-27 //mati";
        let shown: String = outside(0..line.len(), &secrets(line, usize::MAX)).into_iter().map(|r| &line[r]).collect();
        assert!(!shown.contains("melati") && shown.contains("//mati"), "{shown}");
    }

    #[test]
    fn the_veil_covers_what_is_secret() {
        let hidden = |t: &str| secrets(t, 9).into_iter().map(|r| t[r].to_string()).collect::<Vec<_>>();
        assert_eq!(hidden("a@x.id|rahasia|aktif\nhalo semua\nb@x.id:satu dua "), ["rahasia|aktif", "satu dua"]);
        assert_eq!(hidden("Email: a@x.id\nPassword: p4ss\nAPI_KEY=abc"), ["p4ss", "abc"]);
        assert_eq!(cover("a@x.id|1|2\nPIN: 99"), "a@x.id|••••••\nPIN: ••••••");
        assert_eq!(hidden("a@x.id|p4ss //sudah digunakan\na@x.id|p4ss //mati, baru: p5ss\na@x.id|p4ss //punya Budi"), ["p4ss", "p4ss //mati, baru: p5ss", "p4ss //punya Budi"]);
        assert_eq!(hidden("jam 10:30\na|\n"), Vec::<String>::new());
    }

    #[test]
    fn words_are_counted() {
        assert_eq!(stats("satu dua\n\ntiga"), Stats { words: 3, letters: 12, lines: 3, filled: 2, minutes: 1 });
    }
}
