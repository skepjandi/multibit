//! Free online wallpaper sources (Wallhaven, Bing daily image): search and download into the
//! library. Only fixed HTTPS hosts are contacted; redirects are never followed, so a response
//! cannot steer a request to another host.

use crate::library::{Item, Library};
use crate::WallpaperError;
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

const WALLHAVEN_API: &str = "https://wallhaven.cc/api/v1/search";
const BING_HOST: &str = "https://www.bing.com";
/// Hosts a download may come from.
const DOWNLOAD_HOSTS: &[&str] = &["w.wallhaven.cc", "www.bing.com"];
/// Largest image accepted (a 8K PNG is well below this).
pub const MAX_DOWNLOAD_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    /// What the user may do with the images; shown next to every result.
    pub license: &'static str,
}

pub const SOURCES: &[Source] = &[
    Source {
        id: "wallhaven",
        name: "Wallhaven",
        license: "Uploader-submitted; license varies per image, see the page link",
    },
    Source {
        id: "bing",
        name: "Bing daily image",
        license: "Microsoft/photographer copyright; personal wallpaper use only",
    },
];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Found {
    pub source: &'static str,
    pub id: String,
    pub title: String,
    pub thumb: String,
    pub url: String,
    pub page_url: String,
    pub width: u64,
    pub height: u64,
    pub license: &'static str,
}

fn license_of(source: &str) -> &'static str {
    SOURCES
        .iter()
        .find(|s| s.id == source)
        .map_or("", |s| s.license)
}

fn str_of(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Parses a Wallhaven `/search` response body. Entries missing a field are skipped.
pub fn parse_wallhaven(body: &Value) -> Vec<Found> {
    let Some(data) = body.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    data.iter()
        .filter_map(|e| {
            let id = str_of(e, "id")?;
            Some(Found {
                source: "wallhaven",
                title: format!("wallhaven {id}"),
                thumb: e
                    .get("thumbs")?
                    .get("small")
                    .and_then(Value::as_str)?
                    .to_owned(),
                url: str_of(e, "path")?,
                page_url: str_of(e, "url")?,
                width: e.get("dimension_x")?.as_u64()?,
                height: e.get("dimension_y")?.as_u64()?,
                license: license_of("wallhaven"),
                id,
            })
        })
        .collect()
}

/// Parses a Bing `HPImageArchive.aspx?format=js` body. Full size is the `_UHD` rendition.
pub fn parse_bing(body: &Value) -> Vec<Found> {
    let Some(images) = body.get("images").and_then(Value::as_array) else {
        return Vec::new();
    };
    images
        .iter()
        .filter_map(|e| {
            let base = str_of(e, "urlbase")?;
            if !base.starts_with("/th?id=") {
                return None;
            }
            let id = base.trim_start_matches("/th?id=").to_owned();
            Some(Found {
                source: "bing",
                title: str_of(e, "title").unwrap_or_else(|| id.clone()),
                thumb: format!("{BING_HOST}{base}_320x180.jpg"),
                url: format!("{BING_HOST}{base}_UHD.jpg"),
                page_url: str_of(e, "copyrightlink").unwrap_or_default(),
                width: 3840,
                height: 2160,
                license: license_of("bing"),
                id,
            })
        })
        .collect()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(60)))
        .max_redirects(0)
        .http_status_as_error(true)
        .build()
        .into()
}

fn net(context: &str, e: ureq::Error) -> WallpaperError {
    WallpaperError::Backend(format!("{context}: {e}"))
}

/// Searches `source`. `query` and `page` (1-based) apply to Wallhaven only; Bing returns the
/// eight most recent daily images.
pub fn search(
    source: &str,
    query: Option<&str>,
    page: u32,
) -> std::result::Result<Vec<Found>, WallpaperError> {
    let agent = agent();
    match source {
        "wallhaven" => {
            let mut req = agent
                .get(WALLHAVEN_API)
                // General category only, SFW only, never configurable.
                .query("categories", "100")
                .query("purity", "100")
                .query("atleast", "1920x1080")
                .query("page", page.max(1).to_string());
            req = match query.map(str::trim).filter(|q| !q.is_empty()) {
                Some(q) => req.query("q", q).query("sorting", "relevance"),
                None => req.query("sorting", "toplist"),
            };
            let body: Value = req
                .call()
                .map_err(|e| net("searching Wallhaven", e))?
                .body_mut()
                .read_json()
                .map_err(|e| net("reading Wallhaven response", e))?;
            Ok(parse_wallhaven(&body))
        }
        "bing" => {
            let body: Value = agent
                .get(format!("{BING_HOST}/HPImageArchive.aspx"))
                .query("format", "js")
                .query("idx", "0")
                .query("n", "8")
                .query("mkt", "en-US")
                .call()
                .map_err(|e| net("fetching Bing images", e))?
                .body_mut()
                .read_json()
                .map_err(|e| net("reading Bing response", e))?;
            Ok(parse_bing(&body))
        }
        other => Err(WallpaperError::InvalidArgument(format!(
            "unknown source `{other}` (wallhaven, bing)"
        ))),
    }
}

