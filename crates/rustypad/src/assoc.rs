//! RustyPad as a program Windows can open text files with. Only the user can make it the default (Windows guards that
//! choice), so this registers it and shows the page of Windows' settings where it is picked. All in HKEY_CURRENT_USER.

use std::io;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_PROGID, AssocQueryStringW, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::{HSTRING, PWSTR, w};

const KIND: &str = "RustyPad.Text";
const CLASS: &str = r"Software\Classes\RustyPad.Text";
const APP: &str = r"Software\Classes\Applications\rustypad.exe";
const HOME: &str = r"Software\RustyPad";
const CAPABILITIES: &str = r"Software\RustyPad\Capabilities";
const APP_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\rustypad.exe";
const REGISTERED: &str = r"Software\RegisteredApplications";

/// Windows' page with RustyPad's file types.
pub const CHOOSE: &str = "ms-settings:defaultapps?registeredAppUser=RustyPad";

const TYPES: [&str; 17] = [
    ".txt", ".log", ".ini", ".cfg", ".conf", ".inf", ".nfo", ".md", ".csv", ".tsv", ".json", ".xml", ".yaml", ".yml", ".toml", ".sql", ".srt",
];

/// Whether a double click on a .txt file opens RustyPad.
pub fn is_default() -> bool {
    let mut buf = [0u16; 128];
    let mut len = buf.len() as u32;
    // The shell asks COM, which crashes now and then on a thread that has not started it.
    // SAFETY: `len` is the buffer's length in characters; what was started is ended on the same thread.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_PROGID, w!(".txt"), None, Some(PWSTR(buf.as_mut_ptr())), &mut len) };
    if com.is_ok() {
        unsafe { CoUninitialize() };
    }
    found.is_ok() && String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)]) == KIND
}

/// Makes the program at `exe` one that Windows offers for text files.
pub fn register(exe: &Path) -> io::Result<()> {
    let exe = exe.display().to_string();
    let open = format!("\"{exe}\" \"%1\"");
    let icon = format!("\"{exe}\",0");
    for (key, name, value) in [
        (CLASS.to_string(), "", "Dokumen teks"),
        (format!(r"{CLASS}\DefaultIcon"), "", &icon),
        (format!(r"{CLASS}\Application"), "ApplicationName", "RustyPad"),
        (format!(r"{CLASS}\shell\open\command"), "", &open),
        (APP.to_string(), "FriendlyAppName", "RustyPad"),
        (format!(r"{APP}\DefaultIcon"), "", &icon),
        (format!(r"{APP}\shell\open\command"), "", &open),
        (CAPABILITIES.to_string(), "ApplicationName", "RustyPad"),
        (CAPABILITIES.to_string(), "ApplicationDescription", "Editor teks"),
        (CAPABILITIES.to_string(), "ApplicationIcon", &icon),
        (APP_PATH.to_string(), "", &exe),
        (REGISTERED.to_string(), "RustyPad", CAPABILITIES),
    ] {
        set(&key, name, value)?;
    }
    for ext in TYPES {
        set(&format!(r"{CAPABILITIES}\FileAssociations"), ext, KIND)?;
        set(&format!(r"{APP}\SupportedTypes"), ext, "")?;
        set(&format!(r"Software\Classes\{ext}\OpenWithProgids"), KIND, "")?;
    }
    tell_windows();
    Ok(())
}

/// Takes back all that `register` wrote; text files then open with what Windows had before.
pub fn unregister() -> io::Result<()> {
    for key in [CLASS, APP, HOME, APP_PATH] {
        remove(key)?;
    }
    forget(REGISTERED, "RustyPad")?;
    for ext in TYPES {
        forget(&format!(r"Software\Classes\{ext}\OpenWithProgids"), KIND)?;
    }
    tell_windows();
    Ok(())
}

/// Deletes a key with all in it.
pub fn remove(key: &str) -> io::Result<()> {
    // SAFETY: plain call with a valid string
    gone(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) })
}

pub fn set(key: &str, name: &str, value: &str) -> io::Result<()> {
    let wide: Vec<u16> = value.encode_utf16().chain([0]).collect();
    // SAFETY: the data is a zero-ended string and its length is given in bytes
    let done = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(wide.as_ptr().cast()), (wide.len() * 2) as u32) };
    done.ok().map_err(io::Error::from)
}

pub fn get(key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = size_of_val(&buf) as u32;
    // SAFETY: `len` is the buffer's length in bytes
    let done = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)) };
    done.is_ok().then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

fn forget(key: &str, name: &str) -> io::Result<()> {
    // SAFETY: plain call with valid strings
    gone(unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) })
}

fn gone(done: WIN32_ERROR) -> io::Result<()> {
    if done == ERROR_FILE_NOT_FOUND { Ok(()) } else { done.ok().map_err(io::Error::from) }
}

/// Explorer reads the file types again.
fn tell_windows() {
    // SAFETY: this event takes no items
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}
