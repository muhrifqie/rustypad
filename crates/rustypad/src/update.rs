//! New versions: the newest release on GitHub is asked for, fetched, checked against its published hash, and installs itself
//! over this one.

use gpui_kit::Global;

/// What the status bar says about new versions.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Update {
    #[default]
    None,
    Ready(Release),
    Fetching(Release),
    /// In place: it runs from the next start.
    Installed(String),
}

impl Global for Update {}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

pub const PAGE: &str = "https://github.com/muhrifqie/rustypad/releases/latest";

#[cfg(any(windows, test))]
fn parts(version: &str) -> Option<[u32; 3]> {
    let mut all = version.trim_start_matches('v').split('.').map(|n| n.parse().ok());
    let parts = [all.next()??, all.next()??, all.next()??];
    all.next().is_none().then_some(parts)
}

/// The release in GitHub's answer, when it is newer than `ours` and carries an installer with a hash.
#[cfg(any(windows, test))]
fn read(answer: &str, ours: &str) -> Result<Option<Release>, String> {
    const FROM: &str = "https://github.com/muhrifqie/rustypad/releases/download/";
    let odd = || "Jawaban GitHub tidak dikenali".to_string();
    let all: serde_json::Value = serde_json::from_str(answer).map_err(|_| odd())?;
    let tag = all["tag_name"].as_str().ok_or_else(odd)?;
    let (new, old) = (parts(tag).ok_or_else(odd)?, parts(ours).ok_or_else(odd)?);
    if new <= old {
        return Ok(None);
    }
    let version = tag.trim_start_matches('v').to_string();
    let name = format!("RustyPad-Setup-{version}.exe");
    // (while a release is being published its file is not there yet)
    let Some(file) = all["assets"].as_array().into_iter().flatten().find(|a| a["name"] == name.as_str()) else { return Ok(None) };
    let url = file["browser_download_url"].as_str().filter(|u| u.starts_with(FROM)).ok_or_else(odd)?.to_string();
    let Some(sha256) = file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).filter(|d| d.len() == 64) else { return Ok(None) };
    Ok(Some(Release { version, url, sha256: sha256.to_lowercase(), size: file["size"].as_u64().unwrap_or(0) }))
}

#[cfg(windows)]
pub use real::{check, install, installed_here};

#[cfg(windows)]
mod real {
    use std::time::Duration;

    use super::{Release, read};

    const ASK: &str = "https://api.github.com/repos/muhrifqie/rustypad/releases/latest";
    const LARGEST: u64 = 300 << 20;

    fn agent(seconds: u64) -> ureq::Agent {
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(seconds))).user_agent("RustyPad").build().into()
    }

    fn say(e: ureq::Error) -> String {
        match e {
            ureq::Error::StatusCode(403 | 429) => "GitHub sedang membatasi permintaan. Coba lagi nanti.".into(),
            ureq::Error::StatusCode(code) => format!("GitHub menjawab dengan kesalahan {code}."),
            e => format!("GitHub tidak bisa dihubungi. Cek koneksi internet. ({e})"),
        }
    }

    pub fn check() -> Result<Option<Release>, String> {
        let mut answer = agent(20).get(ASK).header("Accept", "application/vnd.github+json").call().map_err(say)?;
        read(&answer.body_mut().read_to_string().map_err(say)?, env!("CARGO_PKG_VERSION"))
    }

    /// Whether this is the installed program: only that one can be replaced.
    pub fn installed_here() -> bool {
        let exe = std::env::current_exe().ok();
        exe.as_deref().and_then(|e| e.parent()).zip(crate::setup::place()).is_some_and(|(here, place)| crate::document::same_path(here, &place))
    }

    /// The installer, when it is the one that was published.
    fn fetch(new: &Release) -> Result<Vec<u8>, String> {
        let mut answer = agent(900).get(&new.url).call().map_err(say)?;
        let data = answer.body_mut().with_config().limit(LARGEST).read_to_vec().map_err(say)?;
        let hash: String = ring::digest::digest(&ring::digest::SHA256, &data).as_ref().iter().map(|b| format!("{b:02x}")).collect();
        if hash != new.sha256 {
            return Err("Unduhan tidak cocok dengan yang diterbitkan, jadi tidak dipasang. Coba lagi nanti.".into());
        }
        Ok(data)
    }

    /// Fetches the installer and lets it put itself in this program's place.
    pub fn install(new: &Release) -> Result<(), String> {
        let wrong = |e: std::io::Error| format!("Pembaruan gagal dipasang: {e}");
        let data = fetch(new)?;
        let dir = crate::setup::place().ok_or("RustyPad belum terpasang di komputer ini.")?;
        let file = inal_ui::paths::data_dir().join("pembaruan.exe");
        std::fs::write(&file, data).map_err(wrong)?;
        let done = std::process::Command::new(&file).arg("--install").arg(&dir).status();
        let _ = std::fs::remove_file(&file);
        match done.map_err(wrong)?.success() {
            true => Ok(()),
            false => Err("Pembaruan gagal dipasang. Coba pasang dari halaman rilis.".into()),
        }
    }

    #[cfg(test)]
    mod tests {
        /// Asks GitHub and fetches the newest installer: run it by name.
        #[test]
        #[ignore = "needs the internet"]
        fn the_newest_release_can_be_fetched() {
            let mut answer = super::agent(20).get(super::ASK).call().unwrap();
            let new = super::read(&answer.body_mut().read_to_string().unwrap(), "0.1.0").unwrap().unwrap();
            assert!(super::fetch(&new).unwrap().starts_with(b"MZ"));
            assert!(super::fetch(&super::Release { sha256: "0".repeat(64), ..new }).is_err());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{parts, read};

    fn answer(tag: &str, url: &str) -> String {
        let hash = "AB".repeat(32);
        format!(r#"{{"tag_name":"{tag}","assets":[{{"name":"RustyPad-Setup-0.10.0.exe","size":7,"digest":"sha256:{hash}","browser_download_url":"{url}"}}]}}"#)
    }

    #[test]
    fn takes_only_what_is_newer_and_ours() {
        let good = "https://github.com/muhrifqie/rustypad/releases/download/v0.10.0/RustyPad-Setup-0.10.0.exe";
        let found = read(&answer("v0.10.0", good), "0.9.2").unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.sha256), ("0.10.0", "ab".repeat(32)));
        assert_eq!(read(&answer("v0.10.0", good), "0.10.0"), Ok(None));
        assert!(read(&answer("v0.10.0", "https://contoh.com/a.exe"), "0.9.2").is_err());
        assert_eq!(read(&answer("v0.11.0", good), "0.9.2"), Ok(None));
        assert!(read("<html>", "0.9.2").is_err());
        assert!(parts("0.10.0") > parts("0.9.9"));
        assert_eq!(parts("v1.2"), None);
    }
}
