//! One RustyPad at a time per data folder, or two would write over each other's unsaved text. A second start hands its
//! files to the first and ends.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

use futures::channel::mpsc::{UnboundedReceiver, unbounded};

/// Held while the program runs; Windows lets go of it after a crash too.
pub struct Instance {
    _lock: Option<File>,
    /// The files of every later start (none: only come to the front).
    pub requests: UnboundedReceiver<Vec<PathBuf>>,
}

/// `None`: another RustyPad runs and has taken `files` over.
pub fn claim(dir: &Path, files: &[PathBuf]) -> Option<Instance> {
    let lock = match lock(dir) {
        Ok(lock) => Some(lock),
        Err(TryLockError::WouldBlock) => match hand_over(dir, files) {
            Ok(()) => return None,
            // going on would have two programs write over each other's unsaved text
            Err(e) => {
                log::warn!("handing the files over: {e}");
                refuse();
                return None;
            }
        },
        Err(TryLockError::Error(e)) => {
            log::warn!("locking {}: {e}", dir.display());
            None
        }
    };
    let (tx, requests) = unbounded();
    let dir = dir.to_path_buf();
    #[cfg(windows)]
    std::thread::spawn(move || {
        let Some(bell) = bell::Bell::new(&dir) else { return };
        loop {
            for files in take_requests(&dir) {
                if tx.unbounded_send(files).is_err() {
                    return;
                }
            }
            bell.wait();
        }
    });
    #[cfg(not(windows))]
    let _ = (tx, dir);
    Some(Instance { _lock: lock, requests })
}

fn refuse() {
    #[cfg(windows)]
    // SAFETY: plain call
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONINFORMATION, MessageBoxW};
        let text = windows::core::w!("RustyPad sudah berjalan tetapi tidak menjawab, mungkin sebagai administrator. Tutup dulu yang itu, lalu coba lagi.");
        MessageBoxW(None, text, windows::core::w!("RustyPad"), MB_ICONINFORMATION);
    }
}

fn lock(dir: &Path) -> Result<File, TryLockError> {
    std::fs::create_dir_all(dir).map_err(TryLockError::Error)?;
    let f = File::options().create(true).truncate(false).write(true).open(dir.join("lock")).map_err(TryLockError::Error)?;
    f.try_lock()?;
    Ok(f)
}

fn hand_over(dir: &Path, files: &[PathBuf]) -> io::Result<()> {
    let text: Vec<_> = files.iter().map(|f| f.to_string_lossy()).collect();
    let name = format!("{}.txt", crate::session::new_id());
    inal_ui::paths::write_atomic(&dir.join("requests").join(name), text.join("\n").as_bytes())?;
    #[cfg(windows)]
    bell::Bell::new(dir).ok_or_else(io::Error::last_os_error)?.ring();
    Ok(())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn take_requests(dir: &Path) -> Vec<Vec<PathBuf>> {
    let Ok(entries) = std::fs::read_dir(dir.join("requests")) else { return Vec::new() };
    let mut names: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "txt")).collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            let _ = std::fs::remove_file(&p);
            Some(text.lines().map(PathBuf::from).collect())
        })
        .collect()
}

#[cfg(windows)]
mod bell {
    use std::hash::{DefaultHasher, Hash as _, Hasher as _};
    use std::path::Path;

    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use windows::core::HSTRING;

    /// A named event: waiting for it costs nothing. Opening it makes it when it is not there yet.
    pub struct Bell(HANDLE);

    impl Bell {
        pub fn new(dir: &Path) -> Option<Self> {
            let mut h = DefaultHasher::new();
            dir.to_string_lossy().to_lowercase().hash(&mut h);
            let name = HSTRING::from(format!("Local\\RustyPad-{:016x}", h.finish()));
            // SAFETY: plain call; the handle is closed on drop
            unsafe { CreateEventW(None, false, false, &name) }.ok().map(Bell)
        }

        pub fn ring(&self) {
            // SAFETY: the handle is open. This program was just started by the user, so it may pass the foreground on.
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(self.0);
            }
        }

        pub fn wait(&self) {
            // SAFETY: the handle is open
            unsafe { WaitForSingleObject(self.0, INFINITE) };
        }
    }

    impl Drop for Bell {
        fn drop(&mut self) {
            // SAFETY: opened in `new`, closed once
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use futures::StreamExt as _;

    #[test]
    fn a_second_start_hands_its_files_over() {
        let d = std::env::temp_dir().join(format!("rustypad-instance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut first = claim(&d, &[]).expect("nobody else runs");
        let files = [PathBuf::from(r"D:\a b\é.txt"), PathBuf::from(r"D:\c.txt")];
        assert!(claim(&d, &files).is_none());
        assert_eq!(futures::executor::block_on(first.requests.next()), Some(files.to_vec()));
        drop(first);
        assert!(claim(&d, &[]).is_some());
    }
}
