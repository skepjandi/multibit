//! GitHub release JSON, version comparison and choosing the installer for this machine.

use crate::fetch::allowed_url;
use crate::UpdateError;
use serde::Deserialize;

/// Longest release-notes text handed to clients.
const MAX_NOTES_CHARS: usize = 4000;

/// `major.minor.patch`. Pre-release and build suffixes are ignored: `releases/latest` never
/// returns a pre-release, and this app's own version never carries one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
}

impl Version {
    /// Accepts `1.2.3` and `v1.2.3`.
    pub fn parse(text: &str) -> Option<Self> {
        let core = text
            .trim()
            .trim_start_matches('v')
            .split(['-', '+'])
            .next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        parts.next().is_none().then_some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Deserialize)]
pub struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

#[derive(Debug, Deserialize)]
struct RawAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
    /// `sha256:<hex>`; GitHub computes it for assets uploaded after mid-2025.
    #[serde(default)]
    digest: Option<String>,
}

/// The installer file for this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installer {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Lowercase hex SHA-256 from the release API, when GitHub supplied one.
    pub sha256: Option<String>,
    /// The release's `.sha256` file, used when the API gave no digest.
    pub checksum_url: Option<String>,
}

/// A published release as the daemon reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Latest {
    pub version: Version,
    pub release_url: String,
    pub notes: String,
    pub published_at: Option<String>,
    /// `None` when the release has no installer for this OS and architecture.
    pub installer: Option<Installer>,
}

/// File names `scripts/package-macos.sh` produces for `version`.
fn macos_names(version: &Version, arch: &str) -> Option<(String, String)> {
    let arch = match arch {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => return None,
    };
    let stem = format!("MultiBit-{version}-macos-{arch}");
    Some((format!("{stem}.dmg"), format!("{stem}.sha256")))
}

fn clean_digest(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?.to_ascii_lowercase();
    is_sha256_hex(&hex).then_some(hex)
}

pub fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Reads the checksum for `file` out of `shasum -a 256` output (`<hex>  <name>` per line).
pub fn checksum_for(listing: &str, file: &str) -> Option<String> {
    listing.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let hex = fields.next()?;
        let name = fields.next()?.trim_start_matches('*');
        (name == file && is_sha256_hex(hex)).then(|| hex.to_ascii_lowercase())
    })
}

