//! Sums written in a text: "kopi 2 x 15.000 =" gets its result. Numbers are Indonesian: dots for thousands, a comma for
//! decimals.

const DEEPEST: usize = 32;
const LONGEST: usize = 400;

/// A sum in a line: where it ends, and what comes out.
#[derive(Debug, PartialEq)]
pub struct Found {
    pub end: usize,
    pub result: String,
}

/// The line with its result behind "=", in place of an older one.
pub fn solve(line: &str) -> Option<String> {
    let found = find(line)?;
    Some(format!("{} = {}", line[..found.end].trim_end(), found.result))
}

/// Without an "=" behind it, a sum needs spaces around its signs: dates and phone numbers have dashes too.
pub fn find(line: &str) -> Option<Found> {
    if line.len() > LONGEST {
        return None;
    }
    let (body, asked) = match line.rsplit_once('=') {
        Some((body, old)) if old.trim().is_empty() || amount(old.trim()).is_some() => (body, true),
        _ => (line, false),
    };
    let body = body.trim_end();
    let mut before = ' ';
    for (at, c) in body.char_indices() {
        let starts = !before.is_alphanumeric() && !matches!(before, '.' | ',') && (c.is_ascii_digit() || matches!(c, '(' | '-' | 'R' | 'r'));
        before = c;
        if !starts {
            continue;
        }
        let part = &body[at..];
        let mut reader = Reader { left: part, signs: 0, tight: false, rupiah: false };
        if let Some(value) = reader.sum(0)
            && reader.left.trim().is_empty()
            && reader.signs > 0
            && (asked || !reader.tight)
            && value.n.is_finite()
        {
            let result = write(value.n);
            return Some(Found { end: body.len(), result: if reader.rupiah { rupiah(result) } else { result } });
        }
    }
    None
}

fn rupiah(n: String) -> String {
    match n.strip_prefix('-') {
        Some(n) => format!("-Rp{n}"),
        None => format!("Rp{n}"),
    }
}

/// A whole text that is one number: "Rp1.500.000", "-2,5".
pub fn amount(text: &str) -> Option<f64> {
    let (sign, text) = match text.strip_prefix('-') {
        Some(rest) => (-1., rest),
        None => (1., text),
    };
    let text = text.strip_prefix("Rp").or_else(|| text.strip_prefix("rp")).map_or(text, |t| t.trim_start_matches('.').trim_start());
    number(text).filter(|(_, n)| *n == text.len()).map(|(v, _)| v * sign)
}

/// The number at the start, and its length.
fn number(text: &str) -> Option<(f64, usize)> {
    let mut len = text.bytes().take_while(|b| b.is_ascii_digit() || matches!(b, b'.' | b',')).count();
    len = text[..len].trim_end_matches(['.', ',']).len();
    let digits = &text[..len];
    if !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let grouped = |s: &str, by: char| {
        let mut groups = s.split(by);
        groups.next().is_some_and(|g| (1..=3).contains(&g.len()) && !g.starts_with('0')) && groups.all(|g| g.len() == 3)
    };
    let plain = match (digits.matches('.').count(), digits.matches(',').count()) {
        (0, 0 | 1) => digits.replace(',', "."),
        (0, _) if grouped(digits, ',') => digits.replace(',', ""),
        (1, 0) if !grouped(digits, '.') => digits.to_string(),
        (_, 0) if grouped(digits, '.') => digits.replace('.', ""),
        (_, 1) => {
            let (whole, rest) = digits.split_once(',')?;
            if !grouped(whole, '.') || rest.contains('.') {
                return None;
            }
            format!("{}.{rest}", whole.replace('.', ""))
        }
        _ => return None,
    };
    Some((plain.parse().ok()?, len))
}

fn write(n: f64) -> String {
    let text = format!("{:.4}", n.abs());
    let (whole, rest) = text.split_once('.').unwrap_or((&text, ""));
    let rest = rest.trim_end_matches('0');
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    if !rest.is_empty() {
        out.push(',');
        out.push_str(rest);
    }
    if n < 0. && out != "0" { format!("-{out}") } else { out }
}

#[derive(Clone, Copy)]
struct Value {
    n: f64,
    /// "10%" alone: added or taken away, it is a part of what stands before it.
    percent: bool,
}

struct Reader<'a> {
    left: &'a str,
    signs: usize,
    /// A sign stood against its numbers.
    tight: bool,
    rupiah: bool,
}

