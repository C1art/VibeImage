//! Update check, and downloads that are checked before anything uses them.

use std::{
    fmt, fs, io,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use ureq::Agent;

const LATEST_RELEASE: &str = "https://api.github.com/repos/C1art/VibeImage/releases/latest";
const INSTALLER_SUFFIX: &str = "-setup.exe";
const MAX_INSTALLER_BYTES: u64 = 300 * 1024 * 1024;

/// A release newer than the running app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub installer_url: String,
    /// What is new, as written on GitHub.
    pub notes: String,
    /// Of the installer, in bytes.
    pub size: u64,
    /// As published by GitHub, in hexadecimal.
    sha256: String,
}

#[derive(Debug)]
pub enum UpdateError {
    Network(Box<ureq::Error>),
    Io(io::Error),
    /// GitHub's answer wasn't what the app understands.
    UnexpectedAnswer(String),
    /// The downloaded file isn't the expected one.
    WrongChecksum,
    Cancelled,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network(error) => write!(f, "{error}"),
            Self::Io(error) => write!(f, "{error}"),
            Self::UnexpectedAnswer(reason) => write!(f, "unexpected answer: {reason}"),
            Self::Cancelled => write!(f, "the download was cancelled"),
            Self::WrongChecksum => write!(f, "the download is damaged"),
        }
    }
}

impl std::error::Error for UpdateError {}

impl From<ureq::Error> for UpdateError {
    fn from(error: ureq::Error) -> Self {
        Self::Network(Box::new(error))
    }
}

impl From<io::Error> for UpdateError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
    digest: Option<String>,
}

/// Asks GitHub for the latest release. `None` if there is nothing newer than `current`.
pub fn check(current: &Version) -> Result<Option<Update>, UpdateError> {
    check_at(LATEST_RELEASE, current)
}

fn check_at(url: &str, current: &Version) -> Result<Option<Update>, UpdateError> {
    let mut response = match agent().get(url).call() {
        Ok(response) => response,
        // Nothing has been released yet.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let release: Release = serde_json::from_reader(response.body_mut().as_reader().take(1 << 20))
        .map_err(|error| UpdateError::UnexpectedAnswer(error.to_string()))?;
    find_update(release, current)
}

fn find_update(release: Release, current: &Version) -> Result<Option<Update>, UpdateError> {
    let tag = release.tag_name.trim_start_matches('v');
    let version = Version::parse(tag)
        .map_err(|error| UpdateError::UnexpectedAnswer(format!("version {tag:?}: {error}")))?;
    if version <= *current {
        return Ok(None);
    }
    // Without an installer or its checksum there is nothing that can safely be offered.
    let installer = release.assets.into_iter().find_map(|asset| {
        let sha256 = asset.digest?.strip_prefix("sha256:")?.to_ascii_lowercase();
        asset.name.ends_with(INSTALLER_SUFFIX).then_some((
            asset.browser_download_url,
            asset.size,
            sha256,
        ))
    });
    Ok(installer.map(|(installer_url, size, sha256)| Update {
        version,
        installer_url,
        size,
        notes: release.body.unwrap_or_default().trim().to_owned(),
        sha256,
    }))
}

/// Downloads the installer into `folder` and checks that it is the published file.
///
/// `progress` gets the number of bytes so far, and returns whether to go on.
pub fn download(
    update: &Update,
    folder: &Path,
    progress: impl FnMut(u64) -> bool,
) -> Result<PathBuf, UpdateError> {
    let path = folder.join(format!("VibeImage-{}{INSTALLER_SUFFIX}", update.version));
    // Nobody should run an outdated or damaged installer by accident.
    let _ = fs::remove_file(&path);
    let download = Download {
        url: &update.installer_url,
        sha256: &update.sha256,
        max_bytes: MAX_INSTALLER_BYTES,
    };
    download.save(&path, progress)?;
    Ok(path)
}

/// A file whose content is known in advance.
#[derive(Clone, Copy, Debug)]
pub struct Download<'a> {
    pub url: &'a str,
    /// In lowercase hexadecimal.
    pub sha256: &'a str,
    pub max_bytes: u64,
}

