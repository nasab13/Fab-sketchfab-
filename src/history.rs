use crate::endpoints::{app_data_dir, write_private_file};
use crate::integrity::IntegrityReport;
use crate::url_parser::Provider;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_HISTORY_ENTRIES: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadHistoryEntry {
    pub id: String,
    pub provider: Provider,
    pub title: String,
    pub source_url: String,
    pub output_dir: PathBuf,
    pub formats: Vec<String>,
    pub integrity_summary: String,
    pub missing_count: usize,
    pub fixed_count: usize,
    pub timestamp_unix: i64,
}

impl DownloadHistoryEntry {
    pub fn new(
        provider: Provider,
        title: String,
        source_url: String,
        output_dir: PathBuf,
        formats: Vec<String>,
        report: &IntegrityReport,
    ) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self {
            id: format!("{now}_{}", title.len()),
            provider,
            title,
            source_url,
            output_dir,
            formats,
            integrity_summary: report.summary_line(),
            missing_count: report.references_missing,
            fixed_count: report.references_fixed,
            timestamp_unix: now,
        }
    }

    pub fn formatted_age(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let diff = (now - self.timestamp_unix).max(0);
        if diff < 60 {
            "just now".to_string()
        } else if diff < 3600 {
            format!("{}m ago", diff / 60)
        } else if diff < 86_400 {
            format!("{}h ago", diff / 3600)
        } else {
            format!("{}d ago", diff / 86_400)
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadHistory {
    pub entries: Vec<DownloadHistoryEntry>,
}

impl DownloadHistory {
    pub fn file_path() -> PathBuf {
        app_data_dir().join("history.json")
    }

    pub fn load() -> Self {
        let path = Self::file_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(h) = serde_json::from_str::<Self>(&raw) {
                return h;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::file_path();
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = write_private_file(&path, &bytes);
        }
    }

    pub fn push(&mut self, entry: DownloadHistoryEntry) {
        self.entries.insert(0, entry);
        if self.entries.len() > MAX_HISTORY_ENTRIES {
            self.entries.truncate(MAX_HISTORY_ENTRIES);
        }
        self.save();
    }

    pub fn remove_at(&mut self, idx: usize) {
        if idx < self.entries.len() {
            self.entries.remove(idx);
            self.save();
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.save();
    }
}
