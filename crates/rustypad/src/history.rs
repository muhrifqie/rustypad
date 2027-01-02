//! What a file held each time it was saved: `riwayat\<file>\<milliseconds>.txt` in the data folder. Everything here reads
//! and writes the disk, so it runs on a background thread.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};

const KEEP: usize = 50;
const KEEP_BYTES: u64 = 50_000_000;
/// A text above this size is not kept.
const MAX: usize = 10_000_000;
/// A very different pair of texts gets a coarser comparison rather than a long wait.
const PATIENCE: Duration = Duration::from_millis(500);

#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    pub file: PathBuf,
    /// Milliseconds since 1970.
    pub at: u64,
    size: u64,
}

pub fn dir() -> PathBuf {
    inal_ui::paths::data_dir().join("riwayat")
}

pub fn now() -> u64 {
    millis(web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap_or_default())
}

fn millis(d: Duration) -> u64 {
    d.as_millis() as u64
}

/// When the file was last written.
pub fn written_at(path: &Path) -> Option<u64> {
    let at: SystemTime = std::fs::metadata(path).ok()?.modified().ok()?;
    at.duration_since(UNIX_EPOCH).ok().map(millis)
}

/// The folder of the file's versions: a name of its own for every path (FNV-1a), the same after a restart.
fn folder(root: &Path, path: &Path) -> PathBuf {
    let name = path.to_string_lossy();
    let name = if cfg!(windows) { name.to_lowercase() } else { name.into_owned() };
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    root.join(format!("{hash:016x}"))
}

/// The newest first.
pub fn list(root: &Path, path: &Path) -> Vec<Version> {
    let Ok(dir) = std::fs::read_dir(folder(root, path)) else { return Vec::new() };
    let mut all: Vec<Version> = dir
        .flatten()
        .filter_map(|e| {
            let file = e.path();
            let at = file.file_stem()?.to_str()?.parse().ok()?;
            Some(Version { at, size: e.metadata().ok()?.len(), file })
        })
        .collect();
    all.sort_by_key(|v| std::cmp::Reverse(v.at));
    all
}

/// The versions go with a file to its new name, to those an earlier file of that name left.
pub fn follow(root: &Path, from: &Path, to: &Path) -> io::Result<()> {
    let (old, new) = (folder(root, from), folder(root, to));
    if old == new || !old.exists() {
        return Ok(());
    }
    if !new.exists() {
        return std::fs::rename(old, new);
    }
    for version in list(root, from) {
        let mut at = version.at;
        while new.join(format!("{at}.txt")).exists() {
            at += 1;
        }
        std::fs::rename(version.file, new.join(format!("{at}.txt")))?;
    }
    std::fs::remove_dir(old)
}

/// Adds what the file held `before` this save (someone else may have changed it since the last one) and what it holds
/// now. A text equal to the newest version adds nothing.
pub fn keep(root: &Path, path: &Path, before: Option<(String, u64)>, after: &str, at: u64) -> io::Result<()> {
    let dir = folder(root, path);
    let mut all = list(root, path);
    let mut newest = all.first().and_then(|v| std::fs::read_to_string(&v.file).ok());
    for (text, at) in before.iter().map(|(t, at)| (t.as_str(), *at)).chain([(after, at)]) {
        if text.len() > MAX || newest.as_deref() == Some(text) {
            continue;
        }
        std::fs::create_dir_all(&dir)?;
        // (never older than the one before it, whatever the clock or the file says)
        let at = all.first().map_or(at, |v| at.max(v.at + 1));
        let file = dir.join(format!("{at}.txt"));
        inal_ui::paths::write_atomic(&file, text.as_bytes())?;
        all.insert(0, Version { file, at, size: text.len() as u64 });
        newest = Some(text.into());
    }
    let mut bytes = 0;
    for (i, old) in all.iter().enumerate() {
        bytes += old.size;
        if i >= KEEP || i > 1 && bytes > KEEP_BYTES {
            std::fs::remove_file(&old.file)?;
        }
    }
    Ok(())
}

pub fn compare<T: std::hash::Hash + Ord>(old: &[T], new: &[T]) -> Vec<DiffOp> {
    // (there is no such clock in the browser preview)
    let deadline = (!cfg!(target_family = "wasm")).then(|| std::time::Instant::now() + PATIENCE);
    capture_diff_slices_deadline(Algorithm::Patience, old, new, deadline)
}

/// "+3 −1": the lines `new` has more and less than `old`.
pub fn difference(old: &str, new: &str) -> String {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let (mut more, mut less) = (0, 0);
    for op in compare(&old, &new) {
        if !matches!(op, DiffOp::Equal { .. }) {
            less += op.old_range().len();
            more += op.new_range().len();
        }
    }
    if more + less == 0 { "sama".into() } else { format!("+{more} −{less}") }
}

