//! Where RustyPad keeps its files: `%APPDATA%\rustypad` on Windows (`RUSTYPAD_CONFIG_DIR` overrides it, for tests and
//! portable copies).

use std::path::PathBuf;

/// The data folder. Not created here: writers create it when they first save.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("RUSTYPAD_CONFIG_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    if cfg!(target_family = "wasm") {
        return PathBuf::from("/rustypad");
    }
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("rustypad")
}

/// `settings.toml`: what the user chose (see `settings::Settings`).
pub fn settings_file() -> PathBuf {
    data_dir().join("settings.toml")
}

/// Writes a file through a temporary next to it, so a crash or a power cut never leaves half a file. Creates the folder.
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut file = std::fs::File::create(&tmp)?;
    std::io::Write::write_all(&mut file, bytes)?;
    // on the disk before the name changes hands, or the power going then leaves an empty file
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}
