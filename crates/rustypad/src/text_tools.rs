//! Pure logic of the text commands. Text uses '\n' line ends; offsets are byte offsets on char boundaries.

use std::{cmp::Ordering, collections::HashSet, ops::Range};

/// Replace `range` by `text`, then select `select` (offsets in the new document).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub select: Range<usize>,
}

macro_rules! tools {
    ($($name:ident $label:literal,)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        pub enum Tool { $($name),* }
        impl Tool {
            pub const ALL: &[Tool] = &[$(Tool::$name),*];
            pub fn label(self) -> &'static str {
                match self { $(Tool::$name => $label),* }
            }
        }
    };
}

tools! {
    Duplicate "Gandakan baris / pilihan",
    DeleteLine "Hapus baris",
    MoveUp "Pindahkan baris ke atas",
    MoveDown "Pindahkan baris ke bawah",
    JoinLines "Gabungkan baris",
    Calculate "Hitung",
    SortAsc "Urutkan baris A-Z",
    SortDesc "Urutkan baris Z-A",
    RemoveDuplicates "Hapus baris ganda",
    RemoveEmpty "Hapus baris kosong",
    TrimTrailing "Hapus spasi di akhir baris",
    ReverseLines "Balik urutan baris",
    ShuffleLines "Acak urutan baris",
    TrimBoth "Hapus spasi di awal dan akhir baris",
    NumberLines "Beri nomor tiap baris",
    FirstColumn "Sisakan kolom pertama",
    ColonToPipe "Pemisah : jadi |",
    PipeToTab "Pemisah | jadi kolom Excel",
    TabToPipe "Kolom Excel jadi pemisah |",
    Upper "HURUF BESAR",
    Lower "huruf kecil",
    Title "Huruf Besar Tiap Kata",
    TabsToSpaces "Tab awal baris jadi 4 spasi",
    SpacesToTabs "4 spasi awal baris jadi tab",
    JsonFormat "Rapikan JSON",
    JsonMinify "Padatkan JSON",
    Base64Encode "Encode Base64",
    Base64Decode "Decode Base64",
    UrlEncode "Encode URL",
    UrlDecode "Decode URL",
}

const BLANK: [char; 2] = [' ', '\t'];
const TAB: usize = 4;
// Indentation of deeply nested JSON grows quadratically, so the output needs a ceiling.
const MAX_JSON_OUTPUT: usize = 512 << 20;

/// `None`: nothing to change. `Err`: message for the user.
pub fn run(tool: Tool, text: &str, selection: Range<usize>) -> Result<Option<Edit>, String> {
    Ok(match tool {
        Tool::Duplicate => Some(duplicate(text, selection)),
        Tool::DeleteLine => remove_lines(text, lines_at(text, &selection)),
        Tool::MoveUp => move_up(text, selection),
        Tool::MoveDown => move_down(text, selection),
        Tool::JoinLines => join_lines(text, selection),
        Tool::Calculate => calculate(text, selection)?,
        Tool::SortAsc => each_lines(text, selection, |lines| lines.sort_by(|a, b| natural_cmp(a, b))),
        Tool::SortDesc => each_lines(text, selection, |lines| lines.sort_by(|a, b| natural_cmp(b, a))),
        Tool::RemoveDuplicates => each_lines(text, selection, |lines| {
            let mut seen = HashSet::with_capacity(lines.len());
            lines.retain(|line| seen.insert(*line));
        }),
        Tool::RemoveEmpty => each_lines(text, selection, |lines| lines.retain(|line| !is_blank(line))),
        Tool::TrimTrailing => each_lines(text, selection, |lines| {
            lines.iter_mut().for_each(|line| *line = line.trim_end_matches(BLANK));
        }),
        Tool::ReverseLines => each_lines(text, selection, |lines| lines.reverse()),
        Tool::ShuffleLines => each_lines(text, selection, shuffle),
        Tool::TrimBoth => each_lines(text, selection, |lines| lines.iter_mut().for_each(|line| *line = line.trim_matches(BLANK))),
        Tool::NumberLines => {
            let mut n = 0;
            rewrite_lines(text, selection, |line| {
                n += 1;
                format!("{n}. {line}")
            })
        }
        Tool::FirstColumn => each_lines(text, selection, |lines| {
            lines.iter_mut().for_each(|line| *line = separator(line).map_or(*line, |i| line[..i].trim_end_matches(BLANK)));
        }),
        // (only on lines about an account: a time or a link has colons too)
        Tool::ColonToPipe => rewrite_lines(text, selection, |line| match line.find(':') {
            Some(i) if line[..i].contains('@') => line.replace(':', "|"),
            _ => line.to_owned(),
        }),
        Tool::PipeToTab => rewrite_lines(text, selection, |line| line.split('|').map(|cell| cell.trim_matches(BLANK)).collect::<Vec<_>>().join("\t")),
        Tool::TabToPipe => rewrite_lines(text, selection, |line| line.replace('\t', "|")),
        Tool::Upper => change_case(text, selection, str::to_uppercase)?,
        Tool::Lower => change_case(text, selection, str::to_lowercase)?,
        Tool::Title => change_case(text, selection, title_case)?,
        Tool::TabsToSpaces => reindent(text, selection, |out, width| push_spaces(out, width)),
        Tool::SpacesToTabs => reindent(text, selection, |out, width| {
            out.extend(std::iter::repeat_n('\t', width / TAB));
            push_spaces(out, width % TAB);
        }),
        Tool::JsonFormat => json(text, selection, true)?,
        Tool::JsonMinify => json(text, selection, false)?,
        Tool::Base64Encode => convert(text, selection, |s| Ok(base64_encode(s.as_bytes())))?,
        Tool::Base64Decode => convert(text, selection, base64_decode)?,
        Tool::UrlEncode => convert(text, selection, |s| Ok(url_encode(s)))?,
        Tool::UrlDecode => convert(text, selection, url_decode)?,
    })
}

