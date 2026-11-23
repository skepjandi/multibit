//! Filename derivation and sanitisation. Every name that reaches the file system goes through
//! [`sanitize_filename`], which makes a single, safe path component out of arbitrary input.

use percent_encoding::percent_decode_str;
use std::path::Path;

const MAX_NAME_BYTES: usize = 180;
const FALLBACK: &str = "download";
const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Reduce `raw` to one safe path component: no separators, no control characters, no characters
/// that are illegal on Windows, no leading dots, no trailing dots/spaces, bounded length, and not
/// a reserved device name. Never returns an empty string.
pub fn sanitize_filename(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return FALLBACK.to_string();
    }
    let mut name = truncate_keeping_extension(trimmed, MAX_NAME_BYTES);
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&stem.as_str()) {
        name.insert(0, '_');
    }
    name
}

fn truncate_keeping_extension(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_string();
    }
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| e.len() <= 16)
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let stem_budget = max - ext.len();
    let mut end = stem_budget.min(name.len() - ext.len());
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &name[..end], ext)
}

/// Extract a filename from a `Content-Disposition` header value. `filename*` (RFC 5987/6266)
/// wins over `filename`. The result is *not* sanitised.
pub fn from_content_disposition(value: &str) -> Option<String> {
    let mut plain = None;
    let mut extended = None;
    for param in split_params(value).into_iter().skip(1) {
        let Some((key, val)) = param.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let val = val.trim();
        match key.as_str() {
            "filename*" => extended = decode_ext_value(val),
            "filename" => plain = Some(unquote(val)),
            _ => {}
        }
    }
    extended.or(plain).filter(|n| !n.trim().is_empty())
}

/// Split on `;` outside quoted strings.
fn split_params(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut in_quotes, mut escaped) = (0, false, false);
    for (i, c) in value.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            ';' if !in_quotes => {
                out.push(&value[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&value[start..]);
    out
}

fn unquote(val: &str) -> String {
    let Some(inner) = val.strip_prefix('"') else {
        return val.to_string();
    };
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            '"' => break,
            c => out.push(c),
        }
    }
    out
}

/// `UTF-8''caf%C3%A9.txt` -> `café.txt`. Only UTF-8 and ISO-8859-1 are defined by the RFC.
fn decode_ext_value(val: &str) -> Option<String> {
    let mut parts = val.splitn(3, '\'');
    let charset = parts.next()?.to_ascii_lowercase();
    let _language = parts.next()?;
    let encoded = parts.next()?;
    let bytes: Vec<u8> = percent_decode_str(encoded).collect();
    match charset.as_str() {
        "utf-8" => String::from_utf8(bytes).ok(),
        "iso-8859-1" => Some(bytes.into_iter().map(char::from).collect()),
        _ => None,
    }
}

/// Last non-empty path segment of `url`, percent-decoded. Not sanitised.
pub fn from_url(url: &url::Url) -> Option<String> {
    let segment = url
        .path_segments()?
        .rev()
        .find(|segment| !segment.is_empty())?;
    let decoded = percent_decode_str(segment).decode_utf8().ok()?;
    Some(decoded.into_owned())
}

/// `name`, or `stem (1).ext`, `stem (2).ext`, ... until `taken` reports the candidate is free.
pub fn unique_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (1u32..)
        .map(|n| format!("{stem} ({n}){ext}"))
        .find(|candidate| !taken(candidate))
        .unwrap_or_else(|| name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn traversal_is_flattened_to_one_component() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("..\\..\\windows\\evil.dll"), "evil.dll");
        assert_eq!(sanitize_filename("/abs/path/file.bin"), "file.bin");
        assert_eq!(sanitize_filename(".."), FALLBACK);
        assert_eq!(sanitize_filename("."), FALLBACK);
        assert_eq!(sanitize_filename(""), FALLBACK);
        assert_eq!(sanitize_filename("a/"), FALLBACK);
    }

    #[test]
    fn illegal_and_hidden_characters_are_replaced() {
        assert_eq!(sanitize_filename("a:b*c?.txt"), "a_b_c_.txt");
        assert_eq!(sanitize_filename("bad\0name\n.txt"), "bad_name_.txt");
        assert_eq!(sanitize_filename(".hidden"), "hidden");
        assert_eq!(sanitize_filename("name. . "), "name");
    }

    #[test]
    fn reserved_device_names_are_prefixed() {
        assert_eq!(sanitize_filename("CON"), "_CON");
        assert_eq!(sanitize_filename("nul.txt"), "_nul.txt");
        assert_eq!(sanitize_filename("console.txt"), "console.txt");
    }

    #[test]
    fn long_names_keep_their_extension_and_char_boundaries() {
        let long = format!("{}.tar.gz", "é".repeat(300));
        let name = sanitize_filename(&long);
        assert!(name.len() <= MAX_NAME_BYTES);
        assert!(name.ends_with(".gz"));
    }

    #[test]
    fn content_disposition_variants() {
        let cd = |v| from_content_disposition(v);
        assert_eq!(
            cd("attachment; filename=\"a b.zip\"").as_deref(),
            Some("a b.zip")
        );
        assert_eq!(
            cd("attachment; filename=plain.zip").as_deref(),
            Some("plain.zip")
        );
        assert_eq!(
            cd("attachment; filename=\"semi;colon.zip\"").as_deref(),
            Some("semi;colon.zip")
        );
        assert_eq!(
            cd("attachment; filename=\"fallback.txt\"; filename*=UTF-8''caf%C3%A9.txt").as_deref(),
            Some("café.txt")
        );
        assert_eq!(
            cd("attachment; filename=\"q\\\"uote.txt\"").as_deref(),
            Some("q\"uote.txt")
        );
        assert_eq!(cd("inline"), None);
        assert_eq!(cd("attachment; filename=\"\""), None);
    }

    #[test]
    fn content_disposition_traversal_is_sanitised_later() {
        let raw = from_content_disposition("attachment; filename=\"../../x.sh\"").unwrap();
        assert_eq!(sanitize_filename(&raw), "x.sh");
    }

    #[test]
    fn url_names_are_decoded() {
        let url = url::Url::parse("https://h/a/b/My%20File.iso?x=1").unwrap();
        assert_eq!(from_url(&url).as_deref(), Some("My File.iso"));
        let root = url::Url::parse("https://h/").unwrap();
        assert_eq!(from_url(&root), None);
        let encoded_slash = url::Url::parse("https://h/..%2F..%2Fpasswd").unwrap();
        assert_eq!(
            sanitize_filename(&from_url(&encoded_slash).unwrap()),
            "passwd"
        );
    }

    #[test]
    fn unique_names_count_up() {
        let taken = ["a.txt", "a (1).txt"];
        assert_eq!(unique_name("a.txt", |n| taken.contains(&n)), "a (2).txt");
        assert_eq!(unique_name("b.txt", |n| taken.contains(&n)), "b.txt");
        assert_eq!(unique_name("noext", |n| n == "noext"), "noext (1)");
    }
}
