use crate::endpoints::{EPIC_CHUNK_MAGIC, EPIC_MANIFEST_MAGIC};
use crate::http_client::HttpClient;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use flate2::read::ZlibDecoder;
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

const STORED_COMPRESSED: u8 = 0x01;
const STORED_ENCRYPTED: u8 = 0x02;
const MANIFEST_HEADER_MIN: usize = 4 * 4 + 20 + 1;
const CHUNK_HEADER_MIN: usize = 4 * 4 + 16 + 8 + 1;

#[derive(Debug, Clone)]
pub struct ChunkInfo {
    pub guid: [u32; 4],
    pub guid_hex: String,
    pub hash: u64,
    pub group: u8,
    pub secret: Option<[u32; 4]>,
}

#[derive(Debug, Clone)]
pub struct FileChunkPart {
    pub guid_hex: String,
    pub offset: u32,
    pub size: u32,
}

#[derive(Debug, Clone)]
pub struct ManifestFileEntry {
    pub filename: String,
    pub sha1: [u8; 20],
    pub parts: Vec<FileChunkPart>,
    pub total_size: u64,
}

#[derive(Debug, Clone)]
pub struct EpicManifest {
    pub feature_level: u32,
    pub build_version: String,
    pub chunks: HashMap<String, ChunkInfo>,
    pub files: Vec<ManifestFileEntry>,
}