/// Minutes to add to UTC for the time on the wall.
#[cfg(windows)]
pub fn offset() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut zone = TIME_ZONE_INFORMATION::default();
    // SAFETY: fills the struct it is given.
    let season = unsafe { GetTimeZoneInformation(&mut zone) };
    let extra = match season {
        1 => zone.StandardBias,
        2 => zone.DaylightBias,
        _ => 0,
    };
    -i64::from(zone.Bias + extra)
}

#[cfg(not(windows))]
pub fn offset() -> i64 {
    0
}

/// "Hari ini 17.05", "Kemarin 08.30" or "3 Des 2026 21.10".
pub fn when(at: u64, now: u64, offset: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];
    let minutes = |ms: u64| (ms / 60_000) as i64 + offset;
    let (day, today) = (minutes(at).div_euclid(1440), minutes(now).div_euclid(1440));
    let of_day = minutes(at).rem_euclid(1440);
    let clock = format!("{:02}.{:02}", of_day / 60, of_day % 60);
    match today - day {
        0 => format!("Hari ini {clock}"),
        1 => format!("Kemarin {clock}"),
        _ => {
            // days since 1970 as a date (Howard Hinnant's civil_from_days)
            let z = day + 719_468;
            let era = z.div_euclid(146_097);
            let doe = z.rem_euclid(146_097);
            let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let d = doy - (153 * mp + 2) / 5 + 1;
            let m = if mp < 10 { mp + 3 } else { mp - 9 };
            let y = yoe + era * 400 + i64::from(m <= 2);
            format!("{d} {} {y} {clock}", MONTHS[m as usize - 1])
        }
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustypad-history-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn texts(root: &Path, path: &Path) -> Vec<String> {
        list(root, path).iter().map(|v| std::fs::read_to_string(&v.file).unwrap()).collect()
    }

    #[test]
    fn a_save_keeps_both_sides_of_the_change() {
        let (root, a) = (root("both"), Path::new("D:/a.txt"));
        keep(&root, a, Some(("satu".into(), 100)), "dua", 200).unwrap();
        assert_eq!(texts(&root, a), ["dua", "satu"]);
        // the same text again adds nothing, and another program's change in between is kept
        keep(&root, a, Some(("dua".into(), 200)), "dua", 300).unwrap();
        keep(&root, a, Some(("orang lain".into(), 150)), "tiga", 400).unwrap();
        assert_eq!(texts(&root, a), ["tiga", "orang lain", "dua", "satu"]);
        assert!(list(&root, Path::new("D:/b.txt")).is_empty());
        if cfg!(windows) {
            assert_eq!(list(&root, Path::new("d:/A.TXT")).len(), 4);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn versions_follow_a_new_name() {
        let root = root("follow");
        let (a, b, big) = (Path::new("/x/a.txt"), Path::new("/x/b.txt"), Path::new("/x/A.txt"));
        keep(&root, a, None, "satu", 10).unwrap();
        keep(&root, b, None, "lama", 10).unwrap();
        follow(&root, a, b).unwrap();
        assert_eq!((texts(&root, a).len(), texts(&root, b).len()), (0, 2));
        follow(&root, b, a).unwrap();
        follow(&root, a, if cfg!(windows) { big } else { a }).unwrap();
        assert_eq!(texts(&root, a).len(), 2);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn only_the_newest_stay() {
        let (root, a) = (root("newest"), Path::new("D:/a.txt"));
        for i in 0..KEEP as u64 + 5 {
            keep(&root, a, None, &i.to_string(), i).unwrap();
        }
        let left = texts(&root, a);
        assert_eq!((left.len(), left[0].as_str()), (KEEP, "54"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tells_when() {
        // 2027-01-01 17:05 in Jakarta
        let now = 1_798_797_900_000;
        let day = 86_400_000;
        assert_eq!(when(now, now, 420), "Hari ini 17.05");
        assert_eq!(when(now - 12 * 3_600_000, now, 420), "Hari ini 05.05");
        assert_eq!(when(now - day, now, 420), "Kemarin 17.05");
        assert_eq!(when(now - 2 * day, now, 420), "30 Des 2026 17.05");
        assert_eq!(when(now - 1037 * day, now, 420), "29 Feb 2024 17.05");
        assert_eq!(difference("a\nb\nc", "a\nx\nc\nd"), "+2 −1");
        assert_eq!(difference("a", "a"), "sama");
    }
}
