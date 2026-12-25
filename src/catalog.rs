use crate::endpoints::AppConfig;
use crate::epic_auth::EpicSession;
use crate::http_client::HttpClient;
use crate::sketchfab::format_sketchfab_auth_header;
use crate::url_parser::Provider;
use anyhow::{bail, Result};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchProviderFilter {
    Both,
    Sketchfab,
    Fab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchSort {
    Relevance,
    Popular,
    MostViewed,
    Newest,
}

impl SearchSort {
    pub fn label(self) -> &'static str {
        match self {
            SearchSort::Relevance => "Relevance",
            SearchSort::Popular => "Most Liked",
            SearchSort::MostViewed => "Most Viewed",
            SearchSort::Newest => "Newest",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQuery {
    pub text: String,
    pub provider: SearchProviderFilter,
    pub sort: SearchSort,
    pub format_filter: String, // "", "gltf", "fbx", "obj", "blend"
    pub only_animated: bool,
    pub only_rigged: bool,
    pub only_staffpicked: bool,
    pub only_free_hint: bool,
    pub sketchfab_cursor: Option<String>,
    pub fab_cursor: Option<String>,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            text: String::new(),
            provider: SearchProviderFilter::Both,
            sort: SearchSort::Popular,
            format_filter: String::new(),
            only_animated: false,
            only_rigged: false,
            only_staffpicked: false,
            only_free_hint: false,
            sketchfab_cursor: None,
            fab_cursor: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogItem {
    pub provider: Provider,
    pub uid: String,
    pub title: String,
    pub author: String,
    pub page_url: String,
    pub thumbnail_url: Option<String>,
    pub face_count: u64,
    pub like_count: u64,
    pub view_count: u64,
    pub category: String,
    pub formats_hint: Vec<String>,
    pub subtitle_tag: String,
    pub is_owned_library: bool,
}

#[derive(Debug, Clone, Default)]
pub struct CatalogPage {
    pub items: Vec<CatalogItem>,
    pub next_cursor: Option<String>,
    pub warnings: Vec<String>,
}

/// Searches Sketchfab Data API v3 (`GET /v3/search?type=models...`).
/// Uses the official public endpoint (no token required for browsing/search).
pub fn search_sketchfab(
    http: &HttpClient,
    config: &AppConfig,
    query: &SearchQuery,
) -> Result<CatalogPage> {
    let mut params = vec![("type".to_string(), "models".to_string()), ("count".to_string(), "24".to_string())];
    let q = query.text.trim();
    if !q.is_empty() {
        params.push(("q".to_string(), q.to_string()));
    }
    match query.sort {
        SearchSort::Relevance => {}
        SearchSort::Popular => params.push(("sort_by".to_string(), "-likeCount".to_string())),
        SearchSort::MostViewed => params.push(("sort_by".to_string(), "-viewCount".to_string())),
        SearchSort::Newest => params.push(("sort_by".to_string(), "-publishedAt".to_string())),
    }
    if !query.format_filter.is_empty() {
        params.push(("file_format".to_string(), query.format_filter.clone()));
    }
    if query.only_animated {
        params.push(("animated".to_string(), "true".to_string()));
    }
    if query.only_rigged {
        params.push(("rigged".to_string(), "true".to_string()));
    }
    if query.only_staffpicked {
        params.push(("staffpicked".to_string(), "true".to_string()));
    }
    if query.only_free_hint {
        params.push(("downloadable".to_string(), "true".to_string()));
    }
    if let Some(ref cur) = query.sketchfab_cursor {
        if !cur.is_empty() {
            params.push(("cursor".to_string(), cur.clone()));
        }
    }

    let qs = params
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                utf8_percent_encode(k, NON_ALPHANUMERIC),
                utf8_percent_encode(v, NON_ALPHANUMERIC)
            )
        })
        .collect::<Vec<_>>()
        .join("&");

    let url = format!("{}/search?{}", config.sketchfab_api_base, qs);
    let auth_opt = if config.sketchfab_api_token.trim().is_empty() {
        None
    } else {
        format_sketchfab_auth_header(&config.sketchfab_api_token).ok()
    };
    let resp = http.get_json(&url, auth_opt.as_deref())?;
    if !resp.is_success() {
        bail!(
            "Sketchfab search failed (HTTP {}): {}",
            resp.status,
            resp.body_preview(200)
        );
    }

    let json = resp.json()?;
    let items = json
        .get("results")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(parse_sketchfab_item).collect())
        .unwrap_or_default();

    let next_cursor = json
        .get("cursors")
        .and_then(|c| c.get("next"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);

    Ok(CatalogPage {
        items,
        next_cursor,
        warnings: Vec::new(),
    })
}

/// Fetches the authenticated user's own Sketchfab models (`GET /v3/me/models`).
pub fn fetch_sketchfab_me_models(
    http: &HttpClient,
    config: &AppConfig,
    cursor: Option<&str>,
) -> Result<CatalogPage> {
    fetch_sketchfab_me_collection(http, config, "models", cursor)
}

/// Fetches the authenticated user's liked Sketchfab models (`GET /v3/me/likes`).
pub fn fetch_sketchfab_me_likes(
    http: &HttpClient,
    config: &AppConfig,
    cursor: Option<&str>,
) -> Result<CatalogPage> {
    fetch_sketchfab_me_collection(http, config, "likes", cursor)
}

fn fetch_sketchfab_me_collection(
    http: &HttpClient,
    config: &AppConfig,
    kind: &str,
    cursor: Option<&str>,
) -> Result<CatalogPage> {
    let auth = format_sketchfab_auth_header(&config.sketchfab_api_token)?;
    let mut url = format!("{}/me/{}?count=24", config.sketchfab_api_base, kind);
    if let Some(cur) = cursor.filter(|s| !s.is_empty()) {
        url.push_str("&cursor=");
        url.push_str(&utf8_percent_encode(cur, NON_ALPHANUMERIC).to_string());
    }
    let resp = http.get_json(&url, Some(&auth))?;
    if resp.status == 401 {
        bail!("Sketchfab rejected your token (HTTP 401). Update it in Accounts.");
    }
    if !resp.is_success() {
        bail!(
            "Sketchfab /me/{kind} failed (HTTP {}): {}",
            resp.status,
            resp.body_preview(200)
        );
    }
    let json = resp.json()?;
    let items = json
        .get("results")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    let mut item = parse_sketchfab_item(v)?;
                    item.is_owned_library = kind == "models";
                    Some(item)
                })
                .collect()
        })
        .unwrap_or_default();
    let next_cursor = json
        .get("cursors")
        .and_then(|c| c.get("next"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);

    Ok(CatalogPage {
        items,
        next_cursor,
        warnings: Vec::new(),
    })
}

