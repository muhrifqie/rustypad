//! Searching and replacing in the files of a folder, on threads of its own.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gpui_kit::component::input::Rope;

use crate::document;
use crate::find::{Query, Replacement};

/// More lines than anyone reads; the search stops there and says so.
pub const MAX_LINES: usize = 20_000;
const WORKERS: usize = 4;
/// How much of a long line is shown, and how much of it before the match.
const SHOWN: usize = 300;
const BEFORE: usize = 60;

#[derive(Clone)]
pub struct Job {
    pub dir: PathBuf,
    pub filter: Filter,
    pub subfolders: bool,
    pub hidden: bool,
    pub query: Query,
    /// The open files: their text in the editor counts, not the one on disk.
    pub open: Vec<(PathBuf, Rope)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LineHit {
    /// From 0.
    pub line: usize,
    /// The line's first match, in the text.
    pub range: Range<usize>,
    /// The line (or the part of it around the match) and the matches in it.
    pub text: String,
    pub marks: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileHits {
    pub path: PathBuf,
    pub count: usize,
    pub lines: Vec<LineHit>,
}

pub enum Event {
    Hits(FileHits),
    Done { files: usize, capped: bool },
    /// The folder itself can't be read.
    Failed(String),
}

/// File name patterns: `*.txt *.md !*.min.js !node_modules`. One with `!` leaves files and folders out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    take: Vec<String>,
    skip: Vec<String>,
}

impl Filter {
    pub fn parse(text: &str) -> Self {
        let mut f = Filter::default();
        for word in text.split([' ', ';', ',']).filter(|w| !w.is_empty()) {
            let word = word.to_lowercase();
            match word.strip_prefix('!') {
                Some(w) => f.skip.push(w.trim_start_matches(['\\', '/']).to_string()),
                // as everywhere on Windows, this is every file, also one without a dot
                None if word == "*.*" => f.take.push("*".into()),
                None => f.take.push(word),
            }
        }
        f
    }

    fn skips(&self, name: &str) -> bool {
        self.skip.iter().any(|p| wild(p, name))
    }

    fn takes(&self, name: &str) -> bool {
        !self.skips(name) && (self.take.is_empty() || self.take.iter().any(|p| wild(p, name)))
    }
}

fn wild(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while j < n.len() {
        if p.get(i) == Some(&'*') {
            star = Some((i, j));
            i += 1;
        } else if p.get(i).is_some_and(|c| *c == '?' || *c == n[j]) {
            i += 1;
            j += 1;
        } else if let Some((si, sj)) = star {
            star = Some((si, sj + 1));
            i = si + 1;
            j = sj + 1;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// Runs the search and reports through `send` as it goes. `lines`: collect the lines too, not only the counts.
pub fn scan(job: &Job, lines: bool, stop: &AtomicBool, send: impl Fn(Event) + Sync) {
    if cfg!(target_family = "wasm") {
        return send(Event::Failed("Folder tidak bisa dibaca di preview browser.".into()));
    }
    if let Err(e) = std::fs::read_dir(&job.dir) {
        return send(Event::Failed(document::io_message(&e)));
    }
    let (files, shown) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let capped = || lines && shown.load(Ordering::Relaxed) >= MAX_LINES;
    let (tx, rx) = std::sync::mpsc::sync_channel::<PathBuf>(256);
    let rx = Mutex::new(rx);
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(|| {
                loop {
                    let next = rx.lock().ok().and_then(|rx| rx.recv().ok());
                    let Some(path) = next else { break };
                    // (the rest is only taken out, so the walk never waits for a full channel)
                    if stop.load(Ordering::Relaxed) || capped() {
                        continue;
                    }
                    files.fetch_add(1, Ordering::Relaxed);
                    let Some(text) = text_of(job, &path) else { continue };
                    let found = if lines { look(&job.query, &path, &text) } else { count(&job.query, &path, &text) };
                    if let Some(hits) = found {
                        shown.fetch_add(hits.lines.len(), Ordering::Relaxed);
                        send(Event::Hits(hits));
                    }
                }
            });
        }
        walk(job, &mut |path| {
            let go_on = !stop.load(Ordering::Relaxed) && !capped();
            go_on && tx.send(path).is_ok()
        });
        drop(tx);
    });
    send(Event::Done { files: files.load(Ordering::Relaxed), capped: capped() });
}

fn text_of(job: &Job, path: &Path) -> Option<String> {
    if let Some((_, text)) = job.open.iter().find(|(p, _)| document::same_path(p, path)) {
        return Some(text.to_string());
    }
    document::load(path).ok().map(|l| l.decoded.text)
}

fn walk(job: &Job, take: &mut impl FnMut(PathBuf) -> bool) {
    let mut dirs = vec![job.dir.clone()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            // (a link to a folder is neither, so the walk can't go in circles)
            let Ok(kind) = e.file_type() else { continue };
            if !job.hidden && is_hidden(&e, &name) {
                continue;
            }
            if kind.is_dir() {
                if job.subfolders && !job.filter.skips(&name) {
                    dirs.push(e.path());
                }
            } else if kind.is_file() && job.filter.takes(&name) && !take(e.path()) {
                return;
            }
        }
    }
}

