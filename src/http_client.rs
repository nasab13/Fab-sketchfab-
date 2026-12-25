use crate::endpoints::DEFAULT_USER_AGENT;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Detects HTML anti-bot / Cloudflare challenge responses so the caller can report them
    /// clearly instead of emitting confusing JSON parse failures.
    pub fn is_cloudflare_challenge(&self) -> bool {
        if self
            .header_value("cf-mitigated")
            .is_some_and(|v| v.eq_ignore_ascii_case("challenge"))
        {
            return true;
        }
        if matches!(self.status, 403 | 503) {
            let preview = self.body_preview(600).to_ascii_lowercase();
            if preview.contains("just a moment...")
                || preview.contains("cf-browser-verification")
                || preview.contains("challenge-platform")
                || preview.contains("attention required! | cloudflare")
            {
                return true;
            }
        }
        false
    }

    pub fn json(&self) -> Result<Value> {
        if self.is_cloudflare_challenge() {
            bail!(
                "Upstream returned a Cloudflare anti-bot challenge (HTTP {}). Open the page in your browser or retry later.",
                self.status
            );
        }
        serde_json::from_slice(&self.body).with_context(|| {
            let preview = String::from_utf8_lossy(&self.body);
            let clipped: String = preview.chars().take(240).collect();
            format!(
                "Failed to parse JSON response (HTTP {}): {}",
                self.status, clipped
            )
        })
    }

    pub fn body_preview(&self, max_chars: usize) -> String {
        String::from_utf8_lossy(&self.body)
            .chars()
            .take(max_chars)
            .collect()
    }

    pub fn cookie_value(&self, cookie_name: &str) -> Option<String> {
        let prefix = format!("{cookie_name}=");
        for (k, v) in &self.headers {
            if k.eq_ignore_ascii_case("set-cookie") {
                for part in v.split(';') {
                    let trimmed = part.trim();
                    if let Some(val) = trimmed.strip_prefix(&prefix) {
                        if !val.is_empty() {
                            return Some(val.to_string());
                        }
                    }
                }
            }
        }
        None
    }
}

#[derive(Clone)]
pub struct HttpClient {
    agent: ureq::Agent,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient {
    pub fn new() -> Self {
        #[cfg(target_os = "windows")]
        let agent = {
            let tls = native_tls::TlsConnector::new()
                .expect("Failed to initialize Windows native Schannel TLS");
            ureq::AgentBuilder::new()
                .tls_connector(std::sync::Arc::new(tls))
                .timeout_connect(Duration::from_secs(20))
                .timeout_read(Duration::from_secs(120))
                .timeout_write(Duration::from_secs(30))
                .user_agent(DEFAULT_USER_AGENT)
                .build()
        };

        #[cfg(not(target_os = "windows"))]
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(120))
            .timeout_write(Duration::from_secs(30))
            .user_agent(DEFAULT_USER_AGENT)
            .build();

        Self { agent }
    }

    /// Executes an HTTP request without panicking on 4xx/5xx, returning status, headers, and raw bytes.
    /// Automatically retries transient transport drops, 5xx errors, and HTTP 429 rate-limits.
    pub fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResponse> {
        let max_attempts = 3usize;
        for attempt in 0..max_attempts {
            let mut req = self.agent.request(method, url);
            for &(k, v) in headers {
                req = req.set(k, v);
            }

            let res = if let Some(payload) = body {
                req.send_bytes(payload)
            } else {
                req.call()
            };

            match res {
                Ok(resp) => return read_ureq_response(resp),
                Err(ureq::Error::Status(429, resp)) if attempt + 1 < max_attempts => {
                    let wait_secs = resp
                        .header("Retry-After")
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(2 * (attempt as u64 + 1))
                        .min(15);
                    thread::sleep(Duration::from_secs(wait_secs));
                    continue;
                }
                Err(ureq::Error::Status(500 | 502 | 503 | 504, _))
                    if attempt + 1 < max_attempts =>
                {
                    thread::sleep(Duration::from_millis(700 * (attempt as u64 + 1)));
                    continue;
                }
                Err(ureq::Error::Status(_, resp)) => return read_ureq_response(resp),
                Err(ureq::Error::Transport(tr)) => {
                    if attempt + 1 < max_attempts {
                        thread::sleep(Duration::from_millis(600 * (attempt as u64 + 1)));
                        continue;
                    }
                    return Err(anyhow!("Network error calling {}: {}", url, tr));
                }
            }
        }
        bail!("Exhausted HTTP retries for {}", url)
    }