/// Comments at the smallest indent and skips blank lines; uncomments when every other line is commented.
pub fn toggle_comment(text: &str, selection: Range<usize>, prefix: &str) -> Option<Edit> {
    let prefix = prefix.trim();
    let range = lines_at(text, &selection);
    let block = &text[range.clone()];
    let indent = block.split('\n').filter(|line| !is_blank(line)).map(indent_len).min()?;
    if prefix.is_empty() {
        return None;
    }
    // A word prefix such as REM must not match the start of REMOVE.
    let word = prefix.ends_with(char::is_alphanumeric);
    let body = |line: &str| -> Option<usize> {
        let rest = line[indent_len(line)..].strip_prefix(prefix)?;
        (!word || !rest.starts_with(char::is_alphanumeric)).then(|| line.len() - rest.strip_prefix(' ').unwrap_or(rest).len())
    };
    let uncomment = block.split('\n').all(|line| is_blank(line) || body(line).is_some());
    let mut new = String::with_capacity(block.len() + block.len() / 8);
    for (i, line) in block.split('\n').enumerate() {
        if i > 0 {
            new.push('\n');
        }
        if is_blank(line) {
            new.push_str(line);
        } else if uncomment {
            new.push_str(&line[..indent_len(line)]);
            new.push_str(&line[body(line)?..]);
        } else {
            new.push_str(&line[..indent]);
            new.push_str(prefix);
            new.push(' ');
            new.push_str(&line[indent..]);
        }
    }
    replace_indented(text, range, new, selection)
}

/// Ticks or clears the boxes of the lines; they get one first.
pub fn toggle_check(text: &str, selection: Range<usize>) -> Option<Edit> {
    let range = lines_at(text, &selection);
    let new = crate::checks::toggle(&text[range.clone()]);
    replace_indented(text, range, new, selection)
}

fn calculate(text: &str, selection: Range<usize>) -> Result<Option<Edit>, String> {
    let range = lines_at(text, &selection);
    let lines: Vec<(&str, Option<String>)> = text[range.clone()].split('\n').map(|l| (l, crate::calc::solve(l))).collect();
    if lines.iter().all(|(_, solved)| solved.is_none()) {
        return Err("Tidak ada hitungan di baris ini. Contoh: kopi 2 x 15.000".into());
    }
    let new = lines.into_iter().map(|(line, solved)| solved.unwrap_or_else(|| line.to_owned())).collect::<Vec<_>>().join("\n");
    let end = range.start + new.len();
    let select = if selection.is_empty() { end..end } else { range.start..end };
    Ok(replace(text, range, new, select))
}

// ---- Ranges and edits ----

fn is_blank(line: &str) -> bool {
    indent_len(line) == line.len()
}

fn indent_len(line: &str) -> usize {
    line.len() - line.trim_start_matches(BLANK).len()
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |i| at + i)
}

/// The lines the selection touches, without the newline after the last one.
fn lines_at(text: &str, selection: &Range<usize>) -> Range<usize> {
    let end = if !selection.is_empty() && text[..selection.end].ends_with('\n') {
        selection.end - 1
    } else {
        line_end(text, selection.end)
    };
    line_start(text, selection.start)..end
}

fn floor_boundary(text: &str, at: usize) -> usize {
    (0..=at.min(text.len())).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0)
}

/// Builds the edit without the parts that `new` shares with the old text.
pub fn replace(text: &str, range: Range<usize>, mut new: String, select: Range<usize>) -> Option<Edit> {
    let old = &text[range.clone()];
    if old == new {
        return None;
    }
    let same = |pair: &(&u8, &u8)| pair.0 == pair.1;
    let mut head = old.as_bytes().iter().zip(new.as_bytes()).take_while(same).count();
    while !old.is_char_boundary(head) || !new.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = old.as_bytes()[head..].iter().rev().zip(new.as_bytes()[head..].iter().rev()).take_while(same).count();
    while !old.is_char_boundary(old.len() - tail) || !new.is_char_boundary(new.len() - tail) {
        tail -= 1;
    }
    new.truncate(new.len() - tail);
    new.drain(..head);
    Some(Edit { range: range.start + head..range.end - tail, text: new, select })
}

/// For edits that only touch the indent: a caret keeps its distance to the line end.
fn replace_indented(text: &str, range: Range<usize>, new: String, selection: Range<usize>) -> Option<Edit> {
    let end = range.start + new.len();
    let select = if selection.is_empty() {
        let caret = end.saturating_sub(range.end - selection.start).max(range.start);
        caret..caret
    } else {
        range.start..end
    };
    replace(text, range, new, select)
}