/// Searches Fab public catalog (`GET /i/listings/search`, anonymous read without cookies/auth).
/// Clearly reports Cloudflare challenges if triggered instead of trying to bypass them.
pub fn search_fab(
    http: &HttpClient,
    config: &AppConfig,
    query: &SearchQuery,
) -> Result<CatalogPage> {
    let mut params = vec![
        ("count".to_string(), "24".to_string()),
        ("currency".to_string(), "USD".to_string()),
    ];
    let q = query.text.trim();
    if !q.is_empty() {
        params.push(("q".to_string(), q.to_string()));
    }
    match query.sort {
        SearchSort::Relevance => params.push(("sort_by".to_string(), "-relevance".to_string())),
        SearchSort::Popular | SearchSort::MostViewed => {
            params.push(("sort_by".to_string(), "-relevance".to_string()))
        }
        SearchSort::Newest => params.push(("sort_by".to_string(), "-createdAt".to_string())),
    }
    if query.only_free_hint {
        params.push(("is_free".to_string(), "1".to_string()));
    }
    if let Some(ref cur) = query.fab_cursor {
        if !cur.is_empty() {
            params.push(("cursor".to_string(), cur.clone()));
        }
    }

    let qs = params
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                utf8_percent_encode(k, NON_ALPHANUMERIC),
                utf8_percent_encode(v, NON_ALPHANUMERIC)
            )
        })
        .collect::<Vec<_>>()
        .join("&");

    let url = format!("{}/i/listings/search?{}", config.fab_host, qs);
    let resp = http.get_json(&url, None)?;
    if resp.is_cloudflare_challenge() {
        bail!(
            "Fab returned a Cloudflare anti-bot challenge (HTTP {}). You can still paste direct fab.com links or browse your Epic Library in the Library tab.",
            resp.status
        );
    }
    if !resp.is_success() {
        bail!(
            "Fab search failed (HTTP {}): {}",
            resp.status,
            resp.body_preview(200)
        );
    }

    let json = resp.json()?;
    let items = json
        .get("results")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|v| parse_fab_item(config, v)).collect())
        .unwrap_or_default();

    let next_cursor = json
        .get("cursors")
        .and_then(|c| c.get("next"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);

    Ok(CatalogPage {
        items,
        next_cursor,
        warnings: Vec::new(),
    })
}