    pub fn get_json(&self, url: &str, bearer_or_auth_header: Option<&str>) -> Result<HttpResponse> {
        let mut headers = vec![("Accept", "application/json")];
        if let Some(auth) = bearer_or_auth_header {
            headers.push(("Authorization", auth));
        }
        self.request("GET", url, &headers, None)
    }

    pub fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let resp = self.request("GET", url, &[], None)?;
        if !resp.is_success() {
            bail!(
                "HTTP {} downloading {}: {}",
                resp.status,
                url,
                resp.body_preview(180)
            );
        }
        Ok(resp.body)
    }

    pub fn get_bytes_limited(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>> {
        let resp = match self.agent.get(url).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, _)) => bail!("HTTP {code} fetching {url}"),
            Err(ureq::Error::Transport(e)) => bail!("Network error fetching {url}: {e}"),
        };
        let mut out = Vec::new();
        resp.into_reader()
            .take(max_bytes as u64)
            .read_to_end(&mut out)?;
        Ok(out)
    }

    /// Streams a file with automatic `.part` resume (`Range: bytes=...`), exponential backoff
    /// retries, and final Content-Length integrity check.
    pub fn download_to_file<F>(
        &self,
        url: &str,
        dest_path: &Path,
        expected_size_hint: u64,
        cancel_flag: &AtomicBool,
        on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(u64, u64),
    {
        self.download_to_file_resumable(url, dest_path, expected_size_hint, 4, cancel_flag, on_progress)
    }

    pub fn download_to_file_resumable<F>(
        &self,
        url: &str,
        dest_path: &Path,
        expected_size_hint: u64,
        max_retries: usize,
        cancel_flag: &AtomicBool,
        mut on_progress: F,
    ) -> Result<u64>
    where
        F: FnMut(u64, u64),
    {
        if cancel_flag.load(Ordering::Relaxed) {
            bail!("Download cancelled");
        }
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let part_path = dest_path.with_extension(format!(
            "{}.part",
            dest_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("dl")
        ));

        let attempts = max_retries.clamp(1, 10);
        let mut last_err = anyhow!("Download failed");

        for attempt in 0..attempts {
            if cancel_flag.load(Ordering::Relaxed) {
                let _ = fs::remove_file(&part_path);
                bail!("Download cancelled by user");
            }

            let existing_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
            let mut req = self.agent.get(url);
            if existing_len > 0 {
                req = req.set("Range", &format!("bytes={existing_len}-"));
            }

            let resp = match req.call() {
                Ok(r) => r,
                Err(ureq::Error::Status(416, _)) => {
                    // Range not satisfiable: discard stale .part and restart from 0
                    let _ = fs::remove_file(&part_path);
                    continue;
                }
                Err(ureq::Error::Status(429, r)) if attempt + 1 < attempts => {
                    let wait = r
                        .header("Retry-After")
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(2 * (attempt as u64 + 1))
                        .min(20);
                    sleep_cancellable(Duration::from_secs(wait), cancel_flag);
                    continue;
                }
                Err(ureq::Error::Status(500 | 502 | 503 | 504, r))
                    if attempt + 1 < attempts =>
                {
                    let _ = r;
                    sleep_cancellable(Duration::from_secs(1 << attempt.min(3)), cancel_flag);
                    continue;
                }
                Err(ureq::Error::Status(code, r)) => {
                    let parsed = read_ureq_response(r)?;
                    bail!(
                        "HTTP {} while downloading file: {}",
                        code,
                        parsed.body_preview(200)
                    );
                }
                Err(ureq::Error::Transport(tr)) => {
                    last_err = anyhow!("Network transport failure downloading {}: {}", url, tr);
                    if attempt + 1 < attempts {
                        sleep_cancellable(Duration::from_secs(1 << attempt.min(3)), cancel_flag);
                        continue;
                    }
                    break;
                }
            };

            let status = resp.status();
            let resumed = status == 206 && existing_len > 0;
            let start_offset = if resumed { existing_len } else { 0 };

            let content_len = resp
                .header("Content-Length")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let total_expected = if resumed {
                parse_content_range_total(resp.header("Content-Range"))
                    .unwrap_or_else(|| {
                        if content_len > 0 {
                            start_offset + content_len
                        } else {
                            expected_size_hint
                        }
                    })
            } else if content_len > 0 {
                content_len
            } else {
                expected_size_hint
            };

            let file = if resumed {
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&part_path)
                    .with_context(|| format!("Cannot append temporary file {}", part_path.display()))?
            } else {
                File::create(&part_path)
                    .with_context(|| format!("Cannot create temporary file {}", part_path.display()))?
            };

            let mut writer = BufWriter::with_capacity(256 * 1024, file);
            let mut reader = resp.into_reader();
            let mut buf = vec![0u8; 128 * 1024];
            let mut downloaded = start_offset;
            let mut read_error = None;

            loop {
                if cancel_flag.load(Ordering::Relaxed) {
                    drop(writer);
                    let _ = fs::remove_file(&part_path);
                    bail!("Download cancelled by user");
                }
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        writer
                            .write_all(&buf[..n])
                            .context("Disk write error during download")?;
                        downloaded += n as u64;
                        on_progress(downloaded, total_expected);
                    }
                    Err(e) => {
                        read_error = Some(e);
                        break;
                    }
                }
            }

            writer.flush()?;
            drop(writer);

            if let Some(err) = read_error {
                last_err = anyhow!("Socket read interrupted at {downloaded} bytes: {err}");
                if attempt + 1 < attempts {
                    sleep_cancellable(Duration::from_secs(1 << attempt.min(3)), cancel_flag);
                    continue;
                }
                break;
            }

            // Integrity size check: refuse silently accepting truncated downloads
            if total_expected > 0 && downloaded < total_expected {
                last_err = anyhow!(
                    "Incomplete download: received {downloaded} of {total_expected} bytes"
                );
                if attempt + 1 < attempts {
                    sleep_cancellable(Duration::from_secs(1 << attempt.min(3)), cancel_flag);
                    continue;
                }
                break;
            }

            if dest_path.exists() {
                let _ = fs::remove_file(dest_path);
            }
            fs::rename(&part_path, dest_path).with_context(|| {
                format!(
                    "Failed to move {} to {}",
                    part_path.display(),
                    dest_path.display()
                )
            })?;

            return Ok(downloaded);
        }

        Err(last_err)
    }
}

