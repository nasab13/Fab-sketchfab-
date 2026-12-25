use crate::sketchfab::is_zip_file;
use anyhow::{anyhow, bail, Context, Result};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;
use zip::ZipArchive;

const FBX_BINARY_MAGIC: &[u8; 21] = b"Kaydara FBX Binary  \x00";
const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const GLB_CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IntegrityReport {
    pub archives_extracted: usize,
    pub models_checked: usize,
    pub references_intact: usize,
    pub references_fixed: usize,
    pub references_missing: usize,
    pub details: Vec<String>,
    pub missing_items: Vec<String>,
}

impl IntegrityReport {
    pub fn is_completely_healthy(&self) -> bool {
        self.references_missing == 0
    }

    pub fn summary_line(&self) -> String {
        format!(
            "Models checked: {} | Intact refs: {} | Auto-fixed refs: {} | Missing: {}",
            self.models_checked,
            self.references_intact,
            self.references_fixed,
            self.references_missing
        )
    }
}

/// Extracts all ZIP archives under `model_root` (up to 2 passes so nested `textures.zip`
/// inside an outer archive or `additional-files/` are also unpacked), then verifies and
/// repairs all `glTF`, `GLB`, `OBJ/MTL`, and `FBX` (Binary & ASCII) texture/buffer references.
pub fn extract_and_verify_model_package(
    model_root: &Path,
    extract_archives: bool,
    keep_archives: bool,
    fix_textures: bool,
) -> Result<IntegrityReport> {
    let mut report = IntegrityReport::default();

    if extract_archives {
        // Up to 2 passes to unpack nested texture archives (e.g. `additional-files/Textures_4K.zip`)
        for _pass in 0..2 {
            let zips = find_unextracted_zips(model_root);
            if zips.is_empty() {
                break;
            }
            for zip_path in zips {
                let target_dir = choose_zip_extract_dir(&zip_path);
                match extract_zip_safely(&zip_path, &target_dir) {
                    Ok(count) => {
                        report.archives_extracted += 1;
                        report.details.push(format!(
                            "Extracted {} file(s) from {}",
                            count,
                            zip_path
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("archive.zip")
                        ));
                        if !keep_archives {
                            let _ = fs::remove_file(&zip_path);
                        } else {
                            // Mark as processed in-memory by keeping track or renaming?
                            // If keep_archives is true, avoid re-extracting on pass 2 by breaking if no new nested zips appeared.
                        }
                    }
                    Err(e) => {
                        report.details.push(format!(
                            "Warning: could not extract {}: {}",
                            zip_path.display(),
                            e
                        ));
                    }
                }
            }
            if keep_archives {
                // Only run a second pass on newly extracted nested zips if we track them; single pass suffices when keeping outer zip.
                break;
            }
        }
    }

    if !fix_textures {
        return Ok(report);
    }

    let mut index = AssetFileIndex::build(model_root);
    let model_files = index.collect_model_files();

    // Process `.obj` before standalone `.mtl` so `mtllib` links are verified first, then all `.mtl` files.
    for path in &model_files {
        let ext = lowercase_ext(path);
        match ext.as_str() {
            "gltf" => verify_and_fix_gltf(path, model_root, &mut index, &mut report)?,
            "glb" => verify_glb(path, model_root, &mut index, &mut report)?,
            "obj" => verify_and_fix_obj(path, model_root, &mut index, &mut report)?,
            "mtl" => verify_and_fix_mtl(path, model_root, &mut index, &mut report)?,
            "fbx" => verify_and_fix_fbx(path, model_root, &mut index, &mut report)?,
            _ => {}
        }
    }

    let report_path = model_root.join("integrity_report.json");
    if let Ok(json_bytes) = serde_json::to_vec_pretty(&report) {
        let _ = fs::write(report_path, json_bytes);
    }

    Ok(report)
}

/// Same as `extract_and_verify_model_package`, optionally creating a one-time `.bak` copy
/// beside each model/material file before rewriting paths.
pub fn extract_and_verify_model_package_with_backup(
    model_root: &Path,
    extract_archives: bool,
    keep_archives: bool,
    fix_textures: bool,
    backup_before_fix: bool,
) -> Result<IntegrityReport> {
    if backup_before_fix && fix_textures {
        for entry in WalkDir::new(model_root).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let ext = lowercase_ext(p);
            if matches!(ext.as_str(), "gltf" | "obj" | "mtl") {
                let bak = p.with_extension(format!("{ext}.bak"));
                if !bak.exists() {
                    let _ = fs::copy(p, bak);
                }
            }
        }
    }
    extract_and_verify_model_package(model_root, extract_archives, keep_archives, fix_textures)
}

fn find_unextracted_zips(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in WalkDir::new(root).into_iter().filter_map(Result::ok) {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = lowercase_ext(p);
        // Never unpack `.usdz` or `.glb` (`.usdz` is an uncompressed zip container meant to stay intact!)
        if ext == "usdz" || ext == "glb" || ext == "part" {
            continue;
        }
        if ext == "zip" || is_zip_file(p) == Some(true) {
            out.push(p.to_path_buf());
        }
    }
    out
}

fn choose_zip_extract_dir(zip_path: &Path) -> PathBuf {
    let parent = zip_path.parent().unwrap_or_else(|| Path::new("."));
    // If there are multiple `.zip` archives in the same directory (e.g. LODs or texture packs),
    // extract directly into `parent` if it's a format folder so textures and meshes merge naturally,
    // unless filename collisions would occur with different model archives.
    parent.to_path_buf()
}

/// Safely extracts a ZIP archive into `dest_dir`, preventing ZipSlip (`..`, drive prefixes, absolute paths).
pub fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> Result<usize> {
    let file = File::open(zip_path)
        .with_context(|| format!("Failed opening archive {}", zip_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("Invalid ZIP header in {}", zip_path.display()))?;

    fs::create_dir_all(dest_dir)?;
    let mut extracted = 0usize;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let raw_name = entry.name().replace('\\', "/");
        let Some(safe_rel) = sanitize_relative_path(&raw_name) else {
            continue;
        };
        let out_path = dest_dir.join(&safe_rel);
        if entry.is_dir() || raw_name.ends_with('/') {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(p) = out_path.parent() {
                fs::create_dir_all(p)?;
            }
            let mut out_file = File::create(&out_path)?;
            io::copy(&mut entry, &mut out_file)?;
            extracted += 1;
        }
    }
    Ok(extracted)
}