fn is_hidden(e: &std::fs::DirEntry, name: &str) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const HIDDEN: u32 = 2;
        if e.metadata().is_ok_and(|m| m.file_attributes() & HIDDEN != 0) {
            return true;
        }
    }
    let _ = e;
    name.starts_with('.')
}

fn count(query: &Query, path: &Path, text: &str) -> Option<FileHits> {
    let count = query.count(text);
    (count > 0).then(|| FileHits { path: path.to_path_buf(), count, lines: Vec::new() })
}

fn look(query: &Query, path: &Path, text: &str) -> Option<FileHits> {
    let ranges = query.ranges(text);
    if ranges.is_empty() {
        return None;
    }
    let mut lines: Vec<LineHit> = Vec::new();
    let (mut line, mut start) = (0, 0);
    // the line in hand: where it starts, and the part of it that is shown
    let mut shown = 0..0;
    for r in &ranges {
        let mut new = lines.is_empty();
        while let Some(end) = text[start..r.start].find('\n') {
            start += end + 1;
            line += 1;
            new = true;
        }
        if new {
            let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
            let indent = text[start..end].len() - text[start..end].trim_start().len();
            let from = floor(text, (start + indent).min(r.start).max(r.start.saturating_sub(BEFORE)));
            shown = from..floor(text, end.min(from + SHOWN));
            lines.push(LineHit { line, range: r.clone(), text: text[shown.clone()].replace('\t', " "), marks: Vec::new() });
        }
        let mark = r.start.min(shown.end)..r.end.min(shown.end);
        if let (false, Some(l)) = (mark.is_empty(), lines.last_mut()) {
            l.marks.push(mark.start - shown.start..mark.end - shown.start);
        }
    }
    Some(FileHits { path: path.to_path_buf(), count: ranges.len(), lines })
}

