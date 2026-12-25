use crate::endpoints::{AppConfig, FAB_ADDITIONAL_FILES_FORMAT, FAB_UNREAL_FORMAT};
use crate::entitlement::{detect_fab_access, explain_http_access_denial, AssetAccessStatus};
use crate::epic_auth::EpicSession;
use crate::epic_manifest::{download_and_assemble_manifest, parse_manifest};
use crate::http_client::HttpClient;
use crate::url_parser::Provider;
use anyhow::{anyhow, bail, Result};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabFormatFile {
    pub uid: String,
    pub name: String,
    pub size_bytes: u64,
    pub file_type: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabUnrealVersion {
    pub uid: String,
    pub name: String,
    pub artifact_id: String,
    pub engine_versions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabAssetFormat {
    pub code: String,
    pub label: String,
    pub files: Vec<FabFormatFile>,
    pub unreal_versions: Vec<FabUnrealVersion>,
    #[serde(default)]
    pub fetch_error: Option<String>,
}

impl FabAssetFormat {
    pub fn total_size_bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size_bytes).sum()
    }

    pub fn display_summary(&self) -> String {
        if self.code == FAB_UNREAL_FORMAT && !self.unreal_versions.is_empty() {
            let mut engines: Vec<String> = self
                .unreal_versions
                .iter()
                .flat_map(|v| v.engine_versions.iter().cloned())
                .collect();
            engines.sort();
            engines.dedup();
            return format!(
                "{} ({}) — Engines: {}",
                self.label,
                self.code,
                engines.join(", ")
            );
        }
        let total = self.total_size_bytes();
        if total > 0 {
            format!(
                "{} ({}) — {} file(s) [{:.2} MB]",
                self.label,
                self.code,
                self.files.len(),
                total as f64 / (1024.0 * 1024.0)
            )
        } else if !self.files.is_empty() {
            format!(
                "{} ({}) — {} file(s)",
                self.label,
                self.code,
                self.files.len()
            )
        } else {
            format!("{} ({})", self.label, self.code)
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FabListingInfo {
    pub uid: String,
    pub title: String,
    pub seller: String,
    #[serde(default)]
    pub access: AssetAccessStatus,
    pub page_url: String,
    pub formats: Vec<FabAssetFormat>,
}

impl FabListingInfo {
    pub fn has_additional_files(&self) -> bool {
        self.formats
            .iter()
            .any(|f| f.code == FAB_ADDITIONAL_FILES_FORMAT && !f.files.is_empty())
    }
}

#[derive(Debug, Clone)]
enum DownloadSource {
    DirectUrl {
        url: String,
        file_name: String,
        size_bytes: u64,
    },
    Manifest {
        sources: Vec<ManifestCdnPair>,
        label: String,
    },
}

#[derive(Debug, Clone)]
struct ManifestCdnPair {
    manifest_url: String,
    base_url: String,
}

#[derive(Debug, Clone)]
pub struct FabDownloadedFormatResult {
    pub format_code: String,
    pub output_dir: PathBuf,
    pub downloaded_files: Vec<PathBuf>,
    pub is_companion_extra: bool,
}

pub fn human_format_label(code: &str) -> &'static str {
    match code {
        "gltf" => "glTF / GLB",
        "fbx" => "Autodesk FBX",
        "obj" => "Wavefront OBJ",
        "usd" => "Pixar USD / USDZ",
        "blender" => "Blender (.blend)",
        "maya" => "Autodesk Maya",
        "3ds-max" => "Autodesk 3ds Max",
        "cinema-4d" => "Cinema 4D",
        "unreal-engine" => "Unreal Engine Package",
        "unity" => "Unity Package",
        "additional-files" => "Additional Files (Companion Textures / Extras)",
        "converted-files" => "Converted Exchange Formats",
        _ => "3D Asset Format",
    }
}

/// Inspects a Fab listing (`GET /i/listings/{uid}`) and enumerates all offered formats & files.
pub fn inspect_listing(
    http: &HttpClient,
    config: &AppConfig,
    session_opt: Option<&mut EpicSession>,
    uid: &str,
) -> Result<FabListingInfo> {
    let bearer_opt = if let Some(sess) = session_opt {
        if sess.is_logged_in() {
            sess.ensure_valid_token(http, config)
                .ok()
                .map(|t| format!("Bearer {t}"))
        } else {
            None
        }
    } else {
        None
    };

    let listing_url = format!("{}/i/listings/{}", config.fab_host, uid);
    let mut resp = http.get_json(&listing_url, bearer_opt.as_deref())?;
    // Some Fab public `/i/listings` routes reject Epic Launcher Bearer tokens; fall back to anonymous read.
    if bearer_opt.is_some() && matches!(resp.status, 401 | 403) {
        let anon_resp = http.get_json(&listing_url, None)?;
        if anon_resp.is_success() || anon_resp.status == 404 {
            resp = anon_resp;
        }
    }
    if resp.status == 404 {
        bail!("Fab listing '{}' not found (HTTP 404).", uid);
    }
    if !resp.is_success() {
        bail!(
            "Failed to inspect Fab listing (HTTP {}): {}",
            resp.status,
            resp.body_preview(220)
        );
    }

    let listing = resp.json()?;
    let title = listing
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(uid)
        .to_string();
    let seller = listing
        .get("user")
        .and_then(|u| u.get("sellerName").or_else(|| u.get("displayName")))
        .and_then(Value::as_str)
        .unwrap_or("Unknown Seller")
        .to_string();

    let access = detect_fab_access(&listing, config.enable_entitlement_detector);

    let mut format_codes: Vec<(String, String)> = Vec::new();
    if let Some(arr) = listing.get("assetFormats").and_then(Value::as_array) {
        for item in arr {
            if let Some(ft) = item.get("assetFormatType") {
                if let Some(code) = ft.get("code").and_then(Value::as_str) {
                    if !code.is_empty() && !format_codes.iter().any(|(c, _)| c == code) {
                        let api_name = ft
                            .get("name")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| human_format_label(code))
                            .to_string();
                        format_codes.push((code.to_string(), api_name));
                    }
                }
            }
        }
    }

    // Always probe `additional-files` even if omitted from top-level summary,
    // because sellers often ship separate `textures.zip` packs under `additional-files`.
    if !format_codes
        .iter()
        .any(|(c, _)| c == FAB_ADDITIONAL_FILES_FORMAT)
    {
        format_codes.push((
            FAB_ADDITIONAL_FILES_FORMAT.to_string(),
            human_format_label(FAB_ADDITIONAL_FILES_FORMAT).to_string(),
        ));
    }

    let mut formats = Vec::new();
    for (code, label) in format_codes {
        let fmt_url = format!(
            "{}/i/listings/{}/asset-formats/{}",
            config.fab_host, uid, code
        );
        let mut fmt_resp = http.get_json(&fmt_url, bearer_opt.as_deref())?;
        if bearer_opt.is_some() && matches!(fmt_resp.status, 401 | 403) {
            let anon_fmt = http.get_json(&fmt_url, None)?;
            if anon_fmt.is_success() {
                fmt_resp = anon_fmt;
            }
        }
        if !fmt_resp.is_success() {
            // If `additional-files` wasn't present on this listing, silently skip it.
            if code == FAB_ADDITIONAL_FILES_FORMAT {
                continue;
            }
            formats.push(FabAssetFormat {
                code,
                label,
                files: Vec::new(),
                unreal_versions: Vec::new(),
                fetch_error: Some(format!("HTTP {}", fmt_resp.status)),
            });
            continue;
        }
        let fmt_json = fmt_resp.json().unwrap_or(Value::Null);
        let mut files = Vec::new();
        if let Some(raw_files) = fmt_json.get("files").and_then(Value::as_array) {
            for rf in raw_files {
                let f_uid = rf
                    .get("uid")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if f_uid.is_empty() {
                    continue;
                }
                files.push(FabFormatFile {
                    uid: f_uid,
                    name: rf
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("asset.zip")
                        .to_string(),
                    size_bytes: rf.get("size").and_then(Value::as_u64).unwrap_or(0),
                    file_type: rf
                        .get("fileType")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    status: rf
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("ready")
                        .to_string(),
                });
            }
        }

        let mut unreal_versions = Vec::new();
        if let Some(raw_vers) = fmt_json.get("versions").and_then(Value::as_array) {
            for rv in raw_vers {
                let engines: Vec<String> = rv
                    .get("engineVersions")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(String::from)
                            .collect()
                    })
                    .unwrap_or_default();
                unreal_versions.push(FabUnrealVersion {
                    uid: rv
                        .get("uid")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    name: rv
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    artifact_id: rv
                        .get("artifactId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    engine_versions: engines,
                });
            }
        }

        if code == FAB_ADDITIONAL_FILES_FORMAT && files.is_empty() {
            continue;
        }
        formats.push(FabAssetFormat {
            code,
            label,
            files,
            unreal_versions,
            fetch_error: None,
        });
    }

    Ok(FabListingInfo {
        uid: uid.to_string(),
        title,
        seller,
        access,
        page_url: format!("{}/listings/{}", config.fab_host, uid),
        formats,
    })
}