fn sanitize_relative_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let mut clean = PathBuf::new();
    for seg in normalized.split('/') {
        let trimmed = seg.trim();
        if trimmed.is_empty() || trimmed == "." {
            continue;
        }
        if trimmed == ".." || trimmed.contains(':') {
            return None;
        }
        clean.push(trimmed);
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

fn lowercase_ext(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Global case-insensitive & UDIM-aware file index across the downloaded asset package.
struct AssetFileIndex {
    all_files: Vec<PathBuf>,
    by_lower_filename: HashMap<String, Vec<PathBuf>>,
}

impl AssetFileIndex {
    fn build(root: &Path) -> Self {
        let mut all_files = Vec::new();
        let mut by_lower_filename: HashMap<String, Vec<PathBuf>> = HashMap::new();

        for entry in WalkDir::new(root).into_iter().filter_map(Result::ok) {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            if p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n == "integrity_report.json" || n.ends_with(".part"))
            {
                continue;
            }
            let pb = p.to_path_buf();
            if let Some(fname) = pb.file_name().and_then(|s| s.to_str()) {
                let lower = fname.to_ascii_lowercase();
                by_lower_filename
                    .entry(lower.clone())
                    .or_default()
                    .push(pb.clone());

                let decoded = percent_decode_str(fname)
                    .decode_utf8_lossy()
                    .to_ascii_lowercase();
                if decoded != lower {
                    by_lower_filename
                        .entry(decoded)
                        .or_default()
                        .push(pb.clone());
                }
            }
            all_files.push(pb);
        }

        Self {
            all_files,
            by_lower_filename,
        }
    }

    fn register_new_file(&mut self, path: PathBuf) {
        if let Some(fname) = path.file_name().and_then(|s| s.to_str()) {
            let lower = fname.to_ascii_lowercase();
            let list = self.by_lower_filename.entry(lower).or_default();
            if !list.contains(&path) {
                list.push(path.clone());
            }
        }
        if !self.all_files.contains(&path) {
            self.all_files.push(path);
        }
    }

    fn collect_model_files(&self) -> Vec<PathBuf> {
        let mut models: Vec<PathBuf> = self
            .all_files
            .iter()
            .filter(|p| {
                matches!(
                    lowercase_ext(p).as_str(),
                    "gltf" | "glb" | "obj" | "mtl" | "fbx"
                )
            })
            .cloned()
            .collect();
        // Sort so `.obj` runs before `.mtl`
        models.sort_by_key(|p| match lowercase_ext(p).as_str() {
            "gltf" => 0,
            "glb" => 1,
            "obj" => 2,
            "mtl" => 3,
            "fbx" => 4,
            _ => 5,
        });
        models
    }

    /// Finds the best matching file on disk for `raw_ref` (which might be a relative URI,
    /// URL-encoded URI, Windows backslash path, or artist's hardcoded `C:\Users\...\Tex.png`),
    /// preferring files closest to `model_dir`.
    fn resolve_reference(&self, model_dir: &Path, raw_ref: &str) -> Option<PathBuf> {
        let decoded = percent_decode_str(raw_ref.trim()).decode_utf8_lossy();
        let norm = decoded.replace('\\', "/");

        // 1. Direct relative resolution from `model_dir` (exact match on disk)
        if !is_absolute_or_drive_path(&norm) {
            let direct = normalize_lexical(&model_dir.join(&norm));
            if direct.is_file() {
                // On case-insensitive filesystems (Windows), `direct.is_file()` succeeds
                // even when casing differs from disk; prefer the indexed real-case path.
                let direct_lower = direct.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
                if let Some(fname) = direct.file_name().and_then(|s| s.to_str()) {
                    if let Some(candidates) = self.by_lower_filename.get(&fname.to_ascii_lowercase())
                    {
                        if let Some(canonical) = candidates.iter().find(|c| {
                            c.to_string_lossy().replace('\\', "/").to_ascii_lowercase()
                                == direct_lower
                        }) {
                            return Some(canonical.clone());
                        }
                    }
                }
                return Some(direct);
            }
        }

        // 2. Match by trailing path suffix & filename (case-insensitive), ranked by shared suffix & proximity
        let target_filename = norm.rsplit('/').next()?.trim();
        if target_filename.is_empty() {
            return None;
        }
        let lower_name = target_filename.to_ascii_lowercase();
        let candidates = self.by_lower_filename.get(&lower_name)?;

        let norm_lower = norm.to_ascii_lowercase();
        let ref_segments: Vec<&str> = norm_lower
            .split('/')
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .collect();

        candidates
            .iter()
            .max_by_key(|cand| score_candidate_path(cand, model_dir, &ref_segments))
            .cloned()
    }

    /// Resolves UDIM texture sets (`<UDIM>`, `_UDIM`, or `.1001.` / `_1001.`) to all matching tile files.
    fn resolve_udim_tiles(&self, model_dir: &Path, raw_ref: &str) -> Vec<PathBuf> {
        let decoded = percent_decode_str(raw_ref.trim()).decode_utf8_lossy();
        let norm = decoded.replace('\\', "/");
        let Some(fname) = norm.rsplit('/').next() else {
            return Vec::new();
        };
        let lower = fname.to_ascii_lowercase();

        let pattern_parts: Option<(&str, &str)> = if let Some(idx) = lower.find("<udim>") {
            Some((&lower[..idx], &lower[idx + 6..]))
        } else if let Some(idx) = lower.find("udim") {
            Some((&lower[..idx], &lower[idx + 4..]))
        } else {
            find_4digit_udim_span(&lower).map(|(start, end)| (&lower[..start], &lower[end..]))
        };

        let Some((prefix, suffix)) = pattern_parts else {
            return Vec::new();
        };

        let mut tiles_by_num: HashMap<u16, PathBuf> = HashMap::new();
        for cand in &self.all_files {
            let Some(cf) = cand.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let cl = cf.to_ascii_lowercase();
            if cl.len() == prefix.len() + 4 + suffix.len()
                && cl.starts_with(prefix)
                && cl.ends_with(suffix)
            {
                let mid = &cl[prefix.len()..prefix.len() + 4];
                if let Ok(tile_num) = mid.parse::<u16>() {
                    if (1001..=1199).contains(&tile_num) {
                        let replace = match tiles_by_num.get(&tile_num) {
                            None => true,
                            Some(prev) => cand.starts_with(model_dir) && !prev.starts_with(model_dir),
                        };
                        if replace {
                            tiles_by_num.insert(tile_num, cand.clone());
                        }
                    }
                }
            }
        }

        let mut out: Vec<(u16, PathBuf)> = tiles_by_num.into_iter().collect();
        out.sort_by_key(|(num, _)| *num);
        out.into_iter().map(|(_, p)| p).collect()
    }
}

fn find_4digit_udim_span(lower_name: &str) -> Option<(usize, usize)> {
    let bytes = lower_name.as_bytes();
    if bytes.len() < 6 {
        return None;
    }
    for i in 0..=(bytes.len() - 4) {
        if bytes[i..i + 4].iter().all(|b| b.is_ascii_digit()) {
            let prev_ok = i == 0 || matches!(bytes[i - 1], b'.' | b'_' | b'-');
            let next_ok = i + 4 == bytes.len() || matches!(bytes[i + 4], b'.' | b'_' | b'-');
            if prev_ok && next_ok {
                if let Ok(num) = std::str::from_utf8(&bytes[i..i + 4]).unwrap().parse::<u16>() {
                    if (1001..=1199).contains(&num) {
                        return Some((i, i + 4));
                    }
                }
            }
        }
    }
    None
}

fn score_candidate_path(cand: &Path, model_dir: &Path, ref_segments: &[&str]) -> i32 {
    let mut score = 0i32;
    if cand.starts_with(model_dir) {
        score += 100;
    }
    let cand_str = cand.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
    let cand_segs: Vec<&str> = cand_str.split('/').filter(|s| !s.is_empty()).collect();
    for (a, b) in cand_segs.iter().rev().zip(ref_segments.iter().rev()) {
        if a == b {
            score += 25;
        } else {
            break;
        }
    }
    score
}

fn is_absolute_or_drive_path(s: &str) -> bool {
    s.starts_with('/')
        || s.starts_with("//")
        || (s.len() >= 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.as_bytes()[1] == b':')
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Ensures `resolved_file` lives inside `model_dir` (copying it into `model_dir/<preferred_subdir>/`
/// if it came from e.g. sibling `additional-files/`), and returns a clean forward-slash relative path
/// from `model_dir`.
fn ensure_local_and_rel_uri(
    resolved_file: &Path,
    model_dir: &Path,
    preferred_subdir: &str,
    index: &mut AssetFileIndex,
) -> Result<String> {
    let norm_model_dir = normalize_lexical(model_dir);
    let norm_resolved = normalize_lexical(resolved_file);

    let local_target = if norm_resolved.starts_with(&norm_model_dir) {
        norm_resolved
    } else {
        let fname = norm_resolved
            .file_name()
            .ok_or_else(|| anyhow!("Resolved asset has no filename"))?;
        let dest_dir = if preferred_subdir.is_empty() {
            norm_model_dir.clone()
        } else {
            norm_model_dir.join(preferred_subdir)
        };
        fs::create_dir_all(&dest_dir)?;
        let dest = dest_dir.join(fname);
        if !dest.is_file() {
            fs::copy(&norm_resolved, &dest).with_context(|| {
                format!(
                    "Failed copying companion file {} -> {}",
                    norm_resolved.display(),
                    dest.display()
                )
            })?;
            index.register_new_file(dest.clone());
        }
        dest
    };

    let rel = local_target
        .strip_prefix(&norm_model_dir)
        .unwrap_or(&local_target);
    Ok(rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/"))
}

// ============================================================================
// 1. glTF 2.0 (.gltf) Verifier & Relative URI Auto-Fixer
// ============================================================================
fn verify_and_fix_gltf(
    gltf_path: &Path,
    _model_root: &Path,
    index: &mut AssetFileIndex,
    report: &mut IntegrityReport,
) -> Result<()> {
    let raw = fs::read_to_string(gltf_path)
        .with_context(|| format!("Failed reading {}", gltf_path.display()))?;
    let mut doc: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            report.references_missing += 1;
            report.missing_items.push(format!(
                "Malformed glTF JSON {}: {}",
                gltf_path.display(),
                e
            ));
            return Ok(());
        }
    };

    report.models_checked += 1;
    let model_dir = gltf_path.parent().unwrap_or_else(|| Path::new("."));
    let model_name = gltf_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("scene.gltf");
    let mut modified = false;

    // Verify & fix `buffers[].uri` + `byteLength`
    if let Some(buffers) = doc.get_mut("buffers").and_then(Value::as_array_mut) {
        for (b_idx, buf_obj) in buffers.iter_mut().enumerate() {
            let declared_len = buf_obj
                .get("byteLength")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let Some(uri_str) = buf_obj
                .get("uri")
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            if uri_str.starts_with("data:") {
                report.references_intact += 1;
                continue;
            }

            let direct_path = normalize_lexical(&model_dir.join(
                percent_decode_str(&uri_str)
                    .decode_utf8_lossy()
                    .replace('\\', "/"),
            ));
            let direct_intact = direct_path.is_file() && !uri_str.contains('\\');

            if direct_intact {
                check_buffer_length(&direct_path, declared_len, model_name, report);
                report.references_intact += 1;
            } else if let Some(found) = index.resolve_reference(model_dir, &uri_str) {
                let new_uri = ensure_local_and_rel_uri(&found, model_dir, "", index)?;
                let verified_path = model_dir.join(&new_uri);
                check_buffer_length(&verified_path, declared_len, model_name, report);
                buf_obj["uri"] = Value::String(new_uri.clone());
                modified = true;
                report.references_fixed += 1;
                report.details.push(format!(
                    "[glTF:{}] Fixed buffer[{}] URI '{}' -> '{}'",
                    model_name, b_idx, uri_str, new_uri
                ));
            } else {
                report.references_missing += 1;
                report.missing_items.push(format!(
                    "[glTF:{}] Missing binary buffer '{}'",
                    model_name, uri_str
                ));
            }
        }
    }

    // Verify & fix `images[].uri`
    if let Some(images) = doc.get_mut("images").and_then(Value::as_array_mut) {
        for (i_idx, img_obj) in images.iter_mut().enumerate() {
            if img_obj.get("bufferView").is_some() && img_obj.get("uri").is_none() {
                report.references_intact += 1;
                continue;
            }
            let Some(uri_str) = img_obj
                .get("uri")
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                continue;
            };
            if uri_str.starts_with("data:") {
                report.references_intact += 1;
                continue;
            }

            let decoded_rel = percent_decode_str(&uri_str)
                .decode_utf8_lossy()
                .replace('\\', "/");
            let direct_path = normalize_lexical(&model_dir.join(&decoded_rel));
            let direct_intact = !is_absolute_or_drive_path(&decoded_rel)
                && direct_path.is_file()
                && !uri_str.contains('\\');

            if direct_intact {
                report.references_intact += 1;
            } else if let Some(found) = index.resolve_reference(model_dir, &uri_str) {
                let new_uri = ensure_local_and_rel_uri(&found, model_dir, "textures", index)?;
                img_obj["uri"] = Value::String(new_uri.clone());
                modified = true;
                report.references_fixed += 1;
                report.details.push(format!(
                    "[glTF:{}] Fixed image[{}] URI '{}' -> '{}'",
                    model_name, i_idx, uri_str, new_uri
                ));
            } else {
                report.references_missing += 1;
                report.missing_items.push(format!(
                    "[glTF:{}] Missing texture '{}'",
                    model_name, uri_str
                ));
            }
        }
    }

    if modified {
        let updated = serde_json::to_vec_pretty(&doc)?;
        fs::write(gltf_path, updated)?;
    }

    Ok(())
}

fn check_buffer_length(
    bin_path: &Path,
    declared_len: u64,
    model_name: &str,
    report: &mut IntegrityReport,
) {
    if let Ok(meta) = fs::metadata(bin_path) {
        if meta.len() < declared_len {
            report.references_missing += 1;
            report.missing_items.push(format!(
                "[glTF:{}] Truncated .bin buffer '{}': disk {} bytes < declared {} bytes",
                model_name,
                bin_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("scene.bin"),
                meta.len(),
                declared_len
            ));
        }
    }
}

// ============================================================================
// 2. GLB (.glb) Binary Container Verifier
// ============================================================================
fn verify_glb(
    glb_path: &Path,
    _model_root: &Path,
    index: &mut AssetFileIndex,
    report: &mut IntegrityReport,
) -> Result<()> {
    let bytes = fs::read(glb_path)
        .with_context(|| format!("Failed reading GLB {}", glb_path.display()))?;
    report.models_checked += 1;
    let model_name = glb_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model.glb");
    let model_dir = glb_path.parent().unwrap_or_else(|| Path::new("."));

    if bytes.len() < 20 {
        report.references_missing += 1;
        report
            .missing_items
            .push(format!("[GLB:{}] File truncated (< 20 bytes)", model_name));
        return Ok(());
    }

    let magic = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    let declared_total = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;

    if magic != GLB_MAGIC || version != 2 || declared_total > bytes.len() {
        report.references_missing += 1;
        report.missing_items.push(format!(
            "[GLB:{}] Invalid GLB header (magic=0x{:08X}, v={}, declared={} vs actual={})",
            model_name,
            magic,
            version,
            declared_total,
            bytes.len()
        ));
        return Ok(());
    }

    let mut offset = 12usize;
    let mut json_doc: Option<Value> = None;
    let mut bin_chunk_len: u64 = 0;

    while offset + 8 <= declared_total {
        let chunk_len = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let chunk_type = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
        offset += 8;
        if offset + chunk_len > declared_total {
            report.references_missing += 1;
            report.missing_items.push(format!(
                "[GLB:{}] Truncated chunk 0x{:08X}",
                model_name, chunk_type
            ));
            return Ok(());
        }
        let chunk_slice = &bytes[offset..offset + chunk_len];
        offset += chunk_len;

        if chunk_type == GLB_CHUNK_JSON {
            json_doc = serde_json::from_slice(chunk_slice).ok();
        } else if chunk_type == GLB_CHUNK_BIN {
            bin_chunk_len = chunk_len as u64;
        }
    }

    let Some(doc) = json_doc else {
        report.references_missing += 1;
        report
            .missing_items
            .push(format!("[GLB:{}] Missing or invalid JSON chunk", model_name));
        return Ok(());
    };

    if let Some(buffers) = doc.get("buffers").and_then(Value::as_array) {
        for buf in buffers {
            if buf.get("uri").is_none() {
                let needed = buf.get("byteLength").and_then(Value::as_u64).unwrap_or(0);
                if bin_chunk_len >= needed {
                    report.references_intact += 1;
                } else {
                    report.references_missing += 1;
                    report.missing_items.push(format!(
                        "[GLB:{}] Embedded BIN chunk ({} B) smaller than buffer byteLength ({} B)",
                        model_name, bin_chunk_len, needed
                    ));
                }
            }
        }
    }

    if let Some(images) = doc.get("images").and_then(Value::as_array) {
        for img in images {
            if img.get("bufferView").is_some() {
                report.references_intact += 1;
            } else if let Some(uri) = img.get("uri").and_then(Value::as_str) {
                if uri.starts_with("data:") {
                    report.references_intact += 1;
                } else {
                    let direct = model_dir.join(uri.replace('\\', "/"));
                    if direct.is_file() {
                        report.references_intact += 1;
                    } else if let Some(found) = index.resolve_reference(model_dir, uri) {
                        let _ = ensure_local_and_rel_uri(&found, model_dir, "", index)?;
                        report.references_fixed += 1;
                    } else {
                        report.references_missing += 1;
                        report.missing_items.push(format!(
                            "[GLB:{}] Missing external texture '{}'",
                            model_name, uri
                        ));
                    }
                }
            }
        }
    }

    Ok(())
}

// ============================================================================
// 3. Wavefront OBJ & MTL Verifier & Path Auto-Fixer
// ============================================================================
fn verify_and_fix_obj(
    obj_path: &Path,
    _model_root: &Path,
    index: &mut AssetFileIndex,
    report: &mut IntegrityReport,
) -> Result<()> {
    let Ok(raw) = fs::read_to_string(obj_path) else {
        return Ok(());
    };
    report.models_checked += 1;
    let model_dir = obj_path.parent().unwrap_or_else(|| Path::new("."));
    let model_name = obj_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model.obj");

    let mut out_lines = Vec::new();
    let mut modified = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = strip_keyword_ci(trimmed, "mtllib") {
            let mtl_ref = rest.trim();
            if !mtl_ref.is_empty() {
                let norm = mtl_ref.replace('\\', "/");
                let direct = normalize_lexical(&model_dir.join(&norm));
                if !is_absolute_or_drive_path(&norm) && direct.is_file() && !mtl_ref.contains('\\')
                {
                    report.references_intact += 1;
                    out_lines.push(line.to_string());
                } else if let Some(found) = index.resolve_reference(model_dir, mtl_ref) {
                    let new_rel = ensure_local_and_rel_uri(&found, model_dir, "", index)?;
                    out_lines.push(format!("mtllib {new_rel}"));
                    modified = true;
                    report.references_fixed += 1;
                    report.details.push(format!(
                        "[OBJ:{}] Fixed mtllib '{}' -> '{}'",
                        model_name, mtl_ref, new_rel
                    ));
                } else {
                    report.references_missing += 1;
                    report.missing_items.push(format!(
                        "[OBJ:{}] Missing material library '{}'",
                        model_name, mtl_ref
                    ));
                    out_lines.push(line.to_string());
                }
                continue;
            }
        }
        out_lines.push(line.to_string());
    }

    if modified {
        fs::write(obj_path, out_lines.join("\n") + "\n")?;
    }
    Ok(())
}