struct LeReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> LeReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn ensure(&self, n: usize) -> Result<()> {
        if self.pos.checked_add(n).is_none_or(|end| end > self.data.len()) {
            bail!(
                "Unexpected EOF in Epic binary stream at offset {} (need {} bytes, len {})",
                self.pos,
                n,
                self.data.len()
            );
        }
        Ok(())
    }

    fn u8(&mut self) -> Result<u8> {
        self.ensure(1)?;
        let v = self.data[self.pos];
        self.pos += 1;
        Ok(v)
    }

    fn u32(&mut self) -> Result<u32> {
        self.ensure(4)?;
        let v = u32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }

    fn i32(&mut self) -> Result<i32> {
        self.ensure(4)?;
        let v = i32::from_le_bytes(self.data[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }

    fn u64(&mut self) -> Result<u64> {
        self.ensure(8)?;
        let v = u64::from_le_bytes(self.data[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok(v)
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        self.ensure(n)?;
        let slice = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(slice)
    }

    fn skip(&mut self, n: usize) -> Result<()> {
        self.ensure(n)?;
        self.pos += n;
        Ok(())
    }

    fn guid(&mut self) -> Result<[u32; 4]> {
        Ok([self.u32()?, self.u32()?, self.u32()?, self.u32()?])
    }

    /// Epic `FString`: `i32` length including NUL terminator (`> 0` ASCII/UTF-8, `< 0` UTF-16LE code units).
    fn fstring(&mut self) -> Result<String> {
        let len = self.i32()?;
        if len == 0 {
            return Ok(String::new());
        }
        if len > 0 {
            let n = len as usize;
            let raw = self.bytes(n)?;
            let trimmed = raw.strip_suffix(&[0]).unwrap_or(raw);
            Ok(String::from_utf8_lossy(trimmed).into_owned())
        } else {
            if len < -0x1FFF_FFFF {
                bail!("Invalid UTF-16 FString length {}", len);
            }
            let units = (-len) as usize;
            let raw = self.bytes(units * 2)?;
            let mut u16s = Vec::with_capacity(units);
            for pair in raw.chunks_exact(2) {
                u16s.push(u16::from_le_bytes([pair[0], pair[1]]));
            }
            if u16s.last() == Some(&0) {
                u16s.pop();
            }
            Ok(String::from_utf16_lossy(&u16s))
        }
    }

    fn end_section(&mut self, start: usize, declared_size: u32) -> Result<()> {
        let end = start
            .checked_add(declared_size as usize)
            .ok_or_else(|| anyhow!("Section size overflow"))?;
        if self.pos > end {
            bail!(
                "Section read past declared boundary (pos {} > end {})",
                self.pos,
                end
            );
        }
        if end > self.data.len() {
            bail!(
                "Section end {} exceeds buffer size {}",
                end,
                self.data.len()
            );
        }
        self.pos = end;
        Ok(())
    }
}

pub fn guid_to_hex(g: &[u32; 4]) -> String {
    format!("{:08X}{:08X}{:08X}{:08X}", g[0], g[1], g[2], g[3])
}

fn guid_le_bytes(g: &[u32; 4]) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (i, &word) in g.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn chunk_folder(feature_level: u32) -> &'static str {
    if feature_level >= 22 {
        "ChunksV5"
    } else if feature_level >= 15 {
        "ChunksV4"
    } else if feature_level >= 6 {
        "ChunksV3"
    } else if feature_level >= 3 {
        "ChunksV2"
    } else {
        "Chunks"
    }
}

/// Computes the relative CDN URL path of a chunk (`Chunks`..`ChunksV5`).
pub fn chunk_cdn_relative_path(chunk: &ChunkInfo, feature_level: u32) -> String {
    let folder = chunk_folder(feature_level);
    if feature_level >= 22 {
        let secret_part = match chunk.secret {
            Some(sec) if sec != [0, 0, 0, 0] => URL_SAFE_NO_PAD.encode(guid_le_bytes(&sec)),
            _ => "plain".to_string(),
        };
        let hash_b64 = URL_SAFE_NO_PAD.encode(chunk.hash.to_le_bytes());
        let guid_b64 = URL_SAFE_NO_PAD.encode(guid_le_bytes(&chunk.guid));
        format!(
            "{}/{}/{:02}/{}_{}.chunk",
            folder, secret_part, chunk.group, hash_b64, guid_b64
        )
    } else {
        format!(
            "{}/{:02}/{:016X}_{}.chunk",
            folder, chunk.group, chunk.hash, chunk.guid_hex
        )
    }
}

/// Parses an Epic BuildPatchServices manifest (either Binary `0x44BEC00C` or JSON format).
pub fn parse_manifest(data: &[u8]) -> Result<EpicManifest> {
    if data.len() >= 4 {
        let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        if magic == EPIC_MANIFEST_MAGIC {
            return parse_binary_manifest(data);
        }
    }
    parse_json_manifest(data)
}

fn parse_binary_manifest(data: &[u8]) -> Result<EpicManifest> {
    if data.len() < MANIFEST_HEADER_MIN {
        bail!("Binary manifest header truncated ({} bytes)", data.len());
    }
    let mut hdr = LeReader::new(data);
    let magic = hdr.u32()?;
    if magic != EPIC_MANIFEST_MAGIC {
        bail!("Invalid binary manifest magic 0x{:08X}", magic);
    }
    let header_size = hdr.u32()? as usize;
    let _uncompressed_size = hdr.u32()?;
    let _compressed_size = hdr.u32()?;
    let expected_sha1: [u8; 20] = hdr.bytes(20)?.try_into().unwrap();
    let stored_as = hdr.u8()?;

    if stored_as & STORED_ENCRYPTED != 0 {
        bail!("Encrypted Epic manifests are not supported");
    }
    if header_size < MANIFEST_HEADER_MIN || header_size > data.len() {
        bail!("Invalid binary manifest header_size {}", header_size);
    }

    let payload = &data[header_size..];
    let body_vec;
    let body: &[u8] = if stored_as & STORED_COMPRESSED != 0 {
        let mut decoder = ZlibDecoder::new(payload);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .context("Failed to zlib-decompress binary manifest body")?;
        let actual_sha1: [u8; 20] = Sha1::digest(&out).into();
        if actual_sha1 != expected_sha1 {
            bail!("Binary manifest SHA-1 mismatch after decompression");
        }
        body_vec = out;
        &body_vec
    } else {
        payload
    };

    let mut r = LeReader::new(body);
    // 1. ManifestMeta section
    let meta_start = r.pos;
    let meta_size = r.u32()?;
    let data_version = r.u8()?;
    let feature_level = r.u32()?;
    let _is_file_data = r.u8()?;
    let _app_id = r.u32()?;
    let _app_name = r.fstring()?;
    let build_version = r.fstring()?;
    let _launch_exe = r.fstring()?;
    let _launch_cmd = r.fstring()?;
    let prereq_count = r.u32()?;
    for _ in 0..prereq_count {
        let _ = r.fstring()?;
    }
    let _prereq_name = r.fstring()?;
    let _prereq_path = r.fstring()?;
    let _prereq_args = r.fstring()?;
    if data_version >= 1 {
        let _build_id = r.fstring()?;
    }
    if data_version >= 2 {
        let _uninstall_path = r.fstring()?;
        let _uninstall_args = r.fstring()?;
    }
    r.end_section(meta_start, meta_size)?;

    // 2. ChunkDataList section (Structure-of-Arrays)
    let chunks_start = r.pos;
    let chunks_size = r.u32()?;
    let _chunks_ver = r.u8()?;
    let chunk_count = r.u32()? as usize;

    let mut per_chunk_min = 16 + 8 + 20 + 1 + 4 + 8;
    if feature_level >= 22 {
        per_chunk_min += 16 + 4 + 16;
    }
    r.ensure(
        chunk_count
            .checked_mul(per_chunk_min)
            .ok_or_else(|| anyhow!("Chunk count overflow"))?,
    )?;

    let mut guids = Vec::with_capacity(chunk_count);
    for _ in 0..chunk_count {
        guids.push(r.guid()?);
    }
    let mut hashes = Vec::with_capacity(chunk_count);
    for _ in 0..chunk_count {
        hashes.push(r.u64()?);
    }
    r.skip(20 * chunk_count)?; // SHA-1 per chunk
    let groups = r.bytes(chunk_count)?.to_vec();
    r.skip(4 * chunk_count)?; // window sizes
    r.skip(8 * chunk_count)?; // file sizes

    let mut secrets = Vec::new();
    if feature_level >= 22 {
        secrets.reserve(chunk_count);
        for _ in 0..chunk_count {
            secrets.push(r.guid()?);
        }
        r.skip(4 * chunk_count)?; // compressed window sizes
        r.skip(16 * chunk_count)?; // encryption tags
    }
    r.end_section(chunks_start, chunks_size)?;

    let mut chunks = HashMap::with_capacity(chunk_count);
    for i in 0..chunk_count {
        let g = guids[i];
        let hex = guid_to_hex(&g);
        chunks.insert(
            hex.clone(),
            ChunkInfo {
                guid: g,
                guid_hex: hex,
                hash: hashes[i],
                group: groups[i],
                secret: if feature_level >= 22 {
                    Some(secrets[i])
                } else {
                    None
                },
            },
        );
    }

    // 3. FileManifestList section (Structure-of-Arrays)
    let files_start = r.pos;
    let files_size = r.u32()?;
    let _files_ver = r.u8()?;
    let file_count = r.u32()? as usize;

    let mut filenames = Vec::with_capacity(file_count);
    for _ in 0..file_count {
        filenames.push(r.fstring()?);
    }
    for _ in 0..file_count {
        let _symlink = r.fstring()?;
    }
    let mut file_sha1s = Vec::with_capacity(file_count);
    for _ in 0..file_count {
        let h: [u8; 20] = r.bytes(20)?.try_into().unwrap();
        file_sha1s.push(h);
    }
    r.skip(file_count)?; // file meta flags
    for _ in 0..file_count {
        let tag_count = r.u32()?;
        for _ in 0..tag_count {
            let _tag = r.fstring()?;
        }
    }
    let mut all_parts = Vec::with_capacity(file_count);
    for _ in 0..file_count {
        let part_count = r.u32()? as usize;
        r.ensure(part_count * 28)?;
        let mut parts = Vec::with_capacity(part_count);
        for _ in 0..part_count {
            let p_start = r.pos;
            let p_size = r.u32()?;
            let p_guid = r.guid()?;
            let offset = r.u32()?;
            let size = r.u32()?;
            r.end_section(p_start, p_size)?;
            parts.push(FileChunkPart {
                guid_hex: guid_to_hex(&p_guid),
                offset,
                size,
            });
        }
        all_parts.push(parts);
    }
    r.end_section(files_start, files_size)?;

    let mut files = Vec::with_capacity(file_count);
    for i in 0..file_count {
        let total_size: u64 = all_parts[i].iter().map(|p| p.size as u64).sum();
        files.push(ManifestFileEntry {
            filename: filenames[i].clone(),
            sha1: file_sha1s[i],
            parts: all_parts[i].clone(),
            total_size,
        });
    }

    Ok(EpicManifest {
        feature_level,
        build_version,
        chunks,
        files,
    })
}

fn parse_json_manifest(mut data: &[u8]) -> Result<EpicManifest> {
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        data = &data[3..];
    }
    let doc: Value = serde_json::from_slice(data)
        .context("Manifest is neither Epic binary 0x44BEC00C nor valid JSON")?;

    let sizes = doc
        .get("ChunkFilesizeList")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("JSON manifest missing ChunkFilesizeList"))?;
    let hashes = doc
        .get("ChunkHashList")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("JSON manifest missing ChunkHashList"))?;
    let groups = doc
        .get("DataGroupList")
        .and_then(Value::as_object)
        .ok_or_else(|| anyhow!("JSON manifest missing DataGroupList"))?;
    let file_list = doc
        .get("FileManifestList")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("JSON manifest missing FileManifestList"))?;

    let feature_level = doc
        .get("ManifestFileVersion")
        .and_then(Value::as_str)
        .map(blob_to_u64)
        .unwrap_or(18) as u32;
    let build_version = doc
        .get("BuildVersionString")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let mut chunks = HashMap::with_capacity(sizes.len());
    for key in sizes.keys() {
        let guid = parse_json_guid(key)
            .ok_or_else(|| anyhow!("Invalid chunk GUID '{}' in JSON manifest", key))?;
        let hash_str = hashes
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing hash for chunk {}", key))?;
        let group_str = groups
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing group for chunk {}", key))?;
        let hex = guid_to_hex(&guid);
        chunks.insert(
            hex.clone(),
            ChunkInfo {
                guid,
                guid_hex: hex,
                hash: blob_to_u64(hash_str),
                group: (blob_to_u64(group_str) & 0xFF) as u8,
                secret: None,
            },
        );
    }

    let mut files = Vec::with_capacity(file_list.len());
    for entry in file_list {
        let filename = entry
            .get("Filename")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("JSON FileManifestList entry missing Filename"))?
            .to_string();
        let hash_blob = entry
            .get("FileHash")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("Missing FileHash for {}", filename))?;
        let hash_bytes = blob_to_bytes(hash_blob);
        if hash_bytes.len() != 20 {
            bail!("Invalid 20-byte SHA-1 FileHash for {}", filename);
        }
        let sha1: [u8; 20] = hash_bytes.try_into().unwrap();

        let raw_parts = entry
            .get("FileChunkParts")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("Missing FileChunkParts for {}", filename))?;
        let mut parts = Vec::with_capacity(raw_parts.len());
        let mut total_size = 0u64;
        for rp in raw_parts {
            let g_str = rp
                .get("Guid")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("Missing part Guid"))?;
            let g = parse_json_guid(g_str)
                .ok_or_else(|| anyhow!("Bad part Guid '{}' in {}", g_str, filename))?;
            let offset = rp
                .get("Offset")
                .and_then(Value::as_str)
                .map(blob_to_u64)
                .unwrap_or(0) as u32;
            let size = rp
                .get("Size")
                .and_then(Value::as_str)
                .map(blob_to_u64)
                .unwrap_or(0) as u32;
            total_size += size as u64;
            parts.push(FileChunkPart {
                guid_hex: guid_to_hex(&g),
                offset,
                size,
            });
        }
        files.push(ManifestFileEntry {
            filename,
            sha1,
            parts,
            total_size,
        });
    }

    Ok(EpicManifest {
        feature_level,
        build_version,
        chunks,
        files,
    })
}