// ---- Line tools ----

fn duplicate(text: &str, selection: Range<usize>) -> Edit {
    if !selection.is_empty() {
        let end = selection.end;
        return Edit { range: end..end, text: text[selection.clone()].to_owned(), select: end..end + selection.len() };
    }
    let line = lines_at(text, &selection);
    let caret = selection.start + line.len() + 1;
    Edit { range: line.end..line.end, text: format!("\n{}", &text[line]), select: caret..caret }
}

fn remove_lines(text: &str, lines: Range<usize>) -> Option<Edit> {
    let (range, caret) = if lines.end < text.len() {
        let all = lines.start == 0 && lines.end + 1 == text.len();
        (lines.start..lines.end + usize::from(!all), lines.start)
    } else if lines.start > 0 {
        let before = &text[..lines.start - 1];
        // The empty line after the final newline: removing it would take that newline away.
        if lines.is_empty() && !before.ends_with('\n') {
            return None;
        }
        (lines.start - 1..lines.end, line_start(text, before.len()))
    } else {
        (lines, 0)
    };
    (!range.is_empty()).then(|| Edit { range, text: String::new(), select: caret..caret })
}

// Moves always return an edit, even between equal lines, so the selection keeps travelling.
fn move_up(text: &str, selection: Range<usize>) -> Option<Edit> {
    let lines = lines_at(text, &selection);
    if lines.start == 0 || lines.start == text.len() {
        return None;
    }
    let start = line_start(text, lines.start - 1);
    let shift = lines.start - start;
    let new = format!("{}\n{}", &text[lines.clone()], &text[start..lines.start - 1]);
    Some(Edit { range: start..lines.end, text: new, select: selection.start - shift..selection.end - shift })
}

fn move_down(text: &str, selection: Range<usize>) -> Option<Edit> {
    let lines = lines_at(text, &selection);
    if lines.end + 1 >= text.len() {
        return None;
    }
    let end = line_end(text, lines.end + 1);
    let shift = end - lines.end;
    let new = format!("{}\n{}", &text[lines.end + 1..end], &text[lines.clone()]);
    Some(Edit { range: lines.start..end, text: new, select: selection.start + shift..(selection.end + shift).min(text.len()) })
}

fn join_lines(text: &str, selection: Range<usize>) -> Option<Edit> {
    let mut range = lines_at(text, &selection);
    let single = !text[range.clone()].contains('\n');
    if single {
        if range.end + 1 >= text.len() {
            return None;
        }
        range.end = line_end(text, range.end + 1);
    }
    let mut lines = text[range.clone()].split('\n');
    let mut new = lines.next()?.trim_end_matches(BLANK).to_owned();
    let seam = range.start + new.len();
    for line in lines.map(|line| line.trim_matches(BLANK)).filter(|line| !line.is_empty()) {
        if !new.is_empty() {
            new.push(' ');
        }
        new.push_str(line);
    }
    let select = if single { seam..seam } else { range.start..range.start + new.len() };
    replace(text, range, new, select)
}

/// Runs `change` on the selected lines, or on all lines when nothing is selected.
fn each_lines<'a>(text: &'a str, selection: Range<usize>, change: impl FnOnce(&mut Vec<&'a str>)) -> Option<Edit> {
    let whole = selection.is_empty();
    let range = if whole { 0..text.len() - usize::from(text.ends_with('\n')) } else { lines_at(text, &selection) };
    let mut lines: Vec<&str> = text[range.clone()].split('\n').collect();
    change(&mut lines);
    if lines.is_empty() {
        return remove_lines(text, range);
    }
    let new = lines.join("\n");
    let select = if !whole {
        range.start..range.start + new.len()
    } else {
        let caret = if selection.start > range.end { new.len() + 1 } else { same_place(text, selection.start, &new) };
        caret..caret
    };
    replace(text, range, new, select)
}

/// Gives every selected line, or every line when nothing is selected, another text.
fn rewrite_lines(text: &str, selection: Range<usize>, mut change: impl FnMut(&str) -> String) -> Option<Edit> {
    let range = if selection.is_empty() { 0..text.len() - usize::from(text.ends_with('\n')) } else { lines_at(text, &selection) };
    let new = text[range.clone()].split('\n').map(&mut change).collect::<Vec<_>>().join("\n");
    let select = if selection.is_empty() {
        let caret = if selection.start > range.end { new.len() + 1 } else { same_place(text, selection.start, &new) };
        caret..caret
    } else {
        range.start..range.start + new.len()
    };
    replace(text, range, new, select)
}

/// Where the first column of an account line ends.
fn separator(line: &str) -> Option<usize> {
    line.find(['|', '\t', ';']).or_else(|| line.find(':').filter(|i| line[..*i].contains('@')))
}

fn shuffle(lines: &mut Vec<&str>) {
    use std::hash::{BuildHasher as _, RandomState};
    let random = RandomState::new();
    for i in (1..lines.len()).rev() {
        lines.swap(i, (random.hash_one(i) % (i as u64 + 1)) as usize);
    }
}