fn verify_and_fix_mtl(
    mtl_path: &Path,
    _model_root: &Path,
    index: &mut AssetFileIndex,
    report: &mut IntegrityReport,
) -> Result<()> {
    let Ok(raw) = fs::read_to_string(mtl_path) else {
        return Ok(());
    };
    let mtl_dir = mtl_path.parent().unwrap_or_else(|| Path::new("."));
    let mtl_name = mtl_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("material.mtl");

    let mut out_lines = Vec::new();
    let mut modified = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some((keyword, options_prefix, tex_path)) = parse_mtl_map_line(trimmed) {
            let norm = tex_path.replace('\\', "/");
            let direct = normalize_lexical(&mtl_dir.join(&norm));
            if !is_absolute_or_drive_path(&norm) && direct.is_file() && !tex_path.contains('\\') {
                report.references_intact += 1;
                out_lines.push(line.to_string());
            } else if let Some(found) = index.resolve_reference(mtl_dir, &tex_path) {
                let new_rel = ensure_local_and_rel_uri(&found, mtl_dir, "textures", index)?;
                let rebuilt = if options_prefix.is_empty() {
                    format!("{keyword} {new_rel}")
                } else {
                    format!("{keyword} {options_prefix} {new_rel}")
                };
                out_lines.push(rebuilt);
                modified = true;
                report.references_fixed += 1;
                report.details.push(format!(
                    "[MTL:{}] Fixed {} '{}' -> '{}'",
                    mtl_name, keyword, tex_path, new_rel
                ));
            } else {
                report.references_missing += 1;
                report.missing_items.push(format!(
                    "[MTL:{}] Missing texture ({}) '{}'",
                    mtl_name, keyword, tex_path
                ));
                out_lines.push(line.to_string());
            }
        } else {
            out_lines.push(line.to_string());
        }
    }

    if modified {
        fs::write(mtl_path, out_lines.join("\n") + "\n")?;
    }
    Ok(())
}