/// Epic JSON manifests encode integers as little-endian bytes, 3 decimal digits per byte (`"022000000000"` -> `22`).
pub fn blob_to_u64(blob: &str) -> u64 {
    let mut val = 0u64;
    let mut shift = 0u32;
    let bytes = blob.as_bytes();
    let mut i = 0;
    while i + 3 <= bytes.len() && shift < 64 {
        if let Ok(s) = std::str::from_utf8(&bytes[i..i + 3]) {
            if let Ok(b) = s.parse::<u64>() {
                val |= (b & 0xFF) << shift;
            }
        }
        shift += 8;
        i += 3;
    }
    val
}

pub fn blob_to_bytes(blob: &str) -> Vec<u8> {
    let bytes = blob.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 3);
    let mut i = 0;
    while i + 3 <= bytes.len() {
        if let Ok(s) = std::str::from_utf8(&bytes[i..i + 3]) {
            out.push((s.parse::<u16>().unwrap_or(0) & 0xFF) as u8);
        }
        i += 3;
    }
    out
}

fn parse_json_guid(s: &str) -> Option<[u32; 4]> {
    if s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some([
        u32::from_str_radix(&s[0..8], 16).ok()?,
        u32::from_str_radix(&s[8..16], 16).ok()?,
        u32::from_str_radix(&s[16..24], 16).ok()?,
        u32::from_str_radix(&s[24..32], 16).ok()?,
    ])
}