/// The offset in `new` with the line number and column that `caret` has in `text`.
fn same_place(text: &str, caret: usize, new: &str) -> usize {
    let start = line_start(text, caret);
    let row = text.as_bytes()[..start].iter().filter(|&&b| b == b'\n').count();
    let new_start = match row {
        0 => 0,
        _ => new.match_indices('\n').nth(row - 1).map_or_else(|| line_start(new, new.len()), |(i, _)| i + 1),
    };
    floor_boundary(new, (new_start + caret - start).min(line_end(new, new_start)))
}

/// Case-insensitive, with digit runs compared by value.
pub fn natural_cmp(mut a: &str, mut b: &str) -> Ordering {
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.len().cmp(&b.len());
        };
        let (order, skip_a, skip_b) = if x.is_ascii_digit() && y.is_ascii_digit() {
            let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
            let (na, nb) = (digits(a), digits(b));
            let (va, vb) = (a[..na].trim_start_matches('0'), b[..nb].trim_start_matches('0'));
            (va.len().cmp(&vb.len()).then_with(|| va.cmp(vb)), na, nb)
        } else if x.is_ascii() && y.is_ascii() {
            (x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase()), 1, 1)
        } else {
            (x.to_lowercase().cmp(y.to_lowercase()), x.len_utf8(), y.len_utf8())
        };
        if order != Ordering::Equal {
            return order;
        }
        (a, b) = (&a[skip_a..], &b[skip_b..]);
    }
}

fn push_spaces(out: &mut String, count: usize) {
    out.extend(std::iter::repeat_n(' ', count));
}

/// Rewrites each indent from its width in columns.
fn reindent(text: &str, selection: Range<usize>, write: impl Fn(&mut String, usize)) -> Option<Edit> {
    let range = lines_at(text, &selection);
    let mut new = String::with_capacity(range.len());
    for (i, line) in text[range.clone()].split('\n').enumerate() {
        if i > 0 {
            new.push('\n');
        }
        let (indent, rest) = line.split_at(indent_len(line));
        write(&mut new, indent.bytes().fold(0, |w, b| if b == b'\t' { (w / TAB + 1) * TAB } else { w + 1 }));
        new.push_str(rest);
    }
    replace_indented(text, range, new, selection)
}

// ---- Case and encoding ----

fn change_case(text: &str, selection: Range<usize>, change: impl Fn(&str) -> String) -> Result<Option<Edit>, String> {
    if !selection.is_empty() {
        return convert(text, selection, |s| Ok(change(s)));
    }
    let caret = selection.start;
    let other = |c: char| !(c.is_alphanumeric() || c == '_' || is_mark(c));
    let start = text[..caret].char_indices().rev().find(|&(_, c)| other(c)).map_or(0, |(i, c)| i + c.len_utf8());
    let end = text[caret..].find(other).map_or(text.len(), |i| caret + i);
    if start == end {
        return Err("Tidak ada kata di posisi kursor. Pilih teksnya dulu.".into());
    }
    let new = change(&text[start..end]);
    let caret = start + floor_boundary(&new, caret - start);
    Ok(replace(text, start..end, new, caret..caret))
}

fn is_mark(c: char) -> bool {
    ('\u{300}'..='\u{36f}').contains(&c)
}

fn title_case(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_word = false;
    for c in text.chars() {
        if in_word {
            out.extend(c.to_lowercase());
        } else {
            out.extend(c.to_uppercase());
        }
        in_word = c.is_alphanumeric() || in_word && (is_mark(c) || matches!(c, '\'' | '’'));
    }
    out
}

fn convert(text: &str, range: Range<usize>, change: impl Fn(&str) -> Result<String, String>) -> Result<Option<Edit>, String> {
    if range.is_empty() {
        return Err("Pilih teksnya dulu.".into());
    }
    let new = change(&text[range.clone()])?;
    let select = range.start..range.start + new.len();
    Ok(replace(text, range, new, select))
}

/// Decoded bytes may hold CRLF, which the editor never stores.
fn decoded_text(bytes: Vec<u8>) -> Result<String, String> {
    let text = String::from_utf8(bytes).map_err(|_| "Hasil decode bukan teks UTF-8.".to_owned())?;
    Ok(if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text })
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = (0..3).fold(0u32, |g, i| g << 8 | u32::from(chunk.get(i).copied().unwrap_or(0)));
        for i in 0..4 {
            out.push(if i <= chunk.len() { BASE64[(group >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

fn base64_decode(text: &str) -> Result<String, String> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3 + 3);
    let (mut group, mut digits, mut pads) = (0u32, 0usize, 0usize);
    for c in text.chars().filter(|c| !c.is_whitespace()) {
        let value = match c {
            'A'..='Z' => c as u32 - 'A' as u32,
            'a'..='z' => c as u32 - 'a' as u32 + 26,
            '0'..='9' => c as u32 - '0' as u32 + 52,
            '+' => 62,
            '/' => 63,
            '=' => {
                pads += 1;
                continue;
            }
            _ => return Err(format!("Bukan Base64: ada karakter '{c}'.")),
        };
        if pads > 0 {
            return Err("Bukan Base64: tanda '=' hanya boleh di akhir.".into());
        }
        group = group << 6 | value;
        digits += 1;
        if digits % 4 == 0 {
            out.extend_from_slice(&group.to_be_bytes()[1..]);
            group = 0;
        }
    }
    let rest = digits % 4;
    if rest == 1 || pads > 0 && (rest == 0 || rest + pads != 4) {
        return Err("Bukan Base64: panjangnya tidak pas, mungkin terpotong.".into());
    }
    if rest > 0 {
        out.extend_from_slice(&(group << (6 * (4 - rest))).to_be_bytes()[1..rest]);
    }
    decoded_text(out)
}

fn url_encode(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len() * 3 / 2);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.extend(['%', HEX[usize::from(b >> 4)] as char, HEX[usize::from(b & 15)] as char]);
        }
    }
    out
}

