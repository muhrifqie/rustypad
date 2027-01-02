//! What the folder panel does to a file on disk. Nothing here ever takes the place of a file that is already there.

use std::io;
use std::path::{Path, PathBuf};

const FORBIDDEN: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
/// Names Windows keeps for devices, with any ending.
const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];

/// The name as it will be on disk, or why it cannot be one.
pub fn check_name(name: &str) -> Result<String, String> {
    // (Windows drops dots and spaces at the end by itself: the name shown would not be the one on disk)
    let name = name.trim_start().trim_end_matches([' ', '.', '\t']);
    if name.is_empty() {
        return Err("Namanya belum diisi".into());
    }
    if let Some(c) = name.chars().find(|c| FORBIDDEN.contains(c) || c.is_control()) {
        return Err(if c.is_control() { "Nama tidak boleh berisi baris baru".into() } else { format!("Nama tidak boleh berisi {c}") });
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end().to_lowercase();
    let numbered = |port: &str| stem.strip_prefix(port).is_some_and(|n| n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()));
    if DEVICES.contains(&stem.as_str()) || numbered("com") || numbered("lpt") {
        return Err(format!("{name} adalah nama khusus Windows"));
    }
    if name.encode_utf16().count() > 255 {
        return Err("Namanya terlalu panjang".into());
    }
    Ok(name.into())
}

/// Gives the file another name; fails when that one is taken. Only the case of its letters may change as well.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
        use windows::core::HSTRING;
        // (`std::fs::rename` replaces what is there)
        // SAFETY: both names live through the call
        unsafe { MoveFileExW(&HSTRING::from(from), &HSTRING::from(to), MOVE_FILE_FLAGS(0)) }.map_err(|_| io::Error::last_os_error())
    }
    #[cfg(not(windows))]
    {
        if to.exists() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        std::fs::rename(from, to)
    }
}

pub fn create(path: &Path) -> io::Result<()> {
    std::fs::File::create_new(path).map(drop)
}

/// A copy beside the file: "stok - salinan.txt", then "stok - salinan 2.txt".
pub fn duplicate(path: &Path) -> io::Result<PathBuf> {
    let mut source = std::fs::File::open(path)?;
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ending = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    for n in 1.. {
        let number = if n == 1 { String::new() } else { format!(" {n}") };
        let to = path.with_file_name(format!("{stem} - salinan{number}{ending}"));
        let mut copy = match std::fs::File::create_new(&to) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            made => made?,
        };
        if let Err(e) = io::copy(&mut source, &mut copy) {
            drop(copy);
            let _ = std::fs::remove_file(&to);
            return Err(e);
        }
        return Ok(to);
    }
    unreachable!()
}

/// Moves the file to the Recycle Bin. Windows itself asks first when it could only delete it for good.
#[cfg(windows)]
pub fn trash(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    use windows::core::PCWSTR;
    // (a list of names, closed by an empty one)
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut job = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_WANTNUKEWARNING).0 as u16,
        ..Default::default()
    };
    // SAFETY: `from` outlives the call
    let code = unsafe { SHFileOperationW(&mut job) };
    if job.fAnyOperationsAborted.as_bool() {
        return Err(io::Error::other("Dibatalkan"));
    }
    if code != 0 || path.exists() {
        return Err(io::Error::other(format!("Windows menolak (kode {code})")));
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn trash(_: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The file manager of the same family, where it is installed.
pub fn rustyfiles() -> Option<PathBuf> {
    let exe = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"rustyfiles\current\rustyfiles.exe");
    exe.is_file().then_some(exe)
}

#[cfg(test)]
mod tests {
    use super::{check_name, create, duplicate, rename};

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("rustypad-files-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_name_windows_would_change_or_refuse_is_told() {
        assert_eq!(check_name("  stok lama.txt. ").unwrap(), "stok lama.txt");
        assert_eq!(check_name(".env").unwrap(), ".env");
        assert_eq!(check_name("console.txt").unwrap(), "console.txt");
        for bad in ["", " . ", "a/b", r"..\a", "a:b", "nul.txt", "COM1", "a\nb"] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn nothing_is_overwritten() {
        let d = dir("over");
        let (a, b) = (d.join("a.txt"), d.join("b.txt"));
        std::fs::write(&a, "a").unwrap();
        std::fs::write(&b, "b").unwrap();
        assert!(rename(&a, &b).is_err());
        assert!(create(&b).is_err());
        assert_eq!((std::fs::read_to_string(&a).unwrap(), std::fs::read_to_string(&b).unwrap()), ("a".into(), "b".into()));
        assert_eq!(duplicate(&a).unwrap(), d.join("a - salinan.txt"));
        assert_eq!(duplicate(&a).unwrap(), d.join("a - salinan 2.txt"));
        assert_eq!(std::fs::read_to_string(d.join("a - salinan 2.txt")).unwrap(), "a");
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn only_the_case_of_a_name_may_change() {
        let d = dir("case");
        std::fs::write(d.join("nordvpn.txt"), "x").unwrap();
        rename(&d.join("nordvpn.txt"), &d.join("NordVPN.txt")).unwrap();
        let names: Vec<_> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, ["NordVPN.txt"]);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// Leaves a file in the Recycle Bin of this computer.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn trash_takes_the_file_away() {
        let d = dir("trash");
        let f = d.join("rustypad-uji.txt");
        std::fs::write(&f, "x").unwrap();
        super::trash(&f).unwrap();
        assert!(!f.exists());
        std::fs::remove_dir_all(d).unwrap();
    }
}