impl Download<'_> {
    /// Only a complete and correct file ever appears at `path`.
    ///
    /// `progress` gets the number of bytes so far, and returns whether to go on.
    pub fn save(&self, path: &Path, progress: impl FnMut(u64) -> bool) -> Result<(), UpdateError> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let mut response = agent().get(self.url).call()?;
        let body = response.body_mut().with_config().limit(self.max_bytes);
        // Always the same name, so that nothing piles up when the app is closed too early.
        let unfinished = path.with_extension("part");
        let result = write_verified(body.reader(), &unfinished, self.sha256, progress)
            .and_then(|()| Ok(fs::rename(&unfinished, path)?));
        if result.is_err() {
            let _ = fs::remove_file(&unfinished);
        }
        result
    }
}

fn write_verified(
    mut source: impl Read,
    path: &Path,
    sha256: &str,
    mut progress: impl FnMut(u64) -> bool,
) -> Result<(), UpdateError> {
    let mut file = fs::File::create(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    let mut total = 0;
    loop {
        let length = source.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hasher.update(&buffer[..length]);
        file.write_all(&buffer[..length])?;
        total += length as u64;
        if !progress(total) {
            return Err(UpdateError::Cancelled);
        }
    }
    file.sync_all()?;
    if hexadecimal(&hasher.finalize()) == sha256 {
        Ok(())
    } else {
        Err(UpdateError::WrongChecksum)
    }
}

/// `sha256` is in lowercase hexadecimal.
pub fn has_checksum(content: &[u8], sha256: &str) -> bool {
    hexadecimal(&Sha256::digest(content)) == sha256
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn agent() -> Agent {
    let config = Agent::config_builder()
        .user_agent("VibeImage")
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .timeout_recv_body(Some(Duration::from_secs(600)));
    #[cfg(windows)]
    let config = {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        config.tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
    };
    config.build().new_agent()
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    /// Answers one request and returns its address.
    fn serve(status: &'static str, body: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
            );
        });
        format!("http://{address}/")
    }

    fn release(version: &str) -> String {
        format!(
            r#"{{"tag_name": "v{version}", "body": "\n", "assets": [
                {{"name": "notes.txt", "browser_download_url": "x", "digest": "sha256:00"}},
                {{"name": "VibeImage-{version}-setup.exe", "browser_download_url": "http://y",
                  "digest": "sha256:{HELLO_SHA256}"}}]}}"#
        )
    }

    #[test]
    fn only_newer_releases_are_offered() {
        let current = Version::new(0, 9, 0);
        let update = check_at(&serve("200 OK", release("0.10.0")), &current)
            .unwrap()
            .unwrap();
        assert_eq!(update.version, Version::new(0, 10, 0));
        assert_eq!(update.installer_url, "http://y");
        for (status, body) in [
            ("200 OK", release("0.9.0")),
            ("200 OK", release("0.8.9")),
            ("404 Not Found", String::new()),
        ] {
            assert_eq!(check_at(&serve(status, body), &current).unwrap(), None);
        }
        assert!(check_at(&serve("200 OK", "<html>".into()), &current).is_err());
    }

    #[test]
    fn damaged_and_cancelled_downloads_are_deleted() {
        let folder = std::env::temp_dir().join(format!("vibeimage-update-{}", std::process::id()));
        let update = |body: &str| Update {
            version: Version::new(1, 0, 0),
            installer_url: serve("200 OK", body.into()),
            notes: String::new(),
            size: 5,
            sha256: HELLO_SHA256.into(),
        };
        let path = download(&update("hello"), &folder, |_| true).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"hello");
        let damaged = download(&update("hellO"), &folder, |_| true);
        assert!(matches!(damaged, Err(UpdateError::WrongChecksum)));
        assert!(!path.exists());

        let save = |max_bytes, goes_on| {
            Download {
                url: &serve("200 OK", "hello".into()),
                sha256: HELLO_SHA256,
                max_bytes,
            }
            .save(&path, |_| goes_on)
        };
        let cancelled = save(5, false);
        assert!(save(4, true).is_err());
        assert!(matches!(cancelled, Err(UpdateError::Cancelled)));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        save(5, true).unwrap();
        fs::remove_dir_all(&folder).unwrap();
    }

    /// Shows that encrypted connections work with what the system provides.
    #[test]
    #[ignore = "needs the network and Windows"]
    fn github_can_be_reached() {
        match check(&Version::new(0, 0, 0)) {
            Ok(_) => {}
            // Being refused for too many requests still proves the connection.
            Err(UpdateError::Network(error)) => {
                assert!(
                    matches!(*error, ureq::Error::StatusCode(403 | 429)),
                    "{error}"
                );
            }
            Err(error) => panic!("{error}"),
        }
    }
}