fn url_decode(text: &str) -> Result<String, String> {
    let bytes = text.as_bytes();
    let hex = |i: usize| bytes.get(i).and_then(|&b| (b as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i]);
            i += 1;
        } else if let (Some(high), Some(low)) = (hex(i + 1), hex(i + 2)) {
            out.push((high << 4 | low) as u8);
            i += 3;
        } else {
            let found: String = text[i..].chars().take(3).collect();
            return Err(format!("Encode URL tidak valid: \"{found}\". Setelah % harus ada 2 digit heksadesimal."));
        }
    }
    decoded_text(out)
}

// ---- JSON ----

fn json(text: &str, selection: Range<usize>, pretty: bool) -> Result<Option<Edit>, String> {
    let space = [' ', '\t', '\n', '\r'];
    let whole = selection.is_empty();
    let scope = if whole { 0..text.len() } else { selection };
    let source = &text[scope.clone()];
    let start = scope.start + source.len() - source.trim_start_matches(space).len();
    let end = start.max(scope.start + source.trim_end_matches(space).len());
    let mut new = reformat_json(text, start..end, pretty).map_err(|(at, message)| {
        let from = line_start(text, at);
        let row = text.as_bytes()[..from].iter().filter(|&&b| b == b'\n').count() + 1;
        let column = text[from..at].chars().count() + 1;
        format!("JSON tidak valid di baris {row}, kolom {column}: {message}.")
    })?;
    if !whole {
        let select = start..start + new.len();
        return Ok(replace(text, start..end, new, select));
    }
    if text.ends_with('\n') {
        new.push('\n');
    }
    Ok(replace(text, scope, new, 0..0))
}

type JsonError = (usize, &'static str);

#[derive(Clone, Copy, PartialEq)]
enum Expect {
    Value,
    FirstItem,
    Key,
    FirstKey,
    Colon,
    Next,
}

fn reformat_json(text: &str, range: Range<usize>, pretty: bool) -> Result<String, JsonError> {
    let text = &text[..range.end];
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(range.len());
    let mut closers: Vec<u8> = Vec::new();
    let mut expect = Expect::Value;
    let mut at = range.start;
    let break_line = |out: &mut String, depth: usize, at: usize| {
        if pretty {
            if out.len() + depth * 2 > MAX_JSON_OUTPUT {
                return Err((at, "hasilnya terlalu besar karena data bersarang terlalu dalam"));
            }
            out.push('\n');
            push_spaces(out, depth * 2);
        }
        Ok(())
    };
    loop {
        while bytes.get(at).is_some_and(|b| b" \t\n\r".contains(b)) {
            at += 1;
        }
        let Some(&byte) = bytes.get(at) else {
            let done = expect == Expect::Next && closers.is_empty();
            return if done { Ok(out) } else { Err((at, "teks berakhir sebelum JSON lengkap")) };
        };
        match expect {
            Expect::Next => {
                let Some(&closer) = closers.last() else {
                    return Err((at, "ada teks tambahan setelah akhir JSON"));
                };
                if byte == b',' {
                    out.push(',');
                    break_line(&mut out, closers.len(), at)?;
                    expect = if closer == b'}' { Expect::Key } else { Expect::Value };
                } else if byte == closer {
                    closers.pop();
                    break_line(&mut out, closers.len(), at)?;
                    out.push(byte as char);
                } else {
                    return Err((at, if closer == b'}' { "seharusnya ',' atau '}'" } else { "seharusnya ',' atau ']'" }));
                }
                at += 1;
            }
            Expect::Colon => {
                if byte != b':' {
                    return Err((at, "seharusnya ':' setelah nama"));
                }
                out.push_str(if pretty { ": " } else { ":" });
                expect = Expect::Value;
                at += 1;
            }
            Expect::FirstKey | Expect::FirstItem if closers.last() == Some(&byte) => {
                closers.pop();
                out.push(byte as char);
                expect = Expect::Next;
                at += 1;
            }
            Expect::FirstKey | Expect::Key => {
                if byte != b'"' {
                    return Err((at, "seharusnya nama dalam tanda kutip ganda"));
                }
                if expect == Expect::FirstKey {
                    break_line(&mut out, closers.len(), at)?;
                }
                let end = string_end(bytes, at)?;
                out.push_str(&text[at..end]);
                expect = Expect::Colon;
                at = end;
            }
            Expect::Value | Expect::FirstItem => {
                if expect == Expect::FirstItem {
                    break_line(&mut out, closers.len(), at)?;
                }
                let end = match byte {
                    b'{' | b'[' => at + 1,
                    b'"' => string_end(bytes, at)?,
                    b'-' | b'0'..=b'9' => number_end(bytes, at)?,
                    _ => {
                        let word = ["true", "false", "null"].into_iter().find(|word| bytes[at..].starts_with(word.as_bytes()));
                        at + word.ok_or((at, "seharusnya sebuah nilai"))?.len()
                    }
                };
                out.push_str(&text[at..end]);
                expect = match byte {
                    b'{' => Expect::FirstKey,
                    b'[' => Expect::FirstItem,
                    _ => Expect::Next,
                };
                if expect != Expect::Next {
                    closers.push(byte + 2); // '{' + 2 == '}' and '[' + 2 == ']'
                }
                at = end;
            }
        }
    }
}

fn string_end(bytes: &[u8], start: usize) -> Result<usize, JsonError> {
    let mut at = start + 1;
    loop {
        match bytes.get(at) {
            None => return Err((start, "tanda kutip tidak ditutup")),
            Some(b'"') => return Ok(at + 1),
            Some(b'\\') => {
                at += match bytes.get(at + 1) {
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => 2,
                    Some(b'u') if bytes.get(at + 2..at + 6).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)) => 6,
                    _ => return Err((at, "urutan '\\' tidak dikenal")),
                }
            }
            Some(0..0x20) => return Err((at, "baris baru, tab, atau karakter kontrol di dalam tanda kutip")),
            Some(_) => at += 1,
        }
    }
}