fn strip_keyword_ci<'a>(line: &'a str, kw: &str) -> Option<&'a str> {
    if line.len() > kw.len() && line[..kw.len()].eq_ignore_ascii_case(kw) {
        let next = line.as_bytes()[kw.len()];
        if next == b' ' || next == b'\t' {
            return Some(&line[kw.len()..]);
        }
    }
    None
}

/// Parses an MTL texture map statement such as `map_Bump -bm 1.0 C:\Tex\norm.png`,
/// separating `(keyword, options_string, texture_path)`.
fn parse_mtl_map_line(trimmed: &str) -> Option<(&str, String, String)> {
    if trimmed.starts_with('#') || trimmed.is_empty() {
        return None;
    }
    let first_ws = trimmed.find(|c: char| c.is_whitespace())?;
    let kw = &trimmed[..first_ws];
    let lower_kw = kw.to_ascii_lowercase();
    let is_map = lower_kw.starts_with("map_")
        || matches!(
            lower_kw.as_str(),
            "bump" | "disp" | "decal" | "refl" | "norm"
        );
    if !is_map {
        return None;
    }

    let rest = trimmed[first_ws..].trim();
    if rest.is_empty() {
        return None;
    }

    // Walk MTL `-flag arg1 ...` options before the filename
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    let mut idx = 0usize;
    let mut opts = Vec::new();
    while idx < tokens.len() && tokens[idx].starts_with('-') {
        let flag = tokens[idx];
        let arity = match flag {
            "-blendu" | "-blendv" | "-cc" | "-clamp" | "-imfchan" | "-bm" | "-boost"
            | "-texres" | "-type" => 1,
            "-mm" => 2,
            "-o" | "-s" | "-t" => 3,
            _ => 1,
        };
        let end = (idx + 1 + arity).min(tokens.len());
        // Ensure we leave at least 1 token for the filename!
        if end >= tokens.len() {
            break;
        }
        opts.extend_from_slice(&tokens[idx..end]);
        idx = end;
    }

    // Reconstruct trailing filename preserving spaces if any
    let options_str = opts.join(" ");
    let tex_part = if idx == 0 {
        rest.to_string()
    } else {
        tokens[idx..].join(" ")
    };
    let clean_tex = tex_part.trim_matches('"').trim().to_string();
    if clean_tex.is_empty() {
        None
    } else {
        Some((kw, options_str, clean_tex))
    }
}

