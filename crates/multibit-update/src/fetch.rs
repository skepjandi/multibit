//! HTTPS to GitHub only. Redirects are followed by hand so every hop is checked against the
//! allow-list: release downloads redirect from github.com to a `githubusercontent.com` CDN.

use crate::UpdateError;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

const MAX_REDIRECTS: usize = 5;
/// Largest release-metadata or checksum body read into memory.
const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const API_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// `https://` URLs on GitHub's own hosts, with no credentials or custom port.
pub fn allowed_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if host.contains('@') || host.contains(':') {
        return false;
    }
    host == "api.github.com" || host == "github.com" || host.ends_with(".githubusercontent.com")
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent(concat!("multibit/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn open(
    agent: &ureq::Agent,
    first_url: &str,
    accept: &str,
) -> Result<ureq::http::Response<ureq::Body>, UpdateError> {
    let mut url = first_url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        if !allowed_url(&url) {
            return Err(UpdateError::Invalid(format!("refusing to fetch {url}")));
        }
        let response = agent
            .get(&url)
            .header("Accept", accept)
            .call()
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        let status = response.status().as_u16();
        if (300..400).contains(&status) {
            url = response
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| {
                    UpdateError::Network(format!("redirect without location ({status})"))
                })?
                .to_owned();
            continue;
        }
        return match status {
            200..=299 => Ok(response),
            403 | 429 => Err(UpdateError::Network(
                "GitHub is rate limiting this address; try again later".into(),
            )),
            _ => Err(UpdateError::Network(format!("GitHub answered {status}"))),
        };
    }
    Err(UpdateError::Network("too many redirects".into()))
}

/// GET `url` as JSON (the release API).
pub fn get_json<T: serde::de::DeserializeOwned>(url: &str) -> Result<T, UpdateError> {
    open(&agent(API_TIMEOUT), url, "application/vnd.github+json")?
        .body_mut()
        .read_json()
        .map_err(|e| UpdateError::Network(e.to_string()))
}

/// GET `url` as a small text file.
pub fn get_text(url: &str) -> Result<String, UpdateError> {
    let mut text = String::new();
    open(&agent(API_TIMEOUT), url, "text/plain, */*")?
        .body_mut()
        .as_reader()
        .take(MAX_TEXT_BYTES)
        .read_to_string(&mut text)
        .map_err(|e| UpdateError::Network(e.to_string()))?;
    Ok(text)
}

/// Downloads `url` to `dest`, calling `progress(done)` as bytes arrive. The file is kept only
/// if it is exactly `size` bytes and hashes to `sha256`; otherwise it is deleted.
pub fn download(
    url: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
    progress: &dyn Fn(u64),
) -> Result<(), UpdateError> {
    let result = download_unchecked(url, dest, size, sha256, progress);
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

fn download_unchecked(
    url: &str,
    dest: &Path,
    size: u64,
    sha256: &str,
    progress: &dyn Fn(u64),
) -> Result<(), UpdateError> {
    let mut response = open(&agent(DOWNLOAD_TIMEOUT), url, "application/octet-stream")?;
    // One byte beyond the advertised size is enough to know the server sent too much.
    let mut reader = response.body_mut().as_reader().take(size + 1);
    let mut file = std::fs::File::create(dest).map_err(|e| UpdateError::Io(e.to_string()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 64 * 1024];
    let mut done: u64 = 0;
    loop {
        let n = reader
            .read(&mut buffer)
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        file.write_all(&buffer[..n])
            .map_err(|e| UpdateError::Io(e.to_string()))?;
        done += n as u64;
        progress(done);
    }
    file.flush().map_err(|e| UpdateError::Io(e.to_string()))?;
    if done != size {
        return Err(UpdateError::Invalid(format!(
            "download is {done} bytes, the release says {size}"
        )));
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual != sha256 {
        return Err(UpdateError::Invalid(
            "the download does not match its published SHA-256; it was discarded".into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_github_over_https_is_allowed() {
        for ok in [
            "https://api.github.com/repos/skepjandi/multibit/releases/latest",
            "https://github.com/skepjandi/multibit/releases/download/v1/a.dmg",
            "https://release-assets.githubusercontent.com/github-production-release-asset/1?x=y",
            "https://GitHub.com/x",
        ] {
            assert!(allowed_url(ok), "{ok}");
        }
        for bad in [
            "http://github.com/x",
            "https://evil.example/github.com",
            "https://github.com.evil.example/x",
            "https://notgithub.com/x",
            "https://github.com@evil.example/x",
            "https://github.com:8443/x",
            "https://evilgithubusercontent.com/x",
            "//github.com/x",
            "",
        ] {
            assert!(!allowed_url(bad), "{bad}");
        }
    }
}