fn number_end(bytes: &[u8], start: usize) -> Result<usize, JsonError> {
    let digits = |from: usize| {
        let count = bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();
        if count == 0 { Err((from, "angka tidak lengkap")) } else { Ok(from + count) }
    };
    let first = start + usize::from(bytes[start] == b'-');
    let mut at = digits(first)?;
    if bytes[first] == b'0' && at > first + 1 {
        return Err((first, "angka tidak boleh diawali 0"));
    }
    if bytes.get(at) == Some(&b'.') {
        at = digits(at + 1)?;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        at += 1;
        at = digits(at + usize::from(matches!(bytes.get(at), Some(b'+' | b'-'))))?;
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Tool::*;

    fn apply(text: &str, edit: &Edit) -> String {
        let new = format!("{}{}{}", &text[..edit.range.start], edit.text, &text[edit.range.end..]);
        assert!(new.get(edit.select.clone()).is_some(), "bad selection {:?} in {new:?}", edit.select);
        assert!(!new.contains('\r'));
        new
    }

    /// Reads and writes the selection as «…», or the caret as |.
    fn parse(marked: &str) -> (String, Range<usize>) {
        if let Some(i) = marked.find('|') {
            return (marked.replace('|', ""), i..i);
        }
        let (a, b) = (marked.find('«').unwrap(), marked.find('»').unwrap());
        (marked.replace(['«', '»'], ""), a..b - '«'.len_utf8())
    }

    fn show(text: &str, s: Range<usize>) -> String {
        if s.is_empty() {
            return format!("{}|{}", &text[..s.start], &text[s.start..]);
        }
        format!("{}«{}»{}", &text[..s.start], &text[s.clone()], &text[s.end..])
    }

    fn outcome(text: &str, edit: Option<Edit>) -> String {
        edit.map_or("none".into(), |edit| show(&apply(text, &edit), edit.select))
    }

    fn go(tool: Tool, marked: &str) -> String {
        let (text, selection) = parse(marked);
        run(tool, &text, selection).map_or_else(|e| format!("error: {e}"), |edit| outcome(&text, edit))
    }

    fn comment(marked: &str, prefix: &str) -> String {
        let (text, selection) = parse(marked);
        outcome(&text, toggle_comment(&text, selection, prefix))
    }

    #[track_caller]
    fn check(tool: Tool, cases: &[(&str, &str)]) {
        for (from, to) in cases {
            assert_eq!(go(tool, from), *to, "{tool:?} on {from:?}");
        }
    }

    #[test]
    fn columns_of_accounts_change() {
        let all = |tool, text: &str| super::run(tool, text, 0..0).unwrap().map(|e| format!("{}{}{}", &text[..e.range.start], e.text, &text[e.range.end..]));
        assert_eq!(all(ColonToPipe, "a@x.id:1:2\njam 10:30\n").unwrap(), "a@x.id|1|2\njam 10:30\n");
        assert_eq!(all(PipeToTab, "a | b|c").unwrap(), "a\tb\tc");
        assert_eq!(all(TabToPipe, "a\tb").unwrap(), "a|b");
        assert_eq!(all(FirstColumn, "a@x.id:1\nb |2\nhalo").unwrap(), "a@x.id\nb\nhalo");
        assert_eq!(all(NumberLines, "x\ny\n").unwrap(), "1. x\n2. y\n");
        let mut mixed: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        let text = mixed.join("\n");
        let mut shuffled: Vec<String> = all(ShuffleLines, &text).unwrap().split('\n').map(Into::into).collect();
        mixed.sort();
        shuffled.sort();
        assert_eq!(mixed, shuffled);
    }

    #[test]
    fn duplicates() {
        check(Duplicate, &[
            ("|", "\n|"),
            ("a|b", "ab\na|b"),
            ("é|\nx\n", "é\né|\nx\n"),
            ("a\n|", "a\n\n|"),
            ("x«😀»y", "x😀«😀»y"),
            ("«a\n»b", "a\n«a\n»b"),
        ]);
    }

    #[test]
    fn deletes_lines() {
        check(DeleteLine, &[
            ("|", "none"),
            ("a|b", "|"),
            ("a|\n", "|\n"),
            ("a|\nb", "|b"),
            ("a\nb\nc|", "a\n|b"),
            ("a\nb|\n", "a\n|"),
            ("a\n|", "none"),
            ("a\n\n|", "a\n|"),
            ("a\nb«b\nc»c\nd", "a\n|d"),
            ("«a\n»b", "|b"),
        ]);
    }

    #[test]
    fn moves_lines() {
        check(MoveUp, &[
            ("|", "none"),
            ("a|\nb", "none"),
            ("a\nb|", "b|\na"),
            ("é\n😀|\nc\n", "😀|\né\nc\n"),
            ("a\n|", "none"),
            ("a\n«b\nc\n»d", "«b\nc\n»a\nd"),
            ("a\na|", "a|\na"),
        ]);
        check(MoveDown, &[
            ("|", "none"),
            ("a\nb|", "none"),
            ("a\nb|\n", "none"),
            ("|a\nb", "b\n|a"),
            ("a|\nb\n", "b\na|\n"),
            ("«a\n»b", "b\n«a»"),
            ("«a\nb»\n😀\nc", "😀\n«a\nb»\nc"),
            ("|a\na", "a\n|a"),
        ]);
    }

    #[test]
    fn joins_lines() {
        check(JoinLines, &[
            ("|", "none"),
            ("a|\n", "none"),
            ("  a| \n\t b\nc", "  a| b\nc"),
            ("a|\n\nb", "a|\nb"),
            ("«é\n\n b\nc\n»d\n", "«é b c»\nd\n"),
        ]);
    }

    #[test]
    fn sorts_lines() {
        check(SortAsc, &[
            ("|", "none"),
            ("|a10\nA2\na1", "|a1\nA2\na10"),
            ("b\na\n|", "a\nb\n|"),
            ("b\nB\na|", "a\nb\nB|"),
            ("z\n«c\nb\n»a", "z\n«b\nc»\na"),
            ("|É\né1\nz\n😀\na", "|a\nz\nÉ\né1\n😀"),
            ("|x007\nx7\nx06", "|x06\nx007\nx7"),
            ("|99999999999999999999999\n100000000000000000000000\n5", "|5\n99999999999999999999999\n100000000000000000000000"),
        ]);
        check(SortDesc, &[("|a2\nA2\na10\n", "|a10\na2\nA2\n")]);
    }

    #[test]
    fn filters_lines() {
        check(RemoveDuplicates, &[("|", "none"), ("a\nb\na\nA\nb|", "a\nb\nA|"), ("a\na\n|", "a\n|"), ("«a\na»\na", "«a»\na")]);
        check(RemoveEmpty, &[
            ("|", "none"),
            ("|\n", "none"),
            ("|\n\n", "|\n"),
            ("\na\n \t\nb|\n\n", "a\nb|\n"),
            ("a\n«\n\n»b", "a\n|b"),
        ]);
        check(TrimTrailing, &[("|", "none"), ("a  |\n b\t\n", "a|\n b\n"), ("é \n«b \n»c ", "é \n«b»\nc ")]);
        check(ReverseLines, &[("|", "none"), ("|a\n😀\nc\n", "|c\n😀\na\n"), ("a\n«b\nc»", "a\n«c\nb»")]);
    }

    #[test]
    fn changes_case() {
        check(Upper, &[
            ("a hé|llo b", "a HÉ|LLO b"),
            ("«straße»", "«STRASSE»"),
            ("A|", "none"),
            ("a . |", "error: Tidak ada kata di posisi kursor. Pilih teksnya dulu."),
        ]);
        check(Lower, &[("x «ÀB 😀»", "x «àb 😀»")]);
        check(Title, &[("«don't STOP snake_case cafe\u{301}s 😀ok»", "«Don't Stop Snake_Case Cafe\u{301}s 😀Ok»")]);
    }

    #[test]
    fn converts_indents() {
        check(TabsToSpaces, &[("|", "none"), ("\ta|\tb", "    a|\tb"), ("«  \ta\n\t\té»\n\tc", "«    a\n        é»\n\tc")]);
        check(SpacesToTabs, &[("      a|    b", "\t  a|    b"), ("  |  a", "|\ta"), ("  a|", "none")]);
    }

    #[test]
    fn toggles_comments() {
        for (from, to) in [
            ("|", "none"),
            ("a|b", "// a|b"),
            ("// a|b", "a|b"),
            ("/|/ab", "|ab"),
            ("«  a\n\n    é\n»x", "«  // a\n\n  //   é»\nx"),
            ("«  // a\n\n  //   é»\nx", "«  a\n\n    é»\nx"),
            ("«// a\nb»", "«// // a\n// b»"),
        ] {
            assert_eq!(comment(from, "//"), to, "{from:?}");
        }
        assert_eq!(comment("REMOVE|", "REM"), "REM REMOVE|");
        assert_eq!(comment("REM|", "REM"), "|");
        assert_eq!(comment("a|", ""), "none");
    }

    #[test]
    fn formats_json() {
        let source = r#"{"b":1.50e+10,"a":[],"é":{ },"c":[1,{"x":"\u00e9 \" 😀"}],"b":-0}"#;
        let pretty = "{\n  \"b\": 1.50e+10,\n  \"a\": [],\n  \"é\": {},\n  \"c\": [\
            \n    1,\n    {\n      \"x\": \"\\u00e9 \\\" 😀\"\n    }\n  ],\n  \"b\": -0\n}";
        assert_eq!(go(JsonFormat, &format!("|{source}")), format!("|{pretty}"));
        assert_eq!(go(JsonFormat, &format!("|{pretty}\n")), "none");
        assert_eq!(go(JsonMinify, &format!("|{pretty}\n")), format!("|{}\n", source.replace("{ }", "{}")));
        check(JsonMinify, &[("x « [1, 2]\n»y", "x  «[1,2]»\ny"), ("| null ", "|null")]);
    }

    #[test]
    fn rejects_bad_json() {
        for (source, place) in [
            ("", "baris 1, kolom 1:"),
            ("{\n  \"é\": 1,\n}", "baris 3, kolom 1:"),
            ("[\"é😀\" x]", "baris 1, kolom 7:"),
            ("[1,]", "kolom 4:"),
            ("[1}", "kolom 3:"),
            ("{a:1}", "kolom 2:"),
            ("{\"a\" 1}", "kolom 6:"),
            ("01", "kolom 1:"),
            ("1.", "kolom 3:"),
            ("-", "kolom 2:"),
            ("1e+", "kolom 4:"),
            ("nul", "kolom 1:"),
            ("truex", "kolom 5:"),
            ("1 2", "kolom 3:"),
            ("\"a\nb\"", "kolom 3:"),
            ("\"\\x\"", "kolom 2:"),
            ("\"\\u12g4\"", "kolom 2:"),
            ("[\"a", "kolom 2:"),
            ("[[1]", "kolom 5:"),
            ("'a'", "kolom 1:"),
            ("1 // c", "kolom 3:"),
        ] {
            let error = run(JsonFormat, source, 0..0).unwrap_err();
            assert!(error.contains(place), "{source:?}: {error}");
        }
    }

    #[test]
    fn deep_json_needs_no_call_stack() {
        let deep = "[".repeat(300_000) + &"]".repeat(300_000);
        assert_eq!(run(JsonMinify, &deep, 0..0), Ok(None));
        let deep = "[".repeat(1000) + &"]".repeat(1000);
        let pretty = apply(&deep, &run(JsonFormat, &deep, 0..0).unwrap().unwrap());
        assert_eq!(apply(&pretty, &run(JsonMinify, &pretty, 0..0).unwrap().unwrap()), deep);
    }

    #[test]
    fn base64() {
        for (plain, code) in [("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("é😀", "w6nwn5iA"), ("foob\n", "Zm9vYgo=")] {
            assert_eq!(base64_encode(plain.as_bytes()), code);
            assert_eq!(base64_decode(code).unwrap(), plain);
            assert_eq!(base64_decode(code.trim_end_matches('=')).unwrap(), plain);
        }
        assert_eq!(base64_decode(" Zm\n9v\tYg = =").unwrap(), "foob");
        assert_eq!(base64_decode("YQ0KYg==").unwrap(), "a\nb");
        for bad in ["Z", "Zg=", "Zg=a", "Zm9v=", "Zm8==", "Zm-_", "é", "/w=="] {
            assert!(base64_decode(bad).is_err(), "{bad}");
        }
        check(Base64Encode, &[("a|", "error: Pilih teksnya dulu."), ("x«foo»y", "x«Zm9v»y")]);
    }

    #[test]
    fn url() {
        check(UrlEncode, &[("«a b&é/~»", "«a%20b%26%C3%A9%2F~»"), ("«abc»", "none")]);
        check(UrlDecode, &[("«a%20b+%c3%A9»", "«a b+é»"), ("«%0D%0A»", "«\n»")]);
        for bad in ["%", "%4", "%é1", "%+1", "%ff"] {
            assert!(url_decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn edits_are_small_and_safe() {
        let edit = run(SortAsc, "a\nc\nb\nd", 0..0).unwrap().unwrap();
        assert_eq!((edit.range, edit.text.as_str()), (2..5, "b\nc"));
        // é and è share their first byte; the edit must not split them.
        let edit = replace("é", 0..2, "è".into(), 0..2).unwrap();
        assert_eq!((edit.range, edit.text.as_str()), (0..2, "è"));
    }

    #[test]
    fn every_tool_survives_every_selection() {
        for text in ["", "\n", "\n\n", "a", " é\n\t😀 \n\nb2", "[1,\n{\"é\": 2}]\n", "// a\n//b\n"] {
            let at: Vec<usize> = (0..=text.len()).filter(|&i| text.is_char_boundary(i)).collect();
            for (i, &start) in at.iter().enumerate() {
                for &end in &at[i..] {
                    for &tool in Tool::ALL {
                        if let Ok(Some(edit)) = run(tool, text, start..end) {
                            apply(text, &edit);
                        }
                    }
                    if let Some(edit) = toggle_comment(text, start..end, "//") {
                        apply(text, &edit);
                    }
                }
            }
        }
        assert!(Tool::ALL.iter().all(|tool| !tool.label().is_empty()));
    }
}
