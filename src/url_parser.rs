use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Provider {
    Sketchfab,
    Fab,
}

impl Provider {
    pub fn label(self) -> &'static str {
        match self {
            Provider::Sketchfab => "Sketchfab",
            Provider::Fab => "Fab (Epic Games)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelTarget {
    pub provider: Provider,
    pub uid: String,
    pub canonical_url: String,
}

/// Parses a Sketchfab or Fab model URL (or text containing one) into a normalized `ModelTarget`.
///
/// Supported Sketchfab patterns:
/// - `https://sketchfab.com/3d-models/<slug>-<32_hex_uid>`
/// - `https://sketchfab.com/models/<32_hex_uid>`
/// - `https://sketchfab.com/models/<32_hex_uid>/embed`
/// - `https://api.sketchfab.com/v3/models/<32_hex_uid>`
///
/// Supported Fab patterns:
/// - `https://www.fab.com/listings/<uuid_or_uid>`
/// - `https://fab.com/<locale>/listings/<uuid_or_uid>`
/// - `https://www.fab.com/i/listings/<uuid_or_uid>`
pub fn parse_model_url(raw_input: &str) -> Result<ModelTarget> {
    let trimmed = extract_first_url_token(raw_input.trim());
    if trimmed.is_empty() {
        bail!("Empty model link");
    }

    // Allow pasting without https:// scheme (e.g. "sketchfab.com/3d-models/..." or "fab.com/listings/...")
    let candidate = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.contains("sketchfab.com/") || trimmed.contains("fab.com/") {
        format!("https://{trimmed}")
    } else {
        bail!(
            "Unsupported link '{}'. Paste a full sketchfab.com or fab.com model URL.",
            trimmed
        );
    };

    let parsed = Url::parse(&candidate).map_err(|e| anyhow!("Invalid URL '{}': {}", trimmed, e))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| anyhow!("URL has no host: {}", trimmed))?
        .to_ascii_lowercase();

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|seg| !seg.is_empty()).collect())
        .unwrap_or_default();

    if host == "sketchfab.com" || host.ends_with(".sketchfab.com") {
        let uid = extract_sketchfab_uid(&segments).ok_or_else(|| {
            anyhow!(
                "Could not extract 32-character Sketchfab model UID from URL path '{}'",
                parsed.path()
            )
        })?;
        return Ok(ModelTarget {
            provider: Provider::Sketchfab,
            canonical_url: format!("https://sketchfab.com/3d-models/{uid}"),
            uid,
        });
    }

    if host == "fab.com" || host.ends_with(".fab.com") {
        let uid = extract_fab_uid(&segments).ok_or_else(|| {
            anyhow!(
                "Could not extract Fab listing UID from URL path '{}' (expected /listings/<uid>)",
                parsed.path()
            )
        })?;
        return Ok(ModelTarget {
            provider: Provider::Fab,
            canonical_url: format!("https://www.fab.com/listings/{uid}"),
            uid,
        });
    }

    bail!(
        "Unsupported domain '{}'. Only sketchfab.com and fab.com links are supported.",
        host
    )
}

fn extract_first_url_token(input: &str) -> &str {
    for token in input.split_whitespace() {
        let clean = token.trim_matches(|c: char| {
            matches!(c, '"' | '\'' | '<' | '>' | '(' | ')' | '[' | ']' | ',')
        });
        if clean.contains("sketchfab.com") || clean.contains("fab.com") || clean.starts_with("http")
        {
            return clean;
        }
    }
    input
}