fn parse_content_range_total(header: Option<&str>) -> Option<u64> {
    let val = header?;
    let slash = val.rfind('/')?;
    let total = val[slash + 1..].trim();
    if total == "*" {
        None
    } else {
        total.parse::<u64>().ok()
    }
}

fn sleep_cancellable(dur: Duration, cancel: &AtomicBool) {
    let mut waited = Duration::ZERO;
    let step = Duration::from_millis(100);
    while waited < dur && !cancel.load(Ordering::Relaxed) {
        thread::sleep(step.min(dur - waited));
        waited += step;
    }
}

fn read_ureq_response(resp: ureq::Response) -> Result<HttpResponse> {
    let status = resp.status();
    let mut headers = Vec::new();
    for name in resp.headers_names() {
        for val in resp.all(&name) {
            headers.push((name.clone(), val.to_string()));
        }
    }
    let mut body = Vec::new();
    resp.into_reader()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut body)
        .context("Failed reading HTTP response body")?;
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_range_headers() {
        assert_eq!(parse_content_range_total(Some("bytes 100-199/5000")), Some(5000));
        assert_eq!(parse_content_range_total(Some("bytes 100-199/*")), None);
        assert_eq!(parse_content_range_total(None), None);
    }

    #[test]
    fn detects_cloudflare_challenge_pages() {
        let ch = HttpResponse {
            status: 403,
            headers: vec![("cf-mitigated".into(), "challenge".into())],
            body: b"<html><title>Just a moment...</title></html>".to_vec(),
        };
        assert!(ch.is_cloudflare_challenge());
        let ok = HttpResponse {
            status: 200,
            headers: vec![],
            body: br#"{"results":[]}"#.to_vec(),
        };
        assert!(!ok.is_cloudflare_challenge());
    }
}
