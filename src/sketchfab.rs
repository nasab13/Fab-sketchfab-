use crate::endpoints::AppConfig;
use crate::http_client::HttpClient;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SketchfabArchivePreview {
    pub format_code: String,
    pub size_bytes: u64,
    pub texture_count: Option<u64>,
    pub face_count: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SketchfabModelInfo {
    pub uid: String,
    pub name: String,
    pub author: String,
    pub face_count: u64,
    pub vertex_count: u64,
    pub viewer_url: String,
    pub archives_preview: Vec<SketchfabArchivePreview>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SketchfabDownloadOption {
    pub format_code: String,
    pub url: String,
    pub size_bytes: u64,
    pub expires_secs: u64,
}

impl SketchfabDownloadOption {
    pub fn display_label(&self) -> String {
        let label = match self.format_code.as_str() {
            "source" => "Source (Original Upload Archive)",
            "gltf" => "glTF 2.0 (scene.gltf + scene.bin + textures/)",
            "glb" => "GLB (Binary glTF 2.0 Single-File)",
            "usdz" => "USDZ (Universal Scene Description)",
            other => other,
        };
        if self.size_bytes > 0 {
            format!(
                "{} [{:.2} MB]",
                label,
                self.size_bytes as f64 / (1024.0 * 1024.0)
            )
        } else {
            label.to_string()
        }
    }

    pub fn is_zip_archive(&self) -> bool {
        // Sketchfab supplies `usdz` and `glb` directly (unless URL ends in .zip),
        // while `gltf` and `source` are ZIP archives.
        let clean_url = self.url.split('?').next().unwrap_or(&self.url).to_ascii_lowercase();
        if clean_url.ends_with(".glb") || clean_url.ends_with(".usdz") {
            return false;
        }
        if clean_url.ends_with(".zip") {
            return true;
        }
        matches!(self.format_code.as_str(), "gltf" | "source")
    }

    pub fn default_filename(&self, model_slug: &str) -> String {
        let clean_url = self.url.split('?').next().unwrap_or(&self.url);
        if let Some(last_seg) = clean_url.rsplit('/').next() {
            if last_seg.contains('.') && last_seg.len() <= 96 {
                return last_seg.to_string();
            }
        }
        match self.format_code.as_str() {
            "glb" => format!("{model_slug}.glb"),
            "usdz" => format!("{model_slug}.usdz"),
            "gltf" => format!("{model_slug}_gltf.zip"),
            "source" => format!("{model_slug}_source.zip"),
            other => format!("{model_slug}_{other}.zip"),
        }
    }
}

/// Formats the `Authorization` header value for Sketchfab Data API v3.
/// Sketchfab supports:
/// - `Token <32_hex_personal_api_token>` (from Account Settings -> Password & API)
/// - `Bearer <oauth2_access_token>`
pub fn format_sketchfab_auth_header(raw_token: &str) -> Result<String> {
    let trimmed = raw_token.trim();
    if trimmed.is_empty() {
        bail!(
            "Sketchfab API Token is empty. Paste your Personal API Token from https://sketchfab.com/settings/password in Settings."
        );
    }
    if trimmed.starts_with("Token ") || trimmed.starts_with("Bearer ") {
        return Ok(trimmed.to_string());
    }
    // Personal API tokens on Sketchfab are 32-char hex strings; OAuth tokens are longer/opaque.
    if trimmed.len() == 32 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(format!("Token {trimmed}"))
    } else {
        // Note: Sketchfab personal API tokens use `Token <key>`, OAuth uses `Bearer <key>`.
        // If uncertain, we try `Token` first for <= 40 chars without dots, otherwise `Bearer`.
        if trimmed.len() <= 40 && !trimmed.contains('.') {
            Ok(format!("Token {trimmed}"))
        } else {
            Ok(format!("Bearer {trimmed}"))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SketchfabAccountInfo {
    pub username: String,
    pub display_name: String,
    pub account_type: String,
}

/// Validates the configured Sketchfab token against `GET /v3/me` (trying `Token` and `Bearer` fallback).
pub fn verify_sketchfab_token(
    http: &HttpClient,
    config: &AppConfig,
) -> Result<SketchfabAccountInfo> {
    let primary_auth = format_sketchfab_auth_header(&config.sketchfab_api_token)?;
    let url = format!("{}/me", config.sketchfab_api_base);

    let mut resp = http.get_json(&url, Some(&primary_auth))?;
    if resp.status == 401 && !config.sketchfab_api_token.trim().contains(' ') {
        let raw = config.sketchfab_api_token.trim();
        let alt = if primary_auth.starts_with("Token ") {
            format!("Bearer {raw}")
        } else {
            format!("Token {raw}")
        };
        let retry = http.get_json(&url, Some(&alt))?;
        if retry.is_success() {
            resp = retry;
        }
    }

    if resp.status == 401 {
        bail!("Sketchfab rejected this token (HTTP 401). Copy the 32-char API token from sketchfab.com/settings/password.");
    }
    if !resp.is_success() {
        bail!(
            "Sketchfab /me verification failed (HTTP {}): {}",
            resp.status,
            resp.body_preview(200)
        );
    }

    let json = resp.json()?;
    let username = json
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let display_name = json
        .get("displayName")
        .and_then(Value::as_str)
        .unwrap_or(&username)
        .to_string();
    let account_type = json
        .get("account")
        .and_then(Value::as_str)
        .unwrap_or("basic")
        .to_string();

    Ok(SketchfabAccountInfo {
        username,
        display_name,
        account_type,
    })
}

/// Fetches public + archive metadata for a Sketchfab model (`GET /v3/models/{uid}`).
pub fn inspect_model(
    http: &HttpClient,
    config: &AppConfig,
    uid: &str,
) -> Result<SketchfabModelInfo> {
    let url = format!("{}/models/{}", config.sketchfab_api_base, uid);
    let auth_opt = if config.sketchfab_api_token.trim().is_empty() {
        None
    } else {
        format_sketchfab_auth_header(&config.sketchfab_api_token).ok()
    };

    let resp = http.get_json(&url, auth_opt.as_deref())?;
    if resp.status == 404 {
        bail!("Sketchfab model '{}' was not found (HTTP 404).", uid);
    }
    if !resp.is_success() {
        bail!(
            "Sketchfab metadata request failed (HTTP {}): {}",
            resp.status,
            resp.body_preview(200)
        );
    }

    let json = resp.json()?;
    let name = json
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or(uid)
        .to_string();
    let author = json
        .get("user")
        .and_then(|u| u.get("displayName").or_else(|| u.get("username")))
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_string();
    let face_count = json.get("faceCount").and_then(Value::as_u64).unwrap_or(0);
    let vertex_count = json.get("vertexCount").and_then(Value::as_u64).unwrap_or(0);
    let viewer_url = json
        .get("viewerUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut archives_preview = Vec::new();
    if let Some(archives_obj) = json.get("archives").and_then(Value::as_object) {
        for (fmt_key, val) in archives_obj {
            // Sketchfab `archives.<fmt>` can be an object `{size, textureCount, faceCount}`
            // or an array of resolution objects.
            let entry_opt = if val.is_object() {
                Some(val)
            } else if let Some(arr) = val.as_array() {
                arr.iter()
                    .max_by_key(|item| item.get("size").and_then(Value::as_u64).unwrap_or(0))
            } else {
                None
            };
            if let Some(entry) = entry_opt {
                let size_bytes = entry.get("size").and_then(Value::as_u64).unwrap_or(0);
                if size_bytes > 0 || entry.get("type").is_some() {
                    archives_preview.push(SketchfabArchivePreview {
                        format_code: fmt_key.clone(),
                        size_bytes,
                        texture_count: entry.get("textureCount").and_then(Value::as_u64),
                        face_count: entry.get("faceCount").and_then(Value::as_u64),
                    });
                }
            }
        }
    }
    sort_sketchfab_formats_by(&mut archives_preview, |a| &a.format_code);

    Ok(SketchfabModelInfo {
        uid: uid.to_string(),
        name,
        author,
        face_count,
        vertex_count,
        viewer_url,
        archives_preview,
    })
}

/// Requests temporary signed S3 download URLs for all available formats of a Sketchfab model
/// (`GET /v3/models/{uid}/download`).
pub fn request_download_options(
    http: &HttpClient,
    config: &AppConfig,
    uid: &str,
) -> Result<Vec<SketchfabDownloadOption>> {
    let primary_auth = format_sketchfab_auth_header(&config.sketchfab_api_token)?;
    let url = format!("{}/models/{}/download", config.sketchfab_api_base, uid);

    let mut resp = http.get_json(&url, Some(&primary_auth))?;
    // If token format was ambiguous and returned 401, try alternate scheme (`Bearer` <-> `Token`).
    if resp.status == 401 && !config.sketchfab_api_token.trim().contains(' ') {
        let raw = config.sketchfab_api_token.trim();
        let alt = if primary_auth.starts_with("Token ") {
            format!("Bearer {raw}")
        } else {
            format!("Token {raw}")
        };
        let retry_resp = http.get_json(&url, Some(&alt))?;
        if retry_resp.is_success() {
            resp = retry_resp;
        }
    }

    if resp.is_cloudflare_challenge() {
        bail!(
            "Sketchfab returned a Cloudflare anti-bot challenge (HTTP {}). Check your network/IP or try opening sketchfab.com in a browser.",
            resp.status
        );
    }

    match resp.status {
        401 => bail!(
            "Sketchfab rejected authentication (HTTP 401): {} — Verify your Personal API Token from https://sketchfab.com/settings/password.",
            extract_api_error_detail(&resp)
        ),
        403 => bail!(
            "Sketchfab returned HTTP 403 for model '{}': {}",
            uid,
            extract_api_error_detail(&resp)
        ),
        404 => bail!(
            "Sketchfab download endpoint returned HTTP 404 for model '{}': {}",
            uid,
            extract_api_error_detail(&resp)
        ),
        _ if !resp.is_success() => bail!(
            "Sketchfab download request failed (HTTP {}): {}",
            resp.status,
            extract_api_error_detail(&resp)
        ),
        _ => {}
    }

    let json = resp.json()?;
    let obj = json
        .as_object()
        .ok_or_else(|| anyhow!("Unexpected Sketchfab /download JSON structure"))?;

    let mut options = Vec::new();
    for (fmt_key, entry) in obj {
        if let Some(dl_url) = entry.get("url").and_then(Value::as_str) {
            if !dl_url.is_empty() {
                options.push(SketchfabDownloadOption {
                    format_code: fmt_key.clone(),
                    url: dl_url.to_string(),
                    size_bytes: entry.get("size").and_then(Value::as_u64).unwrap_or(0),
                    expires_secs: entry.get("expires").and_then(Value::as_u64).unwrap_or(300),
                });
            }
        }
    }

    if options.is_empty() {
        bail!(
            "Sketchfab returned no downloadable format URLs for model '{}'. Response: {}",
            uid,
            resp.body_preview(240)
        );
    }

    sort_sketchfab_formats_by(&mut options, |o| &o.format_code);
    Ok(options)
}

fn format_priority(code: &str) -> usize {
    match code {
        "source" => 0,
        "gltf" => 1,
        "glb" => 2,
        "usdz" => 3,
        _ => 10,
    }
}

fn sort_sketchfab_formats_by<T, F>(items: &mut [T], key_fn: F)
where
    F: Fn(&T) -> &str,
{
    items.sort_by(|a, b| {
        let ka = key_fn(a);
        let kb = key_fn(b);
        format_priority(ka)
            .cmp(&format_priority(kb))
            .then_with(|| ka.cmp(kb))
    });
}

/// Downloads a chosen `SketchfabDownloadOption` into `<model_root>/<format_code>/`,
/// using resumable HTTP Range retries and exact byte-length verification.
pub fn download_option_to_disk<F>(
    http: &HttpClient,
    option: &SketchfabDownloadOption,
    model_root: &Path,
    model_slug: &str,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<(PathBuf, PathBuf, bool)>
where
    F: FnMut(u64, u64),
{
    download_option_to_disk_resumable(http, option, model_root, model_slug, 4, cancel_flag, on_progress)
}

pub fn download_option_to_disk_resumable<F>(
    http: &HttpClient,
    option: &SketchfabDownloadOption,
    model_root: &Path,
    model_slug: &str,
    max_retries: usize,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<(PathBuf, PathBuf, bool)>
where
    F: FnMut(u64, u64),
{
    let fmt_dir = model_root.join(&option.format_code);
    fs::create_dir_all(&fmt_dir)?;
    let filename = option.default_filename(model_slug);
    let file_path = fmt_dir.join(filename);

    http.download_to_file_resumable(
        &option.url,
        &file_path,
        option.size_bytes,
        max_retries,
        cancel_flag,
        on_progress,
    )?;

    // Also sniff ZIP magic `PK\x03\x04` in case Content-Disposition / URL omitted `.zip`
    let is_zip = is_zip_file(&file_path).unwrap_or_else(|| option.is_zip_archive());
    Ok((file_path, fmt_dir, is_zip))
}

pub fn is_zip_file(path: &Path) -> Option<bool> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_ok() {
        Some(magic == [0x50, 0x4B, 0x03, 0x04])
    } else {
        Some(false)
    }
}

fn extract_api_error_detail(resp: &crate::http_client::HttpResponse) -> String {
    if let Ok(json) = serde_json::from_slice::<Value>(&resp.body) {
        for key in ["detail", "message", "error", "error_description"] {
            if let Some(s) = json.get(key).and_then(Value::as_str) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_string();
                }
            }
        }
    }
    let preview = resp.body_preview(240);
    let trimmed = preview.trim();
    if trimmed.is_empty() {
        "(empty response body)".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_sketchfab_json_error_detail() {
        let resp = crate::http_client::HttpResponse {
            status: 403,
            headers: vec![],
            body: br#"{"detail":"This model is not downloadable."}"#.to_vec(),
        };
        assert_eq!(extract_api_error_detail(&resp), "This model is not downloadable.");

        let empty = crate::http_client::HttpResponse {
            status: 403,
            headers: vec![],
            body: vec![],
        };
        assert_eq!(extract_api_error_detail(&empty), "(empty response body)");
    }
}