impl Reader<'_> {
    fn sign(&mut self, of: &[(char, char)]) -> Option<char> {
        let rest = self.left.trim_start();
        let c = rest.chars().next()?;
        let (_, means) = of.iter().find(|(s, _)| *s == c)?;
        let after = &rest[c.len_utf8()..];
        self.tight |= rest.len() == self.left.len() || !after.starts_with(' ');
        self.signs += 1;
        self.left = after;
        Some(*means)
    }

    fn sum(&mut self, depth: usize) -> Option<Value> {
        let mut value = self.product(depth)?;
        while let Some(sign) = self.sign(&[('+', '+'), ('-', '-'), ('−', '-')]) {
            let next = self.product(depth)?;
            let by = if next.percent && !value.percent { value.n * next.n } else { next.n };
            value = Value { n: if sign == '+' { value.n + by } else { value.n - by }, percent: value.percent && next.percent };
        }
        Some(Value { percent: false, ..value })
    }

    fn product(&mut self, depth: usize) -> Option<Value> {
        let mut value = self.one(depth)?;
        while let Some(sign) = self.sign(&[('*', '*'), ('x', '*'), ('X', '*'), ('×', '*'), ('/', '/'), ('÷', '/')]) {
            let next = self.one(depth)?;
            value = Value { n: if sign == '*' { value.n * next.n } else { value.n / next.n }, percent: false };
        }
        Some(value)
    }

    fn one(&mut self, depth: usize) -> Option<Value> {
        if depth > DEEPEST {
            return None;
        }
        self.left = self.left.trim_start();
        // ("- 5 x 3" is a list, not a number below zero)
        if let Some(rest) = self.left.strip_prefix('-').filter(|r| !r.starts_with(' ')) {
            self.left = rest;
            let v = self.one(depth + 1)?;
            return Some(Value { n: -v.n, ..v });
        }
        if let Some(rest) = self.left.strip_prefix('(') {
            self.left = rest;
            let v = self.sum(depth + 1)?;
            self.left = self.left.trim_start().strip_prefix(')')?;
            return Some(v);
        }
        if let Some(rest) = self.left.strip_prefix("Rp").or_else(|| self.left.strip_prefix("rp")) {
            self.rupiah = true;
            self.left = rest.trim_start_matches('.').trim_start();
        }
        let (n, len) = number(self.left)?;
        self.left = &self.left[len..];
        match self.left.strip_prefix('%') {
            Some(rest) => {
                self.left = rest;
                Some(Value { n: n / 100., percent: true })
            }
            None => Some(Value { n, percent: false }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{amount, find, solve};

    fn result(line: &str) -> Option<String> {
        find(line).map(|f| f.result)
    }

    #[test]
    fn sums_in_a_line() {
        assert_eq!(solve("kopi 2 x 15.000 =").as_deref(), Some("kopi 2 x 15.000 = 30.000"));
        assert_eq!(solve("kopi 3 x 15.000 = 30.000").as_deref(), Some("kopi 3 x 15.000 = 45.000"));
        assert_eq!(solve("Rp1.500.000 - 10%").as_deref(), Some("Rp1.500.000 - 10% = Rp1.350.000"));
        assert_eq!(result("(2 + 3) * 4,5").as_deref(), Some("22,5"));
        assert_eq!(result("10 - 2 - 3").as_deref(), Some("5"));
        assert_eq!(result("10% x 50.000").as_deref(), Some("5.000"));
        assert_eq!(result("1 - 3").as_deref(), Some("-2"));
        assert_eq!(result("2*3=").as_deref(), Some("6"));
        assert_eq!(result("- 5 x 3").as_deref(), Some("15"));
        assert_eq!(result("0.125 x 8").as_deref(), Some("1"));
        assert_eq!(result("10 / 4").as_deref(), Some("2,5"));
    }

    #[test]
    fn what_only_looks_like_a_sum() {
        for line in ["2027-01-01", "0812-3456-7890", "jam 10:30", "halo", "kopi 2", "10 / 0", "a@x.id|12-34", "12 +", "https://a.id/1/2", "x = y", ""] {
            assert_eq!(find(line), None, "{line}");
        }
    }

    #[test]
    fn reads_amounts() {
        assert_eq!(amount("Rp1.500.000"), Some(1_500_000.));
        assert_eq!(amount("Rp. 25.000,50"), Some(25_000.5));
        assert_eq!(amount("1.5"), Some(1.5));
        assert_eq!(amount("1.50.000"), None);
        assert_eq!(amount("12a"), None);
    }

    #[test]
    fn odd_lines_do_no_harm() {
        let deep = "(".repeat(300);
        assert_eq!(find(&deep), None);
        let _ = find(&format!("{}1 + 1", "-".repeat(390)));
    }
}