// ============================================================================
// 4. Autodesk FBX (Binary v7100..v7700+ & ASCII) Texture Parser & Stager
// ============================================================================
#[derive(Debug, Clone)]
struct FbxTexRef {
    relative: String,
    filename: String,
}

fn verify_and_fix_fbx(
    fbx_path: &Path,
    _model_root: &Path,
    index: &mut AssetFileIndex,
    report: &mut IntegrityReport,
) -> Result<()> {
    let bytes = fs::read(fbx_path)
        .with_context(|| format!("Failed reading FBX {}", fbx_path.display()))?;
    if bytes.len() < 27 {
        return Ok(());
    }

    let is_binary = bytes.starts_with(FBX_BINARY_MAGIC);
    let (refs, ascii_text_opt) = if is_binary {
        (extract_binary_fbx_texture_refs(&bytes)?, None)
    } else {
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if !text.contains("FBX") {
            return Ok(());
        }
        let r = extract_ascii_fbx_texture_refs(&text);
        (r, Some(text))
    };

    report.models_checked += 1;
    let fbx_dir = fbx_path.parent().unwrap_or_else(|| Path::new("."));
    let fbx_name = fbx_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("model.fbx");

    let mut seen = HashSet::new();
    let mut ascii_replacements: Vec<(String, String)> = Vec::new();

    for tex in refs {
        let primary = if !tex.relative.trim().is_empty() {
            tex.relative.trim()
        } else {
            tex.filename.trim()
        };
        if primary.is_empty() || !seen.insert(primary.to_ascii_lowercase()) {
            continue;
        }

        let norm = primary.replace('\\', "/");

        // Check UDIM multi-tile set first (`<UDIM>`, `UDIM`, or `1001`)
        let udim_tiles = index.resolve_udim_tiles(fbx_dir, &norm);
        if udim_tiles.len() > 1 || norm.to_ascii_lowercase().contains("udim") {
            if udim_tiles.is_empty() {
                report.references_missing += 1;
                report.missing_items.push(format!(
                    "[FBX:{}] Missing UDIM texture tiles for '{}'",
                    fbx_name, primary
                ));
                continue;
            }
            let mut staged_any = false;
            for tile in &udim_tiles {
                if stage_texture_for_fbx(tile, fbx_dir, &norm, index)? {
                    staged_any = true;
                }
            }
            if staged_any {
                report.references_fixed += 1;
                report.details.push(format!(
                    "[FBX:{}] Staged {} UDIM tile(s) for '{}'",
                    fbx_name,
                    udim_tiles.len(),
                    primary
                ));
            } else {
                report.references_intact += 1;
            }
            continue;
        }

        // Single texture reference
        let direct = if !is_absolute_or_drive_path(&norm) {
            Some(normalize_lexical(&fbx_dir.join(&norm)))
        } else {
            None
        };
        if let Some(ref d) = direct {
            if d.is_file() {
                report.references_intact += 1;
                continue;
            }
        }

        if let Some(found) = index
            .resolve_reference(fbx_dir, &norm)
            .or_else(|| index.resolve_reference(fbx_dir, &tex.filename))
        {
            let _ = stage_texture_for_fbx(&found, fbx_dir, &norm, index)?;
            if ascii_text_opt.is_some() {
                let rel_new = ensure_local_and_rel_uri(&found, fbx_dir, "textures", index)?;
                if !tex.relative.is_empty() {
                    ascii_replacements.push((tex.relative.clone(), rel_new));
                }
            }
            report.references_fixed += 1;
            report.details.push(format!(
                "[FBX:{}] Staged companion texture for '{}' from '{}'",
                fbx_name,
                primary,
                found
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("texture")
            ));
        } else {
            report.references_missing += 1;
            report.missing_items.push(format!(
                "[FBX:{}] Missing texture '{}'",
                fbx_name, primary
            ));
        }
    }

    // For ASCII FBX, also rewrite broken `RelativeFilename` strings directly
    if let Some(mut ascii_body) = ascii_text_opt {
        if !ascii_replacements.is_empty() {
            for (old_val, new_val) in ascii_replacements {
                let needle = format!("\"{old_val}\"");
                let replacement = format!("\"{new_val}\"");
                ascii_body = ascii_body.replace(&needle, &replacement);
            }
            fs::write(fbx_path, ascii_body)?;
        }
    }

    Ok(())
}