/// Fetches the user's owned Unreal / Fab cloud library (`GET /e/accounts/{id}/ue/library`).
pub fn fetch_fab_cloud_library(
    http: &HttpClient,
    config: &AppConfig,
    session: &mut EpicSession,
    cursor: Option<&str>,
) -> Result<CatalogPage> {
    let token = session.ensure_valid_token(http, config)?;
    let bearer = format!("Bearer {token}");
    let encoded_acc = utf8_percent_encode(&session.account_id, NON_ALPHANUMERIC);

    let url = if let Some(cur) = cursor.filter(|s| !s.is_empty()) {
        let enc_cur = utf8_percent_encode(cur, NON_ALPHANUMERIC);
        format!(
            "{}/e/accounts/{}/ue/library?cursor={}&count=50",
            config.fab_host, encoded_acc, enc_cur
        )
    } else {
        format!(
            "{}/e/accounts/{}/ue/library?count=50",
            config.fab_host, encoded_acc
        )
    };

    let resp = http.get_json(&url, Some(&bearer))?;
    if resp.is_cloudflare_challenge() {
        bail!("Fab library endpoint returned a Cloudflare challenge (HTTP {}).", resp.status);
    }
    if resp.status == 401 || resp.status == 403 {
        bail!(
            "Fab rejected your Epic session (HTTP {}). Re-verify or sign in again in Accounts.",
            resp.status
        );
    }
    if !resp.is_success() {
        bail!(
            "Failed reading Fab library (HTTP {}): {}",
            resp.status,
            resp.body_preview(200)
        );
    }

    let doc = resp.json()?;
    let items = doc
        .get("results")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| parse_fab_library_item(config, v))
                .collect()
        })
        .unwrap_or_default();

    let next_cursor = doc
        .get("cursors")
        .and_then(|c| c.get("next"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from);

    Ok(CatalogPage {
        items,
        next_cursor,
        warnings: Vec::new(),
    })
}

fn parse_sketchfab_item(v: &Value) -> Option<CatalogItem> {
    let uid = v.get("uid")?.as_str()?.to_string();
    if uid.is_empty() {
        return None;
    }
    let title = v
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(&uid)
        .to_string();
    let author = v
        .get("user")
        .and_then(|u| u.get("displayName").or_else(|| u.get("username")))
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();
    let page_url = v
        .get("viewerUrl")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| format!("https://sketchfab.com/3d-models/{uid}"));

    // Pick a crisp ~300–600px thumbnail from Sketchfab's thumbnails.images array
    let thumbnail_url = v
        .get("thumbnails")
        .and_then(|t| t.get("images"))
        .and_then(Value::as_array)
        .and_then(|imgs| {
            imgs.iter()
                .filter_map(|img| {
                    let url = img.get("url")?.as_str()?;
                    let w = img.get("width").and_then(Value::as_u64).unwrap_or(0);
                    Some((w, url))
                })
                .min_by_key(|(w, _)| (*w as i64 - 448).abs())
                .map(|(_, u)| u.to_string())
        });

    let mut formats_hint = Vec::new();
    if let Some(arch) = v.get("archives").and_then(Value::as_object) {
        for k in arch.keys() {
            formats_hint.push(k.to_ascii_uppercase());
        }
    }

    let category = v
        .get("categories")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    Some(CatalogItem {
        provider: Provider::Sketchfab,
        uid,
        title,
        author,
        page_url,
        thumbnail_url,
        face_count: v.get("faceCount").and_then(Value::as_u64).unwrap_or(0),
        like_count: v.get("likeCount").and_then(Value::as_u64).unwrap_or(0),
        view_count: v.get("viewCount").and_then(Value::as_u64).unwrap_or(0),
        category,
        formats_hint,
        subtitle_tag: String::new(),
        is_owned_library: false,
    })
}

fn parse_fab_item(config: &AppConfig, v: &Value) -> Option<CatalogItem> {
    let uid = v.get("uid")?.as_str()?.to_string();
    if uid.is_empty() {
        return None;
    }
    let title = v
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(&uid)
        .to_string();
    let author = v
        .get("user")
        .and_then(|u| u.get("sellerName").or_else(|| u.get("displayName")))
        .and_then(Value::as_str)
        .unwrap_or("Fab Seller")
        .to_string();
    let thumbnail_url = v
        .get("thumbnails")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|t| {
            t.get("mediaUrl")
                .or_else(|| t.get("url"))
                .or_else(|| t.get("thumbnail"))
                .and_then(Value::as_str)
        })
        .map(String::from);

    let category = v
        .get("category")
        .and_then(|c| c.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut formats_hint = Vec::new();
    if let Some(arr) = v.get("assetFormats").and_then(Value::as_array) {
        for f in arr {
            if let Some(code) = f
                .get("assetFormatType")
                .and_then(|ft| ft.get("code"))
                .and_then(Value::as_str)
            {
                formats_hint.push(code.to_ascii_uppercase());
            }
        }
    }

    let subtitle_tag = v
        .get("listingType")
        .and_then(Value::as_str)
        .unwrap_or("3D Asset")
        .to_string();

    Some(CatalogItem {
        provider: Provider::Fab,
        page_url: format!("{}/listings/{}", config.fab_host, uid),
        uid,
        title,
        author,
        thumbnail_url,
        face_count: 0,
        like_count: 0,
        view_count: 0,
        category,
        formats_hint,
        subtitle_tag,
        is_owned_library: false,
    })
}

