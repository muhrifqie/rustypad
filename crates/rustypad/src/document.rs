//! Reading and writing text files without changing what the user did not touch: the encoding, the byte order mark and
//! the line endings come back on save as they were. The editor itself always works on UTF-8 with `\n`.

use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

/// Above this the editor would need more memory than is reasonable for a notepad.
pub const MAX_SIZE: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

impl Encoding {
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Windows1252 => "Windows-1252",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Eol {
    Lf,
    CrLf,
    Cr,
}

impl Eol {
    pub fn label(self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::CrLf => "CRLF",
            Eol::Cr => "CR",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
            Eol::Cr => "\r",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    pub encoding: Encoding,
    pub eol: Eol,
}

impl Default for Format {
    fn default() -> Self {
        Self { encoding: Encoding::Utf8, eol: if cfg!(windows) { Eol::CrLf } else { Eol::Lf } }
    }
}

#[derive(Debug)]
pub enum OpenError {
    Io(io::Error),
    Binary,
    TooBig,
    /// It says it is UTF-8 or UTF-16 but is not valid: shown with replacement characters, a save would destroy data.
    Damaged(Encoding),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpenError::Io(e) => write!(f, "{}", io_message(e)),
            OpenError::Binary => write!(f, "Ini berkas biner, bukan teks."),
            OpenError::TooBig => write!(f, "Berkas lebih dari {} MB.", MAX_SIZE / 1024 / 1024),
            OpenError::Damaged(e) => write!(f, "Isi berkas rusak ({} tidak valid).", e.label()),
        }
    }
}

/// An I/O error in the user's language, with Windows' own text for the less common ones.
pub fn io_message(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "Berkas atau folder tidak ditemukan.".into(),
        io::ErrorKind::PermissionDenied => "Akses ditolak. Berkas mungkin hanya-baca atau dipakai program lain.".into(),
        io::ErrorKind::StorageFull => "Disk penuh.".into(),
        _ => e.to_string(),
    }
}

#[derive(Debug, PartialEq)]
pub struct Decoded {
    pub text: String,
    pub format: Format,
    /// The file mixed several line endings; a save makes them all `format.eol`.
    pub mixed_eol: bool,
}

pub struct Loaded {
    pub path: PathBuf,
    pub decoded: Decoded,
    pub stamp: Option<Stamp>,
}

/// What tells that a file on disk is still the one that was read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    /// Nanoseconds since 1970.
    modified: Option<u64>,
    len: u64,
}

impl Stamp {
    /// Milliseconds since 1970.
    pub fn at(&self) -> Option<u64> {
        self.modified.map(|ns| ns / 1_000_000)
    }

    pub fn of(path: &Path) -> Option<Stamp> {
        let m = std::fs::metadata(path).ok()?;
        let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).and_then(|d| u64::try_from(d.as_nanos()).ok());
        Some(Stamp { modified, len: m.len() })
    }
}

/// A name without an ending gets ".txt". One that starts with a dot is a name of its own, like ".gitignore".
pub fn with_ending(path: PathBuf) -> PathBuf {
    let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { return path };
    let real = |e: &str| (1..=10).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()) && e.bytes().any(|b| b.is_ascii_alphabetic());
    if name.starts_with('.') || name.rsplit_once('.').is_some_and(|(_, e)| real(e)) {
        return path;
    }
    path.with_file_name(format!("{}.txt", name.trim_end_matches(['.', ' '])))
}

/// The name offered for a text that is saved for the first time.
pub fn name_for(title: &str) -> String {
    let safe = title.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "-");
    with_ending(PathBuf::from(safe)).to_string_lossy().into_owned()
}

/// What a text without a name is about: its first line. Never one that could hold an account.
pub fn subject(text: &str) -> Option<String> {
    const LONGEST: usize = 40;
    let line = text.lines().take(20).map(|l| l.trim_start_matches(['#', '-', '*', '>', ' ', '\t']).trim()).find(|l| !l.is_empty())?;
    if line.contains(['@', '|', ':', '\t', '=']) || !line.contains(char::is_alphabetic) {
        return None;
    }
    let mut out = String::new();
    for word in line.split_whitespace() {
        if !out.is_empty() && out.chars().count() + word.chars().count() >= LONGEST {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    // (its dots are not the start of an ending)
    let out: String = out.chars().take(LONGEST).map(|c| if c == '.' { ' ' } else { c }).collect();
    Some(out.trim().to_string()).filter(|s| !s.is_empty())
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) { a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase() } else { a == b }
}

pub fn decode(bytes: &[u8]) -> Result<Decoded, OpenError> {
    let (raw, encoding) = if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        let text = std::str::from_utf8(rest).map_err(|_| OpenError::Damaged(Encoding::Utf8Bom))?;
        (text.to_string(), Encoding::Utf8Bom)
    } else if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        (utf16(rest, u16::from_le_bytes, Encoding::Utf16Le)?, Encoding::Utf16Le)
    } else if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        (utf16(rest, u16::from_be_bytes, Encoding::Utf16Be)?, Encoding::Utf16Be)
    } else if bytes.contains(&0) {
        return Err(OpenError::Binary);
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        (text.to_string(), Encoding::Utf8)
    } else {
        let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes);
        (text.into_owned(), Encoding::Windows1252)
    };
    let (eol, mixed_eol) = detect_eol(&raw);
    Ok(Decoded { text: to_lf(raw), format: Format { encoding, eol }, mixed_eol })
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16, encoding: Encoding) -> Result<String, OpenError> {
    if bytes.len() % 2 != 0 {
        return Err(OpenError::Damaged(encoding));
    }
    char::decode_utf16(bytes.chunks_exact(2).map(|b| unit([b[0], b[1]])))
        .collect::<Result<String, _>>()
        .map_err(|_| OpenError::Damaged(encoding))
}

