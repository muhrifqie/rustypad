//! Comments in text that no highlighter reads: `akun@contoh.com //sudah dipakai`.

use std::ops::Range;

/// Where the comments are. The sign counts only at a line's start or after a space, so a web address has none.
pub fn find(text: &str, sign: &str, most: usize) -> Vec<Range<usize>> {
    let sign = sign.trim_end();
    let mut found = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        let at = line.match_indices(sign).map(|(i, _)| i).find(|i| line[..*i].chars().next_back().is_none_or(char::is_whitespace));
        if let Some(at) = at {
            found.push(start + at..start + line.trim_end().len());
            if found.len() == most {
                break;
            }
        }
        start += line.len() + 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::find;

    #[test]
    fn comments_but_not_addresses() {
        let text = "Teks contoh //Komentar\nhttps://a.com/b\n// satu baris  \nhttps://a.com //mati\nsandi//x\n";
        let found: Vec<&str> = find(text, "//", 99).into_iter().map(|r| &text[r]).collect();
        assert_eq!(found, ["//Komentar", "// satu baris", "//mati"]);
        assert_eq!(find(text, "//", 2).len(), 2);
        assert_eq!(find("a=1 ; catatan", ";", 9), [4..13]);
    }
}