/// Validates a download URL and derives the library file name from it.
/// Accepts only `https://` URLs on [`DOWNLOAD_HOSTS`] without credentials or a custom port.
pub fn validate_download_url(url: &str) -> std::result::Result<String, WallpaperError> {
    let bad = |why: &str| WallpaperError::InvalidArgument(format!("{url}: {why}"));
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| bad("only https URLs are accepted"))?;
    let (host, path_query) = rest.split_once('/').ok_or_else(|| bad("no path"))?;
    if !DOWNLOAD_HOSTS.contains(&host) {
        return Err(bad("host is not an allowed wallpaper source"));
    }
    let (path, query) = path_query
        .split_once('?')
        .map_or((path_query, ""), |(p, q)| (p, q));
    let stem = if host == "www.bing.com" {
        let id = query
            .split('&')
            .find_map(|kv| kv.strip_prefix("id="))
            .ok_or_else(|| bad("missing image id"))?;
        id.to_owned()
    } else {
        path.rsplit('/').next().unwrap_or_default().to_owned()
    };
    let name = sanitize(&stem);
    if name.is_empty() {
        return Err(bad("cannot derive a file name"));
    }
    Ok(name)
}

fn sanitize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect::<String>()
        .trim_start_matches('.')
        .to_owned()
}

/// Downloads `url` (see [`validate_download_url`]) into the library.
pub fn download(library: &Library, url: &str) -> std::result::Result<Item, WallpaperError> {
    let name = validate_download_url(url)?;
    let mut resp = agent()
        .get(url)
        .call()
        .map_err(|e| net("downloading wallpaper", e))?;
    let name = with_extension(
        name,
        resp.headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
    )?;
    let reader = resp.body_mut().as_reader();
    library.store(
        &name,
        reader.take(MAX_DOWNLOAD_BYTES + 1),
        MAX_DOWNLOAD_BYTES,
    )
}

/// Ensures the name carries an image extension, taking it from the content type if missing.
fn with_extension(
    name: String,
    content_type: Option<&str>,
) -> std::result::Result<String, WallpaperError> {
    let ct = content_type.map(|c| {
        c.split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    });
    let ext = match ct.as_deref() {
        Some("image/jpeg") => "jpg",
        Some("image/png") => "png",
        Some("image/webp") => "webp",
        other => {
            return Err(WallpaperError::InvalidArgument(format!(
                "server returned {} instead of an image",
                other.unwrap_or("no content type")
            )))
        }
    };
    let has_ext = std::path::Path::new(&name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            crate::media::classify_path(std::path::Path::new(&format!("x.{e}"))).is_some()
        });
    Ok(if has_ext {
        name
    } else {
        format!("{name}.{ext}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn wallhaven_entries_map_and_incomplete_ones_are_skipped() {
        let body = json!({"data": [
            {"id":"abc123","url":"https://wallhaven.cc/w/abc123","dimension_x":3840,"dimension_y":2160,
             "path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg",
             "thumbs":{"small":"https://th.wallhaven.cc/small/ab/abc123.jpg"}},
            {"id":"broken"}
        ]});
        let r = parse_wallhaven(&body);
        assert_eq!(r.len(), 1);
        assert_eq!(
            r[0].url,
            "https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg"
        );
        assert_eq!((r[0].width, r[0].height), (3840, 2160));
        assert!(parse_wallhaven(&json!({})).is_empty());
    }

    #[test]
    fn bing_urls_use_the_uhd_rendition_and_foreign_bases_are_rejected() {
        let body = json!({"images": [
            {"urlbase":"/th?id=OHR.Squirrel_EN-US1","title":"Camouflage","copyrightlink":"https://www.bing.com/x"},
            {"urlbase":"https://evil.example/x"}
        ]});
        let r = parse_bing(&body);
        assert_eq!(r.len(), 1);
        assert_eq!(
            r[0].url,
            "https://www.bing.com/th?id=OHR.Squirrel_EN-US1_UHD.jpg"
        );
        assert_eq!(
            validate_download_url(&r[0].url).unwrap(),
            "OHR.Squirrel_EN-US1_UHD.jpg"
        );
    }

    #[test]
    fn download_urls_are_restricted_to_https_allowed_hosts() {
        assert_eq!(
            validate_download_url("https://w.wallhaven.cc/full/ab/wallhaven-abc.jpg").unwrap(),
            "wallhaven-abc.jpg"
        );
        for bad in [
            "http://w.wallhaven.cc/full/ab/a.jpg",
            "https://evil.example/a.jpg",
            "https://w.wallhaven.cc@evil.example/a.jpg",
            "https://w.wallhaven.cc:8443/a.jpg",
            "https://www.bing.com/th",
            "file:///etc/passwd",
        ] {
            assert!(validate_download_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn file_names_cannot_escape_the_library() {
        let n = validate_download_url("https://www.bing.com/th?id=..%2F..%2Fx").unwrap();
        assert!(!n.contains('/') && !n.contains('%') && !n.starts_with('.'));
    }

    #[test]
    fn extension_comes_from_the_content_type_and_non_images_are_refused() {
        assert_eq!(
            with_extension("a".into(), Some("image/jpeg")).unwrap(),
            "a.jpg"
        );
        assert_eq!(
            with_extension("a.png".into(), Some("image/png; x=y")).unwrap(),
            "a.png"
        );
        assert!(with_extension("a.jpg".into(), Some("text/html")).is_err());
        assert!(with_extension("a.jpg".into(), None).is_err());
    }
}