/// Turns the API answer into what clients need. Drafts and pre-releases are refused.
pub fn latest_from(release: Release, os: &str, arch: &str) -> Result<Latest, UpdateError> {
    if release.draft || release.prerelease {
        return Err(UpdateError::Invalid(
            "the newest release is a draft or pre-release".into(),
        ));
    }
    let version = Version::parse(&release.tag_name).ok_or_else(|| {
        UpdateError::Invalid(format!("unrecognised release tag {:?}", release.tag_name))
    })?;
    if !allowed_url(&release.html_url) {
        return Err(UpdateError::Invalid("release page is not on GitHub".into()));
    }
    let installer = (os == "macos")
        .then(|| macos_names(&version, arch))
        .flatten()
        .and_then(|(dmg, checksums)| {
            let asset = release.assets.iter().find(|a| a.name == dmg)?;
            allowed_url(&asset.browser_download_url).then_some(())?;
            Some(Installer {
                name: dmg,
                url: asset.browser_download_url.clone(),
                size: asset.size,
                sha256: asset.digest.as_deref().and_then(clean_digest),
                checksum_url: release
                    .assets
                    .iter()
                    .find(|a| a.name == checksums)
                    .map(|a| a.browser_download_url.clone())
                    .filter(|url| allowed_url(url)),
            })
        });
    Ok(Latest {
        version,
        release_url: release.html_url,
        notes: release
            .body
            .unwrap_or_default()
            .chars()
            .take(MAX_NOTES_CHARS)
            .collect(),
        published_at: release.published_at,
        installer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, assets: serde_json::Value) -> Release {
        serde_json::from_value(json!({
            "tag_name": tag,
            "html_url": format!("https://github.com/skepjandi/multibit/releases/tag/{tag}"),
            "body": "notes",
            "published_at": "2026-11-29T00:00:00Z",
            "assets": assets,
        }))
        .unwrap()
    }

    const HEX: &str = "99edba31d0f2ba6aed937fc1d0804bdb42c4cd70a669c6d7f4c0bd2f0fdf9d1e";

    #[test]
    fn versions_compare_numerically_not_textually() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.0.10") > v("0.0.9"));
        assert!(v("v0.1.0") > v("0.0.99"));
        assert_eq!(v("1.2.3-rc1"), v("1.2.3"));
        assert_eq!(v("v1.2.3").to_string(), "1.2.3");
        for bad in ["", "1.2", "1.2.3.4", "x.y.z", "1.2.-3"] {
            assert!(Version::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn picks_this_architectures_dmg_with_its_digest() {
        let assets = json!([
            { "name": "multibit-0.0.3-macos-arm64-cli.tar.gz", "size": 1,
              "browser_download_url": "https://github.com/x/y/releases/download/v0.0.3/cli.tar.gz" },
            { "name": "MultiBit-0.0.3-macos-arm64.dmg", "size": 150,
              "browser_download_url": "https://github.com/x/y/releases/download/v0.0.3/MultiBit-0.0.3-macos-arm64.dmg",
              "digest": format!("sha256:{}", HEX.to_uppercase()) },
            { "name": "MultiBit-0.0.3-macos-arm64.sha256", "size": 2,
              "browser_download_url": "https://github.com/x/y/releases/download/v0.0.3/MultiBit-0.0.3-macos-arm64.sha256" },
        ]);
        let latest = latest_from(release("v0.0.3", assets), "macos", "aarch64").unwrap();
        let installer = latest.installer.unwrap();
        assert_eq!(installer.name, "MultiBit-0.0.3-macos-arm64.dmg");
        assert_eq!(installer.size, 150);
        assert_eq!(installer.sha256.as_deref(), Some(HEX));
        assert!(installer.checksum_url.is_some());
        assert_eq!(latest.version.to_string(), "0.0.3");
    }

    #[test]
    fn no_installer_for_other_systems_or_a_missing_dmg() {
        let assets = json!([{ "name": "MultiBit-0.0.3-macos-arm64.dmg", "size": 1,
            "browser_download_url": "https://github.com/x/y/a.dmg" }]);
        assert!(
            latest_from(release("v0.0.3", assets.clone()), "linux", "x86_64")
                .unwrap()
                .installer
                .is_none()
        );
        assert!(latest_from(release("v0.0.3", assets), "macos", "x86_64")
            .unwrap()
            .installer
            .is_none());
    }

    #[test]
    fn refuses_foreign_hosts_drafts_and_odd_tags() {
        let off_site = json!([{ "name": "MultiBit-0.0.3-macos-arm64.dmg", "size": 1,
            "browser_download_url": "https://evil.example/a.dmg" }]);
        let latest = latest_from(release("v0.0.3", off_site), "macos", "aarch64").unwrap();
        assert!(latest.installer.is_none());
        assert!(latest_from(release("nightly", json!([])), "macos", "aarch64").is_err());
        let mut draft = release("v0.0.3", json!([]));
        draft.draft = true;
        assert!(latest_from(draft, "macos", "aarch64").is_err());
        let mut elsewhere = release("v0.0.3", json!([]));
        elsewhere.html_url = "https://evil.example/r".into();
        assert!(latest_from(elsewhere, "macos", "aarch64").is_err());
    }

    #[test]
    fn reads_a_checksum_from_shasum_output() {
        let listing = format!(
            "{HEX}  MultiBit-0.0.3-macos-arm64.dmg\n{}  other.tar.gz\n",
            "a".repeat(64)
        );
        assert_eq!(
            checksum_for(&listing, "MultiBit-0.0.3-macos-arm64.dmg").as_deref(),
            Some(HEX)
        );
        assert!(checksum_for(&listing, "missing").is_none());
        assert!(checksum_for("zz  MultiBit.dmg", "MultiBit.dmg").is_none());
    }
}