/// Downloads all selected formats of a Fab listing (plus `additional-files` companion textures if enabled)
/// into `<model_root>/<format_code>/`.
pub fn download_fab_formats<F>(
    http: &HttpClient,
    config: &AppConfig,
    session: &mut EpicSession,
    listing: &FabListingInfo,
    selected_format_codes: &[String],
    model_root: &Path,
    cancel_flag: &AtomicBool,
    on_status: F,
) -> Result<Vec<FabDownloadedFormatResult>>
where
    F: Fn(f32, &str) + Send + Sync,
{
    let bearer_opt = if session.is_logged_in() {
        Some(format!("Bearer {}", session.ensure_valid_token(http, config)?))
    } else {
        None
    };

    let mut target_codes: Vec<(String, bool)> = selected_format_codes
        .iter()
        .map(|c| (c.clone(), false))
        .collect();

    // Automatically pull `additional-files` (separate textures.zip) when downloading non-UE formats
    if config.include_fab_additional_files
        && listing.has_additional_files()
        && !target_codes
            .iter()
            .any(|(c, _)| c == FAB_ADDITIONAL_FILES_FORMAT)
    {
        target_codes.push((FAB_ADDITIONAL_FILES_FORMAT.to_string(), true));
    }

    if target_codes.is_empty() {
        bail!("No Fab asset format was selected for download.");
    }

    let mut results = Vec::new();
    let total_targets = target_codes.len();

    for (target_idx, (fmt_code, is_extra)) in target_codes.into_iter().enumerate() {
        let base_progress = target_idx as f32 / total_targets as f32;
        let span = 1.0 / total_targets as f32;

        let fmt_entry = listing
            .formats
            .iter()
            .find(|f| f.code == fmt_code)
            .ok_or_else(|| anyhow!("Listing does not offer format '{}'", fmt_code))?;

        let sources = if fmt_code == FAB_UNREAL_FORMAT {
            let Some(ref bearer) = bearer_opt else {
                bail!("Unreal Engine packages require Epic Games login in Accounts.");
            };
            vec![resolve_unreal_manifest_source(
                http,
                config,
                &session.account_id,
                bearer,
                listing,
                &config.preferred_ue_version,
            )?]
        } else {
            resolve_direct_format_sources(
                http,
                config,
                bearer_opt.as_deref(),
                &listing.uid,
                fmt_entry,
            )?
        };

        let fmt_dir = model_root.join(&fmt_code);
        fs::create_dir_all(&fmt_dir)?;
        let mut downloaded_files = Vec::new();
        let src_count = sources.len().max(1);

        for (s_idx, src) in sources.into_iter().enumerate() {
            let sub_base = base_progress + span * (s_idx as f32 / src_count as f32);
            let sub_span = span / src_count as f32;

            match src {
                DownloadSource::DirectUrl {
                    url,
                    file_name,
                    size_bytes,
                } => {
                    let safe_name = sanitize_simple_filename(&file_name);
                    let dest = fmt_dir.join(&safe_name);
                    on_status(sub_base, &format!("[{fmt_code}] Downloading {safe_name}..."));
                    http.download_to_file_resumable(
                        &url,
                        &dest,
                        size_bytes,
                        config.max_retries,
                        cancel_flag,
                        |done, total| {
                            let frac = if total > 0 {
                                (done as f32 / total as f32).clamp(0.0, 1.0)
                            } else {
                                0.5
                            };
                            on_status(
                                sub_base + sub_span * frac,
                                &format!(
                                    "[{}] {} ({:.1} / {:.1} MB)",
                                    fmt_code,
                                    safe_name,
                                    done as f64 / 1_048_576.0,
                                    total as f64 / 1_048_576.0
                                ),
                            );
                        },
                    )?;
                    downloaded_files.push(dest);
                }
                DownloadSource::Manifest {
                    sources: cdn_pairs,
                    label,
                } => {
                    on_status(
                        sub_base,
                        &format!("[{fmt_code}] Fetching manifest ({label})..."),
                    );
                    let (manifest, base_urls) = fetch_first_valid_manifest(http, &cdn_pairs)?;
                    let staging_chunks = fmt_dir.join(".staging_chunks");
                    let assembled = download_and_assemble_manifest(
                        http,
                        &manifest,
                        &base_urls,
                        &staging_chunks,
                        &fmt_dir,
                        config.parallel_chunks,
                        cancel_flag,
                        |done_chunks, total_chunks, msg| {
                            let frac = if total_chunks > 0 {
                                (done_chunks as f32 / total_chunks as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            on_status(
                                sub_base + sub_span * frac,
                                &format!("[{fmt_code}] {msg}"),
                            );
                        },
                    )?;
                    downloaded_files.extend(assembled);
                }
            }
        }

        results.push(FabDownloadedFormatResult {
            format_code: fmt_code,
            output_dir: fmt_dir,
            downloaded_files,
            is_companion_extra: is_extra,
        });
    }

    Ok(results)
}

fn resolve_direct_format_sources(
    http: &HttpClient,
    config: &AppConfig,
    bearer: Option<&str>,
    listing_uid: &str,
    fmt: &FabAssetFormat,
) -> Result<Vec<DownloadSource>> {
    // Re-fetch format files with bearer token (when available) or anonymously in case listing metadata omitted file UIDs.
    let files = if fmt.files.is_empty() {
        let fmt_url = format!(
            "{}/i/listings/{}/asset-formats/{}",
            config.fab_host, listing_uid, fmt.code
        );
        let mut resp = http.get_json(&fmt_url, bearer)?;
        if bearer.is_some() && matches!(resp.status, 401 | 403) {
            let anon = http.get_json(&fmt_url, None)?;
            if anon.is_success() {
                resp = anon;
            }
        }
        let mut out = Vec::new();
        if resp.is_success() {
            if let Ok(j) = resp.json() {
                if let Some(arr) = j.get("files").and_then(Value::as_array) {
                    for rf in arr {
                        if let Some(f_uid) = rf.get("uid").and_then(Value::as_str) {
                            out.push(FabFormatFile {
                                uid: f_uid.to_string(),
                                name: rf
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("asset.zip")
                                    .to_string(),
                                size_bytes: rf.get("size").and_then(Value::as_u64).unwrap_or(0),
                                file_type: String::new(),
                                status: rf
                                    .get("status")
                                    .and_then(Value::as_str)
                                    .unwrap_or("ready")
                                    .to_string(),
                            });
                        }
                    }
                }
            }
        }
        out
    } else {
        fmt.files.clone()
    };

    if files.is_empty() {
        bail!(
            "Fab returned 0 files for format '{}'. Make sure you are signed in to Epic Games or that this listing exposes files for your account.",
            fmt.code
        );
    }

    let mut sources = Vec::new();
    for file in &files {
        if !file.status.is_empty() && file.status != "ready" {
            continue;
        }
        let egl_url = format!(
            "{}/p/egl/listings/{}/asset-formats/{}/files/{}/download-info",
            config.fab_host, listing_uid, fmt.code, file.uid
        );
        let public_url = format!(
            "{}/i/listings/{}/asset-formats/{}/files/{}/download-info",
            config.fab_host, listing_uid, fmt.code, file.uid
        );

        let resp = if let Some(b) = bearer {
            let r = http.get_json(&egl_url, Some(b))?;
            if r.is_success() {
                r
            } else {
                let pub_r = http.get_json(&public_url, None)?;
                if pub_r.is_success() {
                    pub_r
                } else {
                    r
                }
            }
        } else {
            let pub_r = http.get_json(&public_url, None)?;
            if pub_r.is_success() {
                pub_r
            } else {
                let egl_r = http.get_json(&egl_url, None)?;
                if egl_r.is_success() {
                    egl_r
                } else {
                    pub_r
                }
            }
        };

        if resp.is_cloudflare_challenge() {
            bail!(
                "Fab returned a Cloudflare anti-bot challenge (HTTP {}) while requesting download-info.",
                resp.status
            );
        }

        let parsed = parse_fab_download_info_response(
            &resp,
            &file.name,
            file.size_bytes,
            config.enable_entitlement_detector,
        )?;
        sources.push(parsed);
    }

    if sources.is_empty() {
        bail!("No ready download sources found for format '{}'", fmt.code);
    }
    Ok(sources)
}

fn resolve_unreal_manifest_source(
    http: &HttpClient,
    config: &AppConfig,
    account_id: &str,
    bearer: &str,
    listing: &FabListingInfo,
    preferred_ue: &str,
) -> Result<DownloadSource> {
    // Query owned Unreal library (`/e/accounts/{account_id}/ue/library`)
    let encoded_acc = utf8_percent_encode(account_id, NON_ALPHANUMERIC);
    let mut cursor = String::new();
    let mut matched_item: Option<Value> = None;

    loop {
        let lib_url = if cursor.is_empty() {
            format!(
                "{}/e/accounts/{}/ue/library?count=100",
                config.fab_host, encoded_acc
            )
        } else {
            let enc_cur = utf8_percent_encode(&cursor, NON_ALPHANUMERIC);
            format!(
                "{}/e/accounts/{}/ue/library?cursor={}&count=100",
                config.fab_host, encoded_acc, enc_cur
            )
        };

        let resp = http.get_json(&lib_url, Some(bearer))?;
        if resp.status == 401 || resp.status == 403 {
            bail!(
                "Fab rejected Epic session while reading UE library (HTTP {}). Re-login to Epic.",
                resp.status
            );
        }
        if !resp.is_success() {
            bail!(
                "Failed reading Fab UE library (HTTP {}): {}",
                resp.status,
                resp.body_preview(200)
            );
        }
        let doc = resp.json()?;
        if let Some(results) = doc.get("results").and_then(Value::as_array) {
            for item in results {
                let item_listing_uid = item
                    .get("listing")
                    .and_then(|l| l.get("uid"))
                    .or_else(|| item.get("listingUid"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if item_listing_uid.eq_ignore_ascii_case(&listing.uid) {
                    matched_item = Some(item.clone());
                    break;
                }
            }
        }
        if matched_item.is_some() {
            break;
        }
        let next = doc
            .get("cursors")
            .and_then(|c| c.get("next"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if next.is_empty() {
            break;
        }
        cursor = next.to_string();
    }

    let Some(item) = matched_item else {
        bail!(
            "Unreal Engine package '{}' is not in your Fab Library yet. Open {} in your browser, click 'Add to My Library', and retry.",
            listing.title,
            listing.page_url
        );
    };

    let versions = item
        .get("projectVersions")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("Fab library item has no projectVersions"))?;

    let chosen_ver = pick_best_ue_version(versions, preferred_ue)
        .ok_or_else(|| anyhow!("No compatible Unreal Engine build found in projectVersions"))?;

    let artifact_id = chosen_ver
        .get("artifactId")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Missing artifactId on Unreal build"))?;
    let asset_id = item.get("assetId").and_then(Value::as_str).unwrap_or("");
    let asset_ns = item
        .get("assetNamespace")
        .and_then(Value::as_str)
        .unwrap_or("");

    let body = serde_json::to_vec(&json!({
        "item_id": asset_id,
        "namespace": asset_ns,
        "platform": "Windows"
    }))?;
    let manifest_endpoint = format!(
        "{}/e/artifacts/{}/manifest",
        config.fab_host,
        utf8_percent_encode(artifact_id, NON_ALPHANUMERIC)
    );
    let resp = http.request(
        "POST",
        &manifest_endpoint,
        &[
            ("Accept", "application/json"),
            ("Content-Type", "application/json"),
            ("Authorization", bearer),
        ],
        Some(&body),
    )?;

    parse_fab_download_info_response(
        &resp,
        artifact_id,
        0,
        config.enable_entitlement_detector,
    )
}

fn pick_best_ue_version<'a>(versions: &'a [Value], wanted: &str) -> Option<&'a Value> {
    if !wanted.trim().is_empty() {
        for v in versions {
            if let Some(arr) = v.get("engineVersions").and_then(Value::as_array) {
                if arr
                    .iter()
                    .any(|e| e.as_str().is_some_and(|s| s.eq_ignore_ascii_case(wanted)))
                {
                    return Some(v);
                }
            }
        }
    }
    versions.iter().max_by_key(|v| {
        v.get("engineVersions")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(ue_version_score)
                    .max()
            })
            .unwrap_or(0)
    })
}

fn ue_version_score(ver: &str) -> i32 {
    let trimmed = ver.trim_start_matches("UE_");
    let mut parts = trimmed.split('.');
    let major: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor: i32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    major * 100 + minor
}

fn parse_fab_download_info_response(
    resp: &crate::http_client::HttpResponse,
    fallback_name: &str,
    size_hint: u64,
    detector_enabled: bool,
) -> Result<DownloadSource> {
    if let Some(access_msg) =
        explain_http_access_denial(Provider::Fab, resp.status, detector_enabled)
    {
        bail!("{access_msg}");
    }

    match resp.status {
        401 => bail!("Fab rejected Epic login (HTTP 401). Please sign in to Epic again."),
        _ if !resp.is_success() => bail!(
            "Fab download-info failed (HTTP {}): {}",
            resp.status,
            resp.body_preview(220)
        ),
        _ => {}
    }

    let doc = resp.json()?;
    let infos = doc
        .get("downloadInfo")
        .or_else(|| doc.get("download_info"))
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("Fab response missing downloadInfo array"))?;
    let info = infos
        .first()
        .ok_or_else(|| anyhow!("Fab returned empty downloadInfo array"))?;

    let pairs = pair_manifest_cdn_sources(info);
    let direct_url = info
        .get("downloadUrl")
        .or_else(|| info.get("download_url"))
        .and_then(Value::as_str)
        .unwrap_or("");

    if pairs.is_empty() && !direct_url.is_empty() {
        let mut fname = fallback_name.trim().to_string();
        if fname.is_empty() {
            fname = direct_url
                .split('?')
                .next()
                .and_then(|p| p.rsplit('/').next())
                .unwrap_or("download.zip")
                .to_string();
        }
        if !fname.contains('.') {
            fname.push_str(".zip");
        }
        return Ok(DownloadSource::DirectUrl {
            url: direct_url.to_string(),
            file_name: fname,
            size_bytes: size_hint,
        });
    }

    if !pairs.is_empty() {
        let build_ver = info
            .get("buildVersion")
            .or_else(|| info.get("build_version"))
            .and_then(Value::as_str)
            .unwrap_or(fallback_name)
            .to_string();
        return Ok(DownloadSource::Manifest {
            sources: pairs,
            label: build_ver,
        });
    }

    bail!("Fab downloadInfo contained neither a signed downloadUrl nor manifest distributionPoints")
}