/// Decodes a downloaded `.chunk` binary (`0xB1FE3AA2`), decompressing zlib if flagged.
pub fn decode_chunk_bytes(data: &[u8]) -> Result<(String, Vec<u8>)> {
    if data.len() < CHUNK_HEADER_MIN {
        bail!("Chunk truncated ({} bytes)", data.len());
    }
    let mut r = LeReader::new(data);
    let magic = r.u32()?;
    if magic != EPIC_CHUNK_MAGIC {
        bail!("Invalid chunk magic 0x{:08X}", magic);
    }
    let _header_version = r.u32()?;
    let header_size = r.u32()? as usize;
    let _compressed_size = r.u32()?;
    let guid = r.guid()?;
    let _rolling_hash = r.u64()?;
    let stored_as = r.u8()?;

    if stored_as & STORED_ENCRYPTED != 0 {
        bail!("Encrypted Epic chunks are not supported");
    }
    if header_size < CHUNK_HEADER_MIN || header_size > data.len() {
        bail!("Invalid chunk header_size {}", header_size);
    }

    let raw_payload = &data[header_size..];
    let payload = if stored_as & STORED_COMPRESSED != 0 {
        let mut decoder = ZlibDecoder::new(raw_payload);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .context("Chunk zlib decompression failed")?;
        out
    } else {
        raw_payload.to_vec()
    };

    Ok((guid_to_hex(&guid), payload))
}

