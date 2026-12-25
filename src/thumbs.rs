use crate::endpoints::app_data_dir;
use crate::http_client::HttpClient;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use image::imageops::FilterType;
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

const MAX_THUMB_BYTES: usize = 4 * 1024 * 1024;
const MAX_THUMB_WIDTH: u32 = 384;

pub struct ThumbCache {
    textures: HashMap<String, TextureHandle>,
    inflight: HashSet<String>,
    failed: HashSet<String>,
    rx: mpsc::Receiver<(String, Option<ColorImage>)>,
    tx: mpsc::Sender<(String, Option<ColorImage>)>,
    queue: Arc<Mutex<Vec<String>>>,
    workers_started: bool,
    cache_dir: PathBuf,
}

impl Default for ThumbCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ThumbCache {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let cache_dir = app_data_dir().join("thumb_cache");
        let _ = fs::create_dir_all(&cache_dir);
        Self {
            textures: HashMap::new(),
            inflight: HashSet::new(),
            failed: HashSet::new(),
            rx,
            tx,
            queue: Arc::new(Mutex::new(Vec::new())),
            workers_started: false,
            cache_dir,
        }
    }

    fn ensure_workers(&mut self, ctx: &egui::Context) {
        if self.workers_started {
            return;
        }
        self.workers_started = true;
        for _ in 0..3 {
            let queue = Arc::clone(&self.queue);
            let tx = self.tx.clone();
            let cache_dir = self.cache_dir.clone();
            let ctx_clone = ctx.clone();
            thread::spawn(move || {
                let http = HttpClient::new();
                loop {
                    let next_url = {
                        let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
                        guard.pop()
                    };
                    let Some(url) = next_url else {
                        thread::sleep(std::time::Duration::from_millis(60));
                        continue;
                    };
                    let img = load_or_fetch_image(&http, &cache_dir, &url);
                    let _ = tx.send((url, img));
                    ctx_clone.request_repaint();
                }
            });
        }
    }

    /// Uploads any newly decoded thumbnails into egui textures. Call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((url, opt_img)) = self.rx.try_recv() {
            self.inflight.remove(&url);
            if let Some(color_img) = opt_img {
                let handle =
                    ctx.load_texture(format!("thumb:{url}"), color_img, TextureOptions::LINEAR);
                self.textures.insert(url, handle);
            } else {
                self.failed.insert(url);
            }
        }
    }

    pub fn get_or_request(&mut self, ctx: &egui::Context, url: &str) -> Option<&TextureHandle> {
        if url.is_empty() {
            return None;
        }
        if self.textures.contains_key(url) {
            return self.textures.get(url);
        }
        if self.inflight.contains(url) || self.failed.contains(url) {
            return None;
        }
        self.ensure_workers(ctx);
        self.inflight.insert(url.to_string());
        if let Ok(mut guard) = self.queue.lock() {
            if guard.len() > 80 {
                guard.drain(0..20);
            }
            guard.push(url.to_string());
        }
        None
    }
}

fn cache_path(cache_dir: &PathBuf, url: &str) -> PathBuf {
    let mut hasher = Sha1::new();
    hasher.update(url.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(40);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    cache_dir.join(format!("{hex}.img"))
}

fn load_or_fetch_image(http: &HttpClient, cache_dir: &PathBuf, url: &str) -> Option<ColorImage> {
    let path = cache_path(cache_dir, url);
    let bytes = if let Ok(disk) = fs::read(&path) {
        disk
    } else {
        let fetched = http.get_bytes_limited(url, MAX_THUMB_BYTES).ok()?;
        if fetched.len() < 64 {
            return None;
        }
        let _ = fs::write(&path, &fetched);
        fetched
    };

    let decoded = image::load_from_memory(&bytes).ok()?;
    let resized = if decoded.width() > MAX_THUMB_WIDTH {
        decoded.resize(MAX_THUMB_WIDTH, 280, FilterType::Triangle)
    } else {
        decoded
    };
    let rgba = resized.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}