fn pair_manifest_cdn_sources(info: &Value) -> Vec<ManifestCdnPair> {
    let mut manifest_urls = Vec::new();
    if let Some(points) = info
        .get("distributionPoints")
        .or_else(|| info.get("distribution_points"))
        .and_then(Value::as_array)
    {
        for pt in points {
            if let Some(u) = pt
                .get("manifestUrl")
                .or_else(|| pt.get("manifest_url"))
                .and_then(Value::as_str)
            {
                if !u.is_empty() {
                    manifest_urls.push(u.to_string());
                }
            }
        }
    }

    let base_urls: Vec<String> = info
        .get("distributionPointBaseUrls")
        .or_else(|| info.get("distribution_point_base_urls"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(|s| s.trim_end_matches('/').to_string())
                .collect()
        })
        .unwrap_or_default();

    let mut out = Vec::new();
    let mut used = std::collections::HashSet::new();

    for base in &base_urls {
        for m_url in &manifest_urls {
            if !used.contains(m_url) && m_url.starts_with(base) {
                out.push(ManifestCdnPair {
                    manifest_url: m_url.clone(),
                    base_url: base.clone(),
                });
                used.insert(m_url.clone());
                break;
            }
        }
    }

    for m_url in manifest_urls {
        if used.contains(&m_url) {
            continue;
        }
        let no_query = m_url.split('?').next().unwrap_or(&m_url);
        if let Some(slash_idx) = no_query.rfind('/') {
            if slash_idx > 8 {
                out.push(ManifestCdnPair {
                    base_url: no_query[..slash_idx].to_string(),
                    manifest_url: m_url,
                });
            }
        }
    }
    out
}

fn fetch_first_valid_manifest(
    http: &HttpClient,
    pairs: &[ManifestCdnPair],
) -> Result<(crate::epic_manifest::EpicManifest, Vec<String>)> {
    let base_urls: Vec<String> = pairs.iter().map(|p| p.base_url.clone()).collect();
    let mut last_err = anyhow!("No manifest URL provided");
    for p in pairs {
        match http.get_bytes(&p.manifest_url) {
            Ok(bytes) => match parse_manifest(&bytes) {
                Ok(m) => return Ok((m, base_urls)),
                Err(e) => last_err = e,
            },
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn sanitize_simple_filename(name: &str) -> String {
    let base = name
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("download.zip")
        .trim()
        .to_string();
    let cleaned: String = base
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    if cleaned.is_empty() {
        "download.zip".to_string()
    } else {
        cleaned
    }
}