/// The most common line ending (the system's own for a file with one line), and whether others occur too.
fn detect_eol(text: &str) -> (Eol, bool) {
    let b = text.as_bytes();
    let (mut lf, mut crlf, mut cr) = (0usize, 0usize, 0usize);
    for (i, c) in b.iter().enumerate() {
        match c {
            b'\n' if i > 0 && b[i - 1] == b'\r' => crlf += 1,
            b'\n' => lf += 1,
            b'\r' if b.get(i + 1) != Some(&b'\n') => cr += 1,
            _ => {}
        }
    }
    let most = lf.max(crlf).max(cr);
    let eol = match most {
        0 => Format::default().eol,
        m if m == crlf => Eol::CrLf,
        m if m == lf => Eol::Lf,
        _ => Eol::Cr,
    };
    (eol, most != lf + crlf + cr)
}

pub fn to_lf(text: String) -> String {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text }
}

/// The bytes to write, and the format they are in: UTF-8 when the text has characters the file's encoding lacks.
pub fn encode(text: &str, format: Format) -> (Vec<u8>, Format) {
    let mut text = to_lf(text.to_string());
    if format.eol != Eol::Lf {
        text = text.replace('\n', format.eol.text());
    }
    let wide = |mark: [u8; 2], unit: fn(u16) -> [u8; 2]| mark.into_iter().chain(text.encode_utf16().flat_map(unit)).collect();
    let bytes = match format.encoding {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf8Bom => [b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat(),
        Encoding::Utf16Le => wide([0xFF, 0xFE], u16::to_le_bytes),
        Encoding::Utf16Be => wide([0xFE, 0xFF], u16::to_be_bytes),
        Encoding::Windows1252 => {
            let (bytes, _, lossy) = encoding_rs::WINDOWS_1252.encode(&text);
            if lossy {
                return (text.into_bytes(), Format { encoding: Encoding::Utf8, ..format });
            }
            bytes.into_owned()
        }
    };
    (bytes, format)
}

pub fn load(path: &Path) -> Result<Loaded, OpenError> {
    let stamp = Stamp::of(path);
    if stamp.is_some_and(|s| s.len > MAX_SIZE) {
        return Err(OpenError::TooBig);
    }
    let bytes = std::fs::read(path).map_err(OpenError::Io)?;
    Ok(Loaded { path: path.to_path_buf(), decoded: decode(&bytes)?, stamp })
}

pub fn save(path: &Path, text: &str, format: Format) -> io::Result<(Format, Option<Stamp>)> {
    let (bytes, format) = encode(text, format);
    write(path, &bytes)?;
    Ok((format, Stamp::of(path)))
}

/// Writes through a temporary next to the file, so a crash or a full disk never leaves half a file. An existing file is
/// swapped with `ReplaceFileW`, which keeps its permissions and attributes.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // two saves of one file would share the temporary
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    // a link is followed: the file it points at is replaced, not the link
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let exists = target.exists();
    if exists && std::fs::metadata(&target)?.permissions().readonly() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let name = target.file_name().ok_or(io::ErrorKind::InvalidInput)?.to_string_lossy().into_owned();
    let tmp = target.with_file_name(format!(".{name}.{}.rustypad-tmp", std::process::id()));
    if let Err(e) = write_synced(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        // the folder takes no new files, but the file itself may still be writable
        if exists && e.kind() == io::ErrorKind::PermissionDenied {
            return std::fs::write(&target, bytes);
        }
        return Err(e);
    }
    let done = if exists { replace(&target, &tmp) } else { std::fs::rename(&tmp, &target) };
    if done.is_err() {
        // a failed swap can leave only the temporary behind (ERROR_UNABLE_TO_MOVE_REPLACEMENT_2)
        if exists && !target.exists() {
            return std::fs::rename(&tmp, &target);
        }
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut f = std::fs::File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

#[cfg(windows)]
fn replace(target: &Path, tmp: &Path) -> io::Result<()> {
    use windows::Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW};
    use windows::core::HSTRING;
    let (target, tmp) = (HSTRING::from(target), HSTRING::from(tmp));
    unsafe { ReplaceFileW(&target, &tmp, None, REPLACE_FILE_FLAGS(0), None, None) }.map_err(|e| {
        // HRESULT_FROM_WIN32 back to the Win32 code, so the error kind is known
        io::Error::from_raw_os_error(e.code().0 & 0xFFFF)
    })
}

#[cfg(not(windows))]
fn replace(target: &Path, tmp: &Path) -> io::Result<()> {
    std::fs::set_permissions(tmp, std::fs::metadata(target)?.permissions())?;
    std::fs::rename(tmp, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_get_an_ending() {
        for (given, wanted) in [("catatan", "catatan.txt"), ("catatan.", "catatan.txt"), ("Rilis.md", "Rilis.md"), ("v1.2", "v1.2.txt"), (".gitignore", ".gitignore"), ("a. b c", "a. b c.txt")] {
            assert_eq!(with_ending(Path::new("D:/x").join(given)), Path::new("D:/x").join(wanted), "{given}");
        }
        assert_eq!(name_for("rapat 10/2"), "rapat 10-2.txt");
    }

    #[test]
    fn a_first_line_names_the_text() {
        assert_eq!(subject("\n# Rencana rilis\nisi").as_deref(), Some("Rencana rilis"));
        assert_eq!(subject("satu@contoh.com|abc"), None);
        assert_eq!(subject("Password: abc"), None);
        assert_eq!(subject("12345"), None);
        assert_eq!(subject(""), None);
        assert!(subject(&"kata ".repeat(40)).unwrap().len() <= 40);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustypad-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn every_format_round_trips() {
        for encoding in [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Windows1252] {
            for eol in [Eol::Lf, Eol::CrLf, Eol::Cr] {
                let format = Format { encoding, eol };
                let (bytes, used) = encode("harga café\nbaris dua\n", format);
                assert_eq!(used, format);
                let back = decode(&bytes).unwrap();
                assert_eq!(back, Decoded { text: "harga café\nbaris dua\n".into(), format, mixed_eol: false });
                assert_eq!(encode(&back.text, back.format).0, bytes);
            }
        }
    }

    #[test]
    fn every_windows_1252_byte_survives() {
        let bytes: Vec<u8> = (1..=255u8).filter(|b| !matches!(b, b'\r' | b'\n')).collect();
        let d = decode(&bytes).unwrap();
        assert_eq!(d.format.encoding, Encoding::Windows1252);
        assert_eq!(encode(&d.text, d.format).0, bytes);
    }

    #[test]
    fn a_character_the_encoding_lacks_makes_it_utf8() {
        let (bytes, used) = encode("halo 😀", Format { encoding: Encoding::Windows1252, eol: Eol::Lf });
        assert_eq!(used.encoding, Encoding::Utf8);
        assert_eq!(bytes, "halo 😀".as_bytes());
    }

    #[test]
    fn binary_and_damaged_files_are_refused() {
        assert!(matches!(decode(b"MZ\x90\x00\x03"), Err(OpenError::Binary)));
        assert!(matches!(decode(b"\xFF\xFEa"), Err(OpenError::Damaged(Encoding::Utf16Le))));
        assert!(matches!(decode(b"\xEF\xBB\xBF\xFF"), Err(OpenError::Damaged(Encoding::Utf8Bom))));
    }

    #[test]
    fn mixed_line_endings_are_told() {
        let d = decode(b"a\r\nb\r\nc\n").unwrap();
        assert_eq!((d.text.as_str(), d.format.eol, d.mixed_eol), ("a\nb\nc\n", Eol::CrLf, true));
    }

    #[test]
    fn empty_file() {
        let d = decode(b"").unwrap();
        assert_eq!((d.text.as_str(), d.format, d.mixed_eol), ("", Format::default(), false));
        assert!(encode("", d.format).0.is_empty());
    }

    #[test]
    fn save_replaces_and_leaves_nothing_behind() {
        let dir = temp_dir("save");
        let path = dir.join("catatan.txt");
        let format = Format { encoding: Encoding::Utf8, eol: Eol::Lf };
        let (_, first) = save(&path, "satu", format).unwrap();
        let (_, second) = save(&path, "dua tiga", format).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "dua tiga");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        assert_ne!(first, second);
        std::fs::write(&path, "diubah program lain").unwrap();
        assert_ne!(Stamp::of(&path), second);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_read_only_file_is_not_touched() {
        let dir = temp_dir("readonly");
        let path = dir.join("kunci.txt");
        std::fs::write(&path, "asli").unwrap();
        let mut perm = std::fs::metadata(&path).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&path, perm.clone()).unwrap();
        let e = save(&path, "baru", Format::default()).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "asli");
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&path, perm).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
