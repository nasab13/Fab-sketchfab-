use crate::endpoints::DEFAULT_USER_AGENT;
use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;
use std::fs::{self, File};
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

    pub fn json(&self) -> Result<Value> {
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
    /// Automatically retries once on HTTP 429 rate-limit.
    pub fn request(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<HttpResponse> {
        for attempt in 0..2 {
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
                Err(ureq::Error::Status(429, resp)) if attempt == 0 => {
                    let wait_secs = resp
                        .header("Retry-After")
                        .and_then(|s| s.parse::<u64>().ok())
                        .unwrap_or(2)
                        .min(15);
                    thread::sleep(Duration::from_secs(wait_secs));
                    continue;
                }
                Err(ureq::Error::Status(_, resp)) => return read_ureq_response(resp),
                Err(ureq::Error::Transport(tr)) => {
                    if attempt == 0 {
                        thread::sleep(Duration::from_millis(600));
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

    /// Streams a potentially multi-gigabyte file directly to disk via a `.part` temporary file,
    /// invoking `on_progress(downloaded_bytes, total_bytes_if_known)` and honoring `cancel_flag`.
    pub fn download_to_file<F>(
        &self,
        url: &str,
        dest_path: &Path,
        expected_size_hint: u64,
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

        let resp = match self.agent.get(url).call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let parsed = read_ureq_response(r)?;
                bail!(
                    "HTTP {} while downloading file: {}",
                    code,
                    parsed.body_preview(200)
                );
            }
            Err(ureq::Error::Transport(tr)) => {
                bail!("Network transport failure downloading {}: {}", url, tr);
            }
        };

        let content_len = resp
            .header("Content-Length")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(expected_size_hint);

        let part_path = dest_path.with_extension(format!(
            "{}.part",
            dest_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("dl")
        ));

        let file = File::create(&part_path)
            .with_context(|| format!("Cannot create temporary file {}", part_path.display()))?;
        let mut writer = BufWriter::with_capacity(256 * 1024, file);
        let mut reader = resp.into_reader();
        let mut buf = vec![0u8; 128 * 1024];
        let mut downloaded: u64 = 0;

        loop {
            if cancel_flag.load(Ordering::Relaxed) {
                drop(writer);
                let _ = fs::remove_file(&part_path);
                bail!("Download cancelled by user");
            }
            let n = reader
                .read(&mut buf)
                .context("Socket read error during file stream")?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buf[..n])
                .context("Disk write error during download")?;
            downloaded += n as u64;
            on_progress(downloaded, content_len);
        }

        writer.flush()?;
        drop(writer);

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

        Ok(downloaded)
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