/// Stages a resolved texture so every FBX importer (Blender, Unreal, Unity, Maya, 3ds Max, Godot)
/// resolves it immediately without mutating binary FBX node `EndOffset` pointers:
/// - If `fbx_rel_ref` is a safe relative path inside `fbx_dir` (e.g. `Textures/Helm_D.png`),
///   stages the file at that exact relative path;
/// - Also ensures the texture is reachable next to the `.fbx` (or `<fbx_dir>/textures/`) when the
///   FBX stored `../../Artist/Desktop/Helm_D.png` or `C:\...`.
fn stage_texture_for_fbx(
    source_tex: &Path,
    fbx_dir: &Path,
    fbx_rel_ref: &str,
    index: &mut AssetFileIndex,
) -> Result<bool> {
    let fname = source_tex
        .file_name()
        .ok_or_else(|| anyhow!("Texture has no filename"))?;
    let mut copied_any = false;

    // 1. If `fbx_rel_ref` is a non-traversing relative subpath (like `textures/foo.png`), populate that exact path!
    if !is_absolute_or_drive_path(fbx_rel_ref) && !fbx_rel_ref.contains("..") {
        if let Some(safe_rel) = sanitize_relative_path(fbx_rel_ref) {
            let target_dir = if safe_rel.parent().is_some_and(|p| !p.as_os_str().is_empty()) {
                fbx_dir.join(safe_rel.parent().unwrap())
            } else {
                fbx_dir.to_path_buf()
            };
            fs::create_dir_all(&target_dir)?;
            let dest = target_dir.join(fname);
            if !dest.is_file() {
                fs::copy(source_tex, &dest)?;
                index.register_new_file(dest);
                copied_any = true;
            }
            return Ok(copied_any);
        }
    }

    // 2. Otherwise (broken `../../` or `C:\Users\...` path in binary FBX), stage directly next to `.fbx`
    // AND inside `<fbx_dir>/textures/` if not already inside `fbx_dir`.
    let adjacent = fbx_dir.join(fname);
    if !adjacent.is_file() {
        fs::create_dir_all(fbx_dir)?;
        fs::copy(source_tex, &adjacent)?;
        index.register_new_file(adjacent);
        copied_any = true;
    }
    Ok(copied_any)
}

#[derive(Clone, Copy)]
struct FbxNodeHeader {
    end_offset: usize,
    num_props: usize,
    props_len: usize,
    name_start: usize,
    name_len: usize,
    children_start: usize,
}

fn read_fbx_node_header(bytes: &[u8], pos: usize, wide64: bool) -> Option<FbxNodeHeader> {
    let fixed = if wide64 { 25 } else { 13 };
    if pos + fixed > bytes.len() {
        return None;
    }
    let (end_offset, num_props, props_len, name_len_pos) = if wide64 {
        let e = u64::from_le_bytes(bytes[pos..pos + 8].try_into().ok()?) as usize;
        let np = u64::from_le_bytes(bytes[pos + 8..pos + 16].try_into().ok()?) as usize;
        let pl = u64::from_le_bytes(bytes[pos + 16..pos + 24].try_into().ok()?) as usize;
        (e, np, pl, pos + 24)
    } else {
        let e = u32::from_le_bytes(bytes[pos..pos + 4].try_into().ok()?) as usize;
        let np = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        let pl = u32::from_le_bytes(bytes[pos + 8..pos + 12].try_into().ok()?) as usize;
        (e, np, pl, pos + 12)
    };
    let name_len = bytes[name_len_pos] as usize;
    let name_start = name_len_pos + 1;
    let children_start = name_start.checked_add(name_len)?.checked_add(props_len)?;
    if end_offset != 0 && (end_offset > bytes.len() || children_start > end_offset) {
        return None;
    }
    Some(FbxNodeHeader {
        end_offset,
        num_props,
        props_len,
        name_start,
        name_len,
        children_start,
    })
}

