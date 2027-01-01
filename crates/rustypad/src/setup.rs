//! The program is its own installer: under a name with "setup" in it, it offers to install itself for this user, with no
//! administrator and nothing else to download.

use std::io;
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_LocalAppData, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, MESSAGEBOX_STYLE, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{GUID, HSTRING, Interface as _, w};

use crate::assoc;

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\RustyPad";
const NO_WINDOW: u32 = 0x0800_0000;

/// Does what the command line or the program's own name asks for. `false`: start the editor.
pub fn run() -> bool {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    let named_setup = || std::env::current_exe().is_ok_and(|e| e.file_stem().is_some_and(|s| s.to_string_lossy().to_lowercase().contains("setup")));
    let done = match args.first().map(String::as_str) {
        Some("--install") => match args.get(1) {
            Some(dir) => install(Path::new(dir)).map(drop),
            None => Err(io::Error::other("--install <folder>")),
        },
        Some("--uninstall") => ask_uninstall(),
        None if named_setup() => ask_install(),
        _ => return false,
    };
    if let Err(e) = done {
        say(&format!("Tidak berhasil: {e}"), MB_OK | MB_ICONERROR);
        std::process::exit(1);
    }
    true
}

/// Where RustyPad is installed.
pub fn place() -> Option<PathBuf> {
    assoc::get(UNINSTALL, "InstallLocation").filter(|p| !p.is_empty()).map(PathBuf::from)
}

fn ask_install() -> io::Result<()> {
    let text = concat!("Pasang RustyPad ", env!("CARGO_PKG_VERSION"), " di komputer ini?\n\nTidak perlu hak administrator. Bisa dihapus lewat Setelan Windows > Aplikasi.");
    if !say(text, MB_YESNO | MB_ICONQUESTION) {
        return Ok(());
    }
    let exe = install(&folder(&FOLDERID_LocalAppData)?.join(r"Programs\RustyPad"))?;
    Command::new(&exe).spawn()?;
    if say("RustyPad terpasang.\n\nJadikan pembuka berkas .txt, pengganti Notepad? Windows akan membuka halaman untuk memilihnya.", MB_YESNO | MB_ICONINFORMATION) {
        // SAFETY: plain call with valid strings
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(assoc::CHOOSE), None, None, SW_SHOWNORMAL) };
    }
    Ok(())
}

/// Copies this program into `dir`, and tells Windows about it.
fn install(dir: &Path) -> io::Result<PathBuf> {
    let exe = dir.join("rustypad.exe");
    std::fs::create_dir_all(dir)?;
    let old = dir.join("rustypad-old.exe");
    let _ = std::fs::remove_file(&old);
    // a program that runs can be renamed, not overwritten
    if exe.exists() && std::fs::remove_file(&exe).is_err() {
        std::fs::rename(&exe, &old)?;
    }
    std::fs::copy(std::env::current_exe()?, &exe)?;
    for place in [&FOLDERID_Programs, &FOLDERID_Desktop] {
        link(&folder(place)?.join("RustyPad.lnk"), &exe)?;
    }
    assoc::register(&exe)?;
    let shown = exe.display().to_string();
    for (name, value) in [
        ("DisplayName", "RustyPad"),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", "Waroengku"),
        ("DisplayIcon", &shown),
        ("InstallLocation", &dir.display().to_string()),
        ("UninstallString", &format!("\"{shown}\" --uninstall")),
    ] {
        assoc::set(UNINSTALL, name, value)?;
    }
    Ok(exe)
}

fn ask_uninstall() -> io::Result<()> {
    if !say("Hapus RustyPad dari komputer ini?\n\nTutup dulu RustyPad yang terbuka. Berkas, teks yang belum disimpan, dan pengaturanmu tidak dihapus.", MB_YESNO | MB_ICONQUESTION) {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    for place in [&FOLDERID_Programs, &FOLDERID_Desktop] {
        let _ = std::fs::remove_file(folder(place)?.join("RustyPad.lnk"));
    }
    assoc::unregister()?;
    assoc::remove(UNINSTALL)?;
    // a program cannot delete itself: a shell does it a moment later, and takes the folder only if it is empty
    if let Some(dir) = exe.parent() {
        Command::new("cmd")
            .raw_arg(r#"/c ping -n 3 127.0.0.1 >nul & del /q rustypad.exe rustypad-old.exe & cd .. & rmdir "%RUSTYPAD_DIR%""#)
            .env("RUSTYPAD_DIR", dir)
            .current_dir(dir)
            .creation_flags(NO_WINDOW)
            .spawn()?;
    }
    Ok(())
}

fn link(at: &Path, exe: &Path) -> io::Result<()> {
    // SAFETY: COM is started on this thread, and every string outlives its call
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(exe))?;
        link.SetDescription(w!("Editor teks"))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)?;
    }
    Ok(())
}

fn folder(id: &GUID) -> io::Result<PathBuf> {
    // SAFETY: the returned string is freed after it is copied
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let copy = path.to_string().map_err(io::Error::other);
        CoTaskMemFree(Some(path.as_ptr().cast()));
        copy.map(PathBuf::from)
    }
}

/// Shows a message; whether "Yes" was chosen.
fn say(text: &str, style: MESSAGEBOX_STYLE) -> bool {
    // SAFETY: plain call with valid strings
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("RustyPad"), style) == IDYES }
}