fn is_hex_32(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn extract_sketchfab_uid(segments: &[&str]) -> Option<String> {
    // Check explicit `/3d-models/<slug-uid>` or `/models/<uid>` or `/v3/models/<uid>`
    for (idx, seg) in segments.iter().enumerate() {
        if (*seg == "models" || *seg == "3d-models") && idx + 1 < segments.len() {
            let next = segments[idx + 1];
            if is_hex_32(next) {
                return Some(next.to_ascii_lowercase());
            }
            if let Some(tail) = next.rsplit('-').next() {
                if is_hex_32(tail) {
                    return Some(tail.to_ascii_lowercase());
                }
            }
        }
    }
    // Fallback: inspect any segment ending in a 32-hex UID
    for seg in segments {
        if is_hex_32(seg) {
            return Some(seg.to_ascii_lowercase());
        }
        if let Some(tail) = seg.rsplit('-').next() {
            if is_hex_32(tail) {
                return Some(tail.to_ascii_lowercase());
            }
        }
    }
    None
}

fn is_valid_fab_uid(s: &str) -> bool {
    // Fab listing UIDs are UUIDv4 strings (36 chars with hyphens) or 32-char hex/alphanumeric IDs,
    // never reserved sub-routes like "search".
    if s.eq_ignore_ascii_case("search") || s.len() < 8 || s.len() > 64 {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn extract_fab_uid(segments: &[&str]) -> Option<String> {
    for (idx, seg) in segments.iter().enumerate() {
        if seg.eq_ignore_ascii_case("listings") && idx + 1 < segments.len() {
            let candidate = segments[idx + 1];
            // Some Fab links might have `slug-uuid` or bare UUID `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`
            if is_uuid_v4_like(candidate) {
                return Some(candidate.to_ascii_lowercase());
            }
            if candidate.len() > 37 {
                let tail = &candidate[candidate.len() - 36..];
                if is_uuid_v4_like(tail) {
                    return Some(tail.to_ascii_lowercase());
                }
            }
            if is_valid_fab_uid(candidate) {
                return Some(candidate.to_string());
            }
        }
    }
    None
}

fn is_uuid_v4_like(s: &str) -> bool {
    if s.len() != 36 {
        return false;
    }
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if i == 8 || i == 13 || i == 18 || i == 23 {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

/// Produces a filesystem-safe folder name for Windows (avoids reserved names CON/PRN/AUX/NUL,
/// trailing dots/spaces, and invalid characters `<>:"/\|?*`).
pub fn sanitize_windows_folder_name(title: &str, fallback_uid: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut prev_sep = false;
    for ch in title.chars() {
        let forbidden = matches!(
            ch,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
        ) || ch.is_control();
        if forbidden || ch.is_whitespace() {
            if !prev_sep && !out.is_empty() {
                out.push('_');
                prev_sep = true;
            }
        } else {
            out.push(ch);
            prev_sep = false;
        }
    }
    let trimmed = out.trim_matches(|c: char| c == '_' || c == '.' || c == ' ');
    let base = if trimmed.is_empty() {
        fallback_uid
    } else {
        trimmed
    };
    let clipped: String = base.chars().take(64).collect();
    let upper = clipped.to_ascii_uppercase();
    let reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    let short_uid: String = fallback_uid.chars().take(8).collect();
    if reserved {
        format!("model_{clipped}_{short_uid}")
    } else if clipped == fallback_uid {
        clipped
    } else {
        format!("{clipped}_{short_uid}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sketchfab_urls() {
        let t1 = parse_model_url(
            "https://sketchfab.com/3d-models/sci-fi-helmet-799f8c4511f84fab8c3f12887f7e6b36",
        )
        .unwrap();
        assert_eq!(t1.provider, Provider::Sketchfab);
        assert_eq!(t1.uid, "799f8c4511f84fab8c3f12887f7e6b36");

        let t2 = parse_model_url(
            "https://sketchfab.com/models/8476c4170df24cf5bbe6967222d1a42d/embed?autostart=1",
        )
        .unwrap();
        assert_eq!(t2.provider, Provider::Sketchfab);
        assert_eq!(t2.uid, "8476c4170df24cf5bbe6967222d1a42d");

        let t3 =
            parse_model_url("sketchfab.com/3d-models/8ff7f1f2465347cd8b80c9b206c2781e").unwrap();
        assert_eq!(t3.uid, "8ff7f1f2465347cd8b80c9b206c2781e");
    }

    #[test]
    fn parses_fab_urls() {
        let f1 = parse_model_url(
            "https://www.fab.com/listings/a1b2c3d4-e5f6-4789-abcd-0123456789ef",
        )
        .unwrap();
        assert_eq!(f1.provider, Provider::Fab);
        assert_eq!(f1.uid, "a1b2c3d4-e5f6-4789-abcd-0123456789ef");

        let f2 = parse_model_url(
            "https://www.fab.com/zh-cn/listings/a1b2c3d4-e5f6-4789-abcd-0123456789ef?utm_source=x",
        )
        .unwrap();
        assert_eq!(f2.provider, Provider::Fab);
        assert_eq!(f2.uid, "a1b2c3d4-e5f6-4789-abcd-0123456789ef");
    }

    #[test]
    fn sanitizes_windows_names() {
        assert_eq!(
            sanitize_windows_folder_name("Sci-Fi: Helmet / V2*", "799f8c4511f8"),
            "Sci-Fi_Helmet_V2_799f8c45"
        );
        assert_eq!(
            sanitize_windows_folder_name("CON", "12345678abcd"),
            "model_CON_12345678"
        );
    }
}