fn read_fbx_first_string_prop(bytes: &[u8], hdr: &FbxNodeHeader) -> Option<String> {
    if hdr.num_props == 0 || hdr.props_len < 5 {
        return None;
    }
    let mut p = hdr.name_start + hdr.name_len;
    let end = p + hdr.props_len;
    for _ in 0..hdr.num_props {
        if p >= end || p >= bytes.len() {
            break;
        }
        let type_code = bytes[p];
        p += 1;
        match type_code {
            b'S' | b'R' => {
                if p + 4 > end {
                    return None;
                }
                let slen = u32::from_le_bytes(bytes[p..p + 4].try_into().ok()?) as usize;
                p += 4;
                if p + slen > end {
                    return None;
                }
                if type_code == b'S' {
                    let slice = &bytes[p..p + slen];
                    let cut = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
                    return Some(String::from_utf8_lossy(&slice[..cut]).into_owned());
                }
                p += slen;
            }
            b'Y' => p += 2,
            b'C' | b'B' => p += 1,
            b'I' | b'F' => p += 4,
            b'D' | b'L' => p += 8,
            b'f' | b'd' | b'l' | b'i' | b'b' => {
                if p + 12 > end {
                    return None;
                }
                let comp_len =
                    u32::from_le_bytes(bytes[p + 8..p + 12].try_into().ok()?) as usize;
                p += 12 + comp_len;
            }
            _ => return None,
        }
    }
    None
}

fn extract_binary_fbx_texture_refs(bytes: &[u8]) -> Result<Vec<FbxTexRef>> {
    if bytes.len() < 27 || !bytes.starts_with(FBX_BINARY_MAGIC) {
        bail!("Not a binary FBX stream");
    }
    let version = u32::from_le_bytes(bytes[23..27].try_into().unwrap());
    let wide64 = version >= 7500;
    let null_record_len = if wide64 { 25 } else { 13 };
    let mut out = Vec::new();

    let mut pos = 27usize;
    while pos + null_record_len <= bytes.len() {
        let Some(top) = read_fbx_node_header(bytes, pos, wide64) else {
            break;
        };
        if top.end_offset == 0 {
            break;
        }
        let top_name = &bytes[top.name_start..top.name_start + top.name_len];
        if top_name == b"Objects" {
            let mut cpos = top.children_start;
            while cpos + null_record_len <= top.end_offset {
                let Some(child) = read_fbx_node_header(bytes, cpos, wide64) else {
                    break;
                };
                if child.end_offset == 0 {
                    break;
                }
                let cname = &bytes[child.name_start..child.name_start + child.name_len];
                if cname == b"Texture" || cname == b"Video" {
                    let mut rel = String::new();
                    let mut file = String::new();
                    let mut spos = child.children_start;
                    while spos + null_record_len <= child.end_offset {
                        let Some(sub) = read_fbx_node_header(bytes, spos, wide64) else {
                            break;
                        };
                        if sub.end_offset == 0 {
                            break;
                        }
                        let sname = &bytes[sub.name_start..sub.name_start + sub.name_len];
                        if sname == b"RelativeFilename" {
                            if let Some(val) = read_fbx_first_string_prop(bytes, &sub) {
                                rel = val;
                            }
                        } else if sname == b"FileName" || sname == b"Filename" {
                            if let Some(val) = read_fbx_first_string_prop(bytes, &sub) {
                                file = val;
                            }
                        }
                        spos = sub.end_offset;
                    }
                    if !rel.is_empty() || !file.is_empty() {
                        out.push(FbxTexRef {
                            relative: rel,
                            filename: file,
                        });
                    }
                }
                cpos = child.end_offset;
            }
        }
        pos = top.end_offset;
    }

    Ok(out)
}

fn extract_ascii_fbx_texture_refs(text: &str) -> Vec<FbxTexRef> {
    let mut out = Vec::new();
    let mut in_tex = false;
    let mut tex_depth = 0i32;
    let mut cur_rel = String::new();
    let mut cur_file = String::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if !in_tex
            && (line.starts_with("Texture:") || line.starts_with("Video:"))
            && line.ends_with('{')
        {
            in_tex = true;
            tex_depth = 1;
            cur_rel.clear();
            cur_file.clear();
            continue;
        }
        if in_tex {
            if line.starts_with("RelativeFilename:") {
                if let Some(q) = extract_quoted_string(line) {
                    cur_rel = q;
                }
            } else if line.starts_with("FileName:") || line.starts_with("Filename:") {
                if let Some(q) = extract_quoted_string(line) {
                    cur_file = q;
                }
            }
            for ch in line.chars() {
                if ch == '{' {
                    tex_depth += 1;
                } else if ch == '}' {
                    tex_depth -= 1;
                }
            }
            if tex_depth <= 0 {
                if !cur_rel.is_empty() || !cur_file.is_empty() {
                    out.push(FbxTexRef {
                        relative: cur_rel.clone(),
                        filename: cur_file.clone(),
                    });
                }
                in_tex = false;
            }
        }
    }
    out
}