fn floor(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Replaces in one file on disk. `Ok(None)`: left alone, because saving it would change more than the matches (its line
/// ends are mixed, or its encoding lacks a new character).
pub fn replace_in(path: &Path, query: &Query, with: &Replacement) -> Result<Option<usize>, String> {
    let loaded = document::load(path).map_err(|e| e.to_string())?;
    let (text, n) = query.replace_all(&loaded.decoded.text, with);
    if n == 0 {
        return Ok(Some(0));
    }
    if loaded.decoded.mixed_eol {
        return Ok(None);
    }
    let format = loaded.decoded.format;
    if document::encode(&text, format).1 != format {
        return Ok(None);
    }
    document::save(path, &text, format).map_err(|e| document::io_message(&e))?;
    Ok(Some(n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::find::Options;

    fn query(text: &str) -> Query {
        Query::new(text, &Options::default()).unwrap().unwrap()
    }

    fn run(job: &Job, lines: bool) -> (Vec<FileHits>, usize) {
        let (hits, files) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
        scan(job, lines, &AtomicBool::new(false), |e| match e {
            Event::Hits(h) => hits.lock().unwrap().push(h),
            Event::Done { files: n, .. } => files.store(n, Ordering::Relaxed),
            Event::Failed(e) => panic!("{e}"),
        });
        let mut hits = hits.into_inner().unwrap();
        hits.sort_by(|a, b| a.path.cmp(&b.path));
        (hits, files.into_inner())
    }

    fn tree(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustypad-folder-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (path, text) in [
            ("a.txt", "satu\n\tkopi dan Kopi\r\n".as_bytes()),
            ("b.md", b"kopi"),
            ("sub/c.txt", b"x\ny\nkopi"),
            ("skip/d.txt", b"kopi"),
            (".git/e.txt", b"kopi"),
            ("f.bin", b"kopi\0\x01"),
        ] {
            let p = d.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        d
    }

    fn job(dir: PathBuf, filter: &str) -> Job {
        Job { dir, filter: Filter::parse(filter), subfolders: true, hidden: false, query: query("kopi"), open: Vec::new() }
    }

    #[test]
    fn filters() {
        let f = Filter::parse("*.txt; *.M? !*.min.txt !\\node_modules");
        assert!(f.takes("a.txt") && f.takes("a.md"));
        assert!(!f.takes("a.min.txt") && !f.takes("a.rs"));
        assert!(f.skips("node_modules"));
        assert!(Filter::parse("").takes("apa saja") && Filter::parse("*.*").takes("makefile"));
    }

    #[test]
    fn finds_lines_and_leaves_out_what_was_asked() {
        let d = tree("find");
        let (hits, _) = run(&job(d.clone(), "*.txt !skip"), true);
        assert_eq!(hits.iter().map(|h| h.path.strip_prefix(&d).unwrap().to_path_buf()).collect::<Vec<_>>(), [
            PathBuf::from("a.txt"),
            Path::new("sub").join("c.txt")
        ]);
        assert_eq!(hits[0].count, 2);
        assert_eq!(hits[0].lines, [LineHit { line: 1, range: 6..10, text: "kopi dan Kopi".into(), marks: vec![0..4, 9..13] }]);
        assert_eq!(hits[1].lines[0].line, 2);
        // the text in the editor counts
        let mut j = job(d.clone(), "b.md");
        j.open = vec![(d.join("b.md"), Rope::from("teh"))];
        assert_eq!(run(&j, true).0, []);
    }

    #[test]
    fn a_long_line_is_cut_around_its_match() {
        let text = format!("{}é kopi {}", "é".repeat(500), "b".repeat(900));
        let hit = &look(&query("kopi"), Path::new("a"), &text).unwrap().lines[0];
        assert!(hit.text.len() <= SHOWN);
        assert_eq!(&hit.text[hit.marks[0].clone()], "kopi");
    }

    #[test]
    fn replacing_keeps_the_rest_of_the_file() {
        let d = tree("replace");
        let p = d.join("g.txt");
        std::fs::write(&p, b"kopi caf\xE9\r\nkopi\r\n").unwrap();
        assert_eq!(replace_in(&p, &query("kopi"), &Replacement::Text("teh".into())), Ok(Some(2)));
        assert_eq!(std::fs::read(&p).unwrap(), b"teh caf\xE9\r\nteh\r\n");
        // mixed line ends: untouched
        let a = d.join("a.txt");
        std::fs::write(&a, b"kopi\r\nkopi\nx\r\n").unwrap();
        assert_eq!(replace_in(&a, &query("kopi"), &Replacement::Text("teh".into())), Ok(None));
        assert_eq!(std::fs::read(&a).unwrap(), b"kopi\r\nkopi\nx\r\n");
    }
}