/// Sanitizes a manifest relative file path, rejecting traversal (`..`, `:`, leading `/`).
pub fn sanitize_manifest_rel_path(raw: &str) -> Result<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    if trimmed.is_empty() || trimmed.contains(':') {
        bail!("Unsafe manifest filename '{}'", raw);
    }
    let mut out = PathBuf::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            bail!("Path traversal rejected in manifest filename '{}'", raw);
        }
        out.push(seg);
    }
    if out.as_os_str().is_empty() {
        bail!("Empty manifest filename '{}'", raw);
    }
    Ok(out)
}

/// Downloads all required chunks in parallel across worker threads, assembles every file in
/// `manifest.files` into `output_dir`, and verifies each assembled file's SHA-1 digest.
pub fn download_and_assemble_manifest<F>(
    http: &HttpClient,
    manifest: &EpicManifest,
    base_urls: &[String],
    staging_chunks_dir: &Path,
    output_dir: &Path,
    parallel_workers: usize,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<Vec<PathBuf>>
where
    F: Fn(usize, usize, &str) + Send + Sync,
{
    if base_urls.is_empty() {
        bail!("Manifest has no CDN base URLs");
    }
    fs::create_dir_all(staging_chunks_dir)?;
    fs::create_dir_all(output_dir)?;

    let mut needed_set = HashSet::new();
    for f in &manifest.files {
        for p in &f.parts {
            needed_set.insert(p.guid_hex.clone());
        }
    }
    let mut needed_guids: Vec<String> = needed_set.into_iter().collect();
    needed_guids.sort();
    let total_chunks = needed_guids.len();

    let queue = Arc::new(Mutex::new(needed_guids));
    let done_count = Arc::new(AtomicUsize::new(0));
    let first_err: Arc<Mutex<Option<anyhow::Error>>> = Arc::new(Mutex::new(None));
    let progress_ref = &on_progress;

    let workers = parallel_workers.clamp(1, 12).min(total_chunks.max(1));
    thread::scope(|s| {
        for _ in 0..workers {
            let q = Arc::clone(&queue);
            let done = Arc::clone(&done_count);
            let err_slot = Arc::clone(&first_err);
            s.spawn(move || loop {
                if cancel_flag.load(Ordering::Relaxed) || err_slot.lock().unwrap().is_some() {
                    break;
                }
                let next_guid = {
                    let mut guard = q.lock().unwrap();
                    guard.pop()
                };
                let Some(guid_hex) = next_guid else {
                    break;
                };

                let decoded_path = staging_chunks_dir.join(format!("{guid_hex}.bin"));
                if !decoded_path.is_file() {
                    let res = fetch_and_decode_single_chunk(
                        http,
                        manifest,
                        base_urls,
                        &guid_hex,
                        &decoded_path,
                    );
                    if let Err(e) = res {
                        let mut guard = err_slot.lock().unwrap();
                        if guard.is_none() {
                            *guard = Some(e);
                        }
                        break;
                    }
                }
                let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress_ref(
                    finished,
                    total_chunks,
                    &format!("Chunk {finished}/{total_chunks}"),
                );
            });
        }
    });

    if cancel_flag.load(Ordering::Relaxed) {
        bail!("Download cancelled by user");
    }
    if let Some(err) = first_err.lock().unwrap().take() {
        return Err(err);
    }

    // Assemble files and verify SHA-1 digests
    let mut assembled_paths = Vec::with_capacity(manifest.files.len());
    for (idx, file_entry) in manifest.files.iter().enumerate() {
        if cancel_flag.load(Ordering::Relaxed) {
            bail!("Download cancelled during file assembly");
        }
        on_progress(
            total_chunks,
            total_chunks,
            &format!(
                "Assembling {}/{}: {}",
                idx + 1,
                manifest.files.len(),
                file_entry.filename
            ),
        );

        let rel = sanitize_manifest_rel_path(&file_entry.filename)?;
        let dest = output_dir.join(&rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }

        let out_file = File::create(&dest)
            .with_context(|| format!("Failed creating assembled file {}", dest.display()))?;
        let mut writer = BufWriter::with_capacity(256 * 1024, out_file);
        let mut hasher = Sha1::new();
        let mut buf = Vec::new();

        for part in &file_entry.parts {
            let chunk_bin = staging_chunks_dir.join(format!("{}.bin", part.guid_hex));
            let mut cf = File::open(&chunk_bin).with_context(|| {
                format!("Missing decoded chunk {} on disk", chunk_bin.display())
            })?;
            cf.seek(SeekFrom::Start(part.offset as u64))?;
            buf.resize(part.size as usize, 0);
            cf.read_exact(&mut buf).with_context(|| {
                format!(
                    "Chunk {} slice out of bounds (offset {}, size {})",
                    part.guid_hex, part.offset, part.size
                )
            })?;
            writer.write_all(&buf)?;
            hasher.update(&buf);
        }
        writer.flush()?;
        drop(writer);

        let digest: [u8; 20] = hasher.finalize().into();
        if digest != file_entry.sha1 {
            bail!(
                "SHA-1 integrity check failed for assembled file '{}'",
                file_entry.filename
            );
        }
        assembled_paths.push(dest);
    }

    let _ = fs::remove_dir_all(staging_chunks_dir);
    Ok(assembled_paths)
}

fn fetch_and_decode_single_chunk(
    http: &HttpClient,
    manifest: &EpicManifest,
    base_urls: &[String],
    guid_hex: &str,
    decoded_dest: &Path,
) -> Result<()> {
    let chunk = manifest
        .chunks
        .get(guid_hex)
        .ok_or_else(|| anyhow!("Manifest missing metadata for chunk {}", guid_hex))?;
    let rel_url = chunk_cdn_relative_path(chunk, manifest.feature_level);

    let mut last_err = anyhow!("No CDN base URL succeeded");
    for base in base_urls {
        let full_url = format!("{}/{}", base.trim_end_matches('/'), rel_url);
        match http.get_bytes(&full_url) {
            Ok(raw) => {
                let (actual_guid, payload) = decode_chunk_bytes(&raw)?;
                if !actual_guid.eq_ignore_ascii_case(guid_hex) {
                    last_err = anyhow!(
                        "Chunk GUID mismatch: expected {}, got {}",
                        guid_hex,
                        actual_guid
                    );
                    continue;
                }
                let tmp = decoded_dest.with_extension("tmp");
                fs::write(&tmp, &payload)?;
                fs::rename(&tmp, decoded_dest)?;
                return Ok(());
            }
            Err(e) => {
                last_err = e;
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_epic_json_blobs_and_chunk_paths() {
        assert_eq!(blob_to_u64("022000000000"), 22);
        assert_eq!(blob_to_u64("001001000000"), 257);

        let chunk = ChunkInfo {
            guid: [1, 2, 3, 4],
            guid_hex: guid_to_hex(&[1, 2, 3, 4]),
            hash: 0x0123_4567_89AB_CDEF,
            group: 7,
            secret: None,
        };
        assert_eq!(
            chunk_cdn_relative_path(&chunk, 18),
            "ChunksV4/07/0123456789ABCDEF_00000001000000020000000300000004.chunk"
        );
        let v5 = chunk_cdn_relative_path(&chunk, 22);
        assert!(v5.starts_with("ChunksV5/plain/07/"));
        assert!(v5.ends_with(".chunk"));
    }

    #[test]
    fn rejects_manifest_path_traversal() {
        assert!(sanitize_manifest_rel_path("../../Windows/System32/cmd.exe").is_err());
        assert!(sanitize_manifest_rel_path("C:\\evil.dll").is_err());
        assert_eq!(
            sanitize_manifest_rel_path("Content\\Meshes/Chair.uasset").unwrap(),
            PathBuf::from("Content").join("Meshes").join("Chair.uasset")
        );
    }
}