fn extract_quoted_string(line: &str) -> Option<String> {
    let first = line.find('"')?;
    let rest = &line[first + 1..];
    let second = rest.find('"')?;
    Some(rest[..second].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fab_sf_test_{}_{}",
            name,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn fixes_broken_gltf_and_companion_textures() {
        let root = make_temp_dir("gltf_fix");
        let gltf_dir = root.join("gltf");
        let extra_dir = root.join("additional-files").join("Maps");
        fs::create_dir_all(&gltf_dir).unwrap();
        fs::create_dir_all(&extra_dir).unwrap();

        fs::write(gltf_dir.join("scene.bin"), vec![0u8; 64]).unwrap();
        fs::write(extra_dir.join("Helmet_Albedo.png"), b"PNGDATA").unwrap();

        let broken_gltf = r#"{
  "asset": { "version": "2.0" },
  "buffers": [
    { "uri": ".\\SCENE.BIN", "byteLength": 64 }
  ],
  "images": [
    { "uri": "C:\\Users\\Artist\\Desktop\\Helmet_Albedo.png" }
  ]
}"#;
        let gltf_file = gltf_dir.join("scene.gltf");
        fs::write(&gltf_file, broken_gltf).unwrap();

        let report = extract_and_verify_model_package(&root, false, false, true).unwrap();
        assert_eq!(report.models_checked, 1);
        assert_eq!(report.references_missing, 0);
        assert_eq!(report.references_fixed, 2);

        let fixed: Value =
            serde_json::from_str(&fs::read_to_string(&gltf_file).unwrap()).unwrap();
        assert_eq!(fixed["buffers"][0]["uri"].as_str().unwrap(), "scene.bin");
        assert_eq!(
            fixed["images"][0]["uri"].as_str().unwrap(),
            "textures/Helmet_Albedo.png"
        );
        assert!(gltf_dir.join("textures").join("Helmet_Albedo.png").is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fixes_obj_and_mtl_with_options_and_author_paths() {
        let root = make_temp_dir("obj_mtl_fix");
        let obj_dir = root.join("obj");
        let tex_pack = root.join("additional-files");
        fs::create_dir_all(&obj_dir).unwrap();
        fs::create_dir_all(&tex_pack).unwrap();

        fs::write(obj_dir.join("sword.obj"), "mtllib C:\\Temp\\sword.mtl\nv 0 0 0\n").unwrap();
        fs::write(
            obj_dir.join("sword.mtl"),
            "newmtl Steel\nmap_Kd D:\\Exports\\steel_base.png\nmap_Bump -bm 1.25 D:\\Exports\\steel_norm.png\n",
        )
        .unwrap();
        fs::write(tex_pack.join("steel_base.png"), b"123").unwrap();
        fs::write(tex_pack.join("steel_norm.png"), b"456").unwrap();

        let report = extract_and_verify_model_package(&root, false, false, true).unwrap();
        assert_eq!(report.references_missing, 0);
        assert_eq!(report.references_fixed, 3);

        let fixed_mtl = fs::read_to_string(obj_dir.join("sword.mtl")).unwrap();
        assert!(fixed_mtl.contains("map_Kd textures/steel_base.png"));
        assert!(fixed_mtl.contains("map_Bump -bm 1.25 textures/steel_norm.png"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn stages_textures_for_ascii_and_binary_fbx_including_udim() {
        let root = make_temp_dir("fbx_udim_fix");
        let fbx_dir = root.join("fbx");
        let extra = root.join("additional-files");
        fs::create_dir_all(&fbx_dir).unwrap();
        fs::create_dir_all(&extra).unwrap();

        let ascii_fbx = r#"; FBX 7.4.0 project file
Objects:  {
    Texture: 100, "Texture::Albedo", "" {
        FileName: "C:\Work\Hero_BaseColor.1001.png"
        RelativeFilename: "..\..\Textures\Hero_BaseColor.1001.png"
    }
}
"#;
        fs::write(fbx_dir.join("hero.fbx"), ascii_fbx).unwrap();
        fs::write(extra.join("Hero_BaseColor.1001.png"), b"TILE1").unwrap();
        fs::write(extra.join("Hero_BaseColor.1002.png"), b"TILE2").unwrap();

        let report = extract_and_verify_model_package(&root, false, false, true).unwrap();
        assert_eq!(report.references_missing, 0);
        assert_eq!(report.references_fixed, 1);
        assert!(fbx_dir.join("Hero_BaseColor.1001.png").is_file());
        assert!(fbx_dir.join("Hero_BaseColor.1002.png").is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn parses_binary_fbx_v7500_and_glb_containers() {
        let root = make_temp_dir("bin_fbx_glb");
        let fbx_dir = root.join("fbx");
        let glb_dir = root.join("glb");
        let extra = root.join("additional-files");
        fs::create_dir_all(&fbx_dir).unwrap();
        fs::create_dir_all(&glb_dir).unwrap();
        fs::create_dir_all(&extra).unwrap();

        fs::write(extra.join("Mech_Normal.png"), b"NORMAL_BYTES").unwrap();

        // Synthesize a valid 64-bit Binary FBX v7500 (`Kaydara FBX Binary  \x00\x1a\x00` + u32(7500))
        // with `Objects -> Texture -> RelativeFilename ("S" prop = "Textures\\Mech_Normal.png")`
        let mut fbx = Vec::new();
        fbx.extend_from_slice(b"Kaydara FBX Binary  \x00\x1a\x00");
        fbx.extend_from_slice(&7500u32.to_le_bytes());

        let prop_str = b"Textures\\Mech_Normal.png";
        let mut rel_prop = Vec::new();
        rel_prop.push(b'S');
        rel_prop.extend_from_slice(&(prop_str.len() as u32).to_le_bytes());
        rel_prop.extend_from_slice(prop_str);

        let build_node64 = |start_offset: usize, name: &[u8], props: &[u8], children: &[u8]| -> Vec<u8> {
            let has_children = !children.is_empty();
            let total_len = 25 + name.len() + props.len() + children.len() + if has_children { 25 } else { 0 };
            let end_offset = (start_offset + total_len) as u64;
            let num_props = if props.is_empty() { 0u64 } else { 1u64 };
            let mut n = Vec::with_capacity(total_len);
            n.extend_from_slice(&end_offset.to_le_bytes());
            n.extend_from_slice(&num_props.to_le_bytes());
            n.extend_from_slice(&(props.len() as u64).to_le_bytes());
            n.push(name.len() as u8);
            n.extend_from_slice(name);
            n.extend_from_slice(props);
            n.extend_from_slice(children);
            if has_children {
                n.extend_from_slice(&[0u8; 25]);
            }
            n
        };

        // Top node `Objects` starts at offset 27; header(25) + "Objects"(7) = 32 -> child `Texture` starts at 59.
        // `Texture` header(25) + "Texture"(7) = 32 -> child `RelativeFilename` starts at 91.
        let sub_node = build_node64(91, b"RelativeFilename", &rel_prop, &[]);
        let tex_node = build_node64(59, b"Texture", &[], &sub_node);
        let obj_node = build_node64(27, b"Objects", &[], &tex_node);
        fbx.extend_from_slice(&obj_node);
        fbx.extend_from_slice(&[0u8; 25]); // file-level null record
        fs::write(fbx_dir.join("mech.fbx"), &fbx).unwrap();

        // Synthesize a valid GLB v2 with JSON chunk + 16-byte BIN chunk
        let json_bytes = br#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":16}]}"#;
        let mut padded_json = json_bytes.to_vec();
        while padded_json.len() % 4 != 0 {
            padded_json.push(b' ');
        }
        let bin_data = [0u8; 16];
        let total_glb_len = (12 + 8 + padded_json.len() + 8 + bin_data.len()) as u32;
        let mut glb = Vec::new();
        glb.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&total_glb_len.to_le_bytes());
        glb.extend_from_slice(&(padded_json.len() as u32).to_le_bytes());
        glb.extend_from_slice(&GLB_CHUNK_JSON.to_le_bytes());
        glb.extend_from_slice(&padded_json);
        glb.extend_from_slice(&(bin_data.len() as u32).to_le_bytes());
        glb.extend_from_slice(&GLB_CHUNK_BIN.to_le_bytes());
        glb.extend_from_slice(&bin_data);
        fs::write(glb_dir.join("mech.glb"), &glb).unwrap();

        let report = extract_and_verify_model_package(&root, false, false, true).unwrap();
        assert_eq!(report.models_checked, 2);
        assert_eq!(report.references_missing, 0);
        assert_eq!(report.references_intact, 1); // GLB buffer intact
        assert_eq!(report.references_fixed, 1); // Binary FBX texture staged into Textures/Mech_Normal.png
        assert!(fbx_dir.join("Textures").join("Mech_Normal.png").is_file());

        let _ = fs::remove_dir_all(&root);
    }
}