fn parse_fab_library_item(config: &AppConfig, v: &Value) -> Option<CatalogItem> {
    let listing = v.get("listing");
    let uid = listing
        .and_then(|l| l.get("uid"))
        .or_else(|| v.get("listingUid"))
        .and_then(Value::as_str)?
        .to_string();
    if uid.is_empty() {
        return None;
    }
    let title = v
        .get("title")
        .or_else(|| listing.and_then(|l| l.get("title")))
        .and_then(Value::as_str)
        .unwrap_or(&uid)
        .to_string();
    let author = listing
        .and_then(|l| l.get("user"))
        .and_then(|u| u.get("sellerName").or_else(|| u.get("displayName")))
        .or_else(|| v.get("seller"))
        .and_then(Value::as_str)
        .unwrap_or("Fab Library")
        .to_string();
    let thumbnail_url = v
        .get("images")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|img| img.get("url").or_else(|| img.get("mediaUrl")).and_then(Value::as_str))
        .or_else(|| {
            listing
                .and_then(|l| l.get("thumbnails"))
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(|t| t.get("mediaUrl").or_else(|| t.get("url")).and_then(Value::as_str))
        })
        .map(String::from);

    let mut formats_hint = vec!["UNREAL".to_string()];
    if let Some(vers) = v.get("projectVersions").and_then(Value::as_array) {
        if let Some(last) = vers.last() {
            if let Some(engs) = last.get("engineVersions").and_then(Value::as_array) {
                for e in engs.iter().rev().take(2) {
                    if let Some(s) = e.as_str() {
                        formats_hint.push(s.to_string());
                    }
                }
            }
        }
    }

    Some(CatalogItem {
        provider: Provider::Fab,
        page_url: format!("{}/listings/{}", config.fab_host, uid),
        uid,
        title,
        author,
        thumbnail_url,
        face_count: 0,
        like_count: 0,
        view_count: 0,
        category: "Library".to_string(),
        formats_hint,
        subtitle_tag: "OWNED".to_string(),
        is_owned_library: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_sketchfab_search_item_thumbnail() {
        let val = json!({
            "uid": "799f8c4511f84fab8c3f12887f7e6b36",
            "name": "Cyber Helmet",
            "user": { "displayName": "ArtistX" },
            "faceCount": 12000,
            "likeCount": 420,
            "viewCount": 9000,
            "thumbnails": {
                "images": [
                    { "width": 100, "url": "https://cdn/100.jpg" },
                    { "width": 448, "url": "https://cdn/448.jpg" },
                    { "width": 1920, "url": "https://cdn/1920.jpg" }
                ]
            },
            "archives": { "gltf": {}, "glb": {} }
        });
        let item = parse_sketchfab_item(&val).unwrap();
        assert_eq!(item.title, "Cyber Helmet");
        assert_eq!(item.thumbnail_url.as_deref(), Some("https://cdn/448.jpg"));
        assert_eq!(item.face_count, 12000);
        assert!(item.formats_hint.contains(&"GLTF".to_string()));
    }

    #[test]
    fn parses_fab_search_and_library_items() {
        let cfg = AppConfig::default();
        let search_val = json!({
            "uid": "a1b2c3d4-e5f6-4789-abcd-0123456789ef",
            "title": "Medieval Castle",
            "user": { "sellerName": "StudioQ" },
            "thumbnails": [{ "mediaUrl": "https://fabcdn/castle.png" }],
            "listingType": "3d-model"
        });
        let item = parse_fab_item(&cfg, &search_val).unwrap();
        assert_eq!(item.provider, Provider::Fab);
        assert_eq!(item.author, "StudioQ");
        assert_eq!(item.thumbnail_url.as_deref(), Some("https://fabcdn/castle.png"));

        let lib_val = json!({
            "listing": { "uid": "lib-12345678", "title": "Forest Pack" },
            "projectVersions": [{ "engineVersions": ["UE_5.4", "UE_5.5"] }]
        });
        let lib_item = parse_fab_library_item(&cfg, &lib_val).unwrap();
        assert!(lib_item.is_owned_library);
        assert_eq!(lib_item.title, "Forest Pack");
    }
}
