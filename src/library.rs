use crate::catalog::CatalogItem;
use crate::endpoints::{app_data_dir, write_private_file};
use crate::url_parser::Provider;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedAsset {
    pub provider: Provider,
    pub uid: String,
    pub title: String,
    pub author: String,
    pub page_url: String,
    pub thumbnail_url: Option<String>,
    pub tag: String,
    pub note: String,
    pub saved_at_unix: i64,
}

impl SavedAsset {
    pub fn from_catalog(item: &CatalogItem, tag: impl Into<String>) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self {
            provider: item.provider,
            uid: item.uid.clone(),
            title: item.title.clone(),
            author: item.author.clone(),
            page_url: item.page_url.clone(),
            thumbnail_url: item.thumbnail_url.clone(),
            tag: tag.into(),
            note: String::new(),
            saved_at_unix: now,
        }
    }

    pub fn key(&self) -> String {
        format!("{:?}:{}", self.provider, self.uid)
    }

    pub fn to_catalog_item(&self) -> CatalogItem {
        CatalogItem {
            provider: self.provider,
            uid: self.uid.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            page_url: self.page_url.clone(),
            thumbnail_url: self.thumbnail_url.clone(),
            face_count: 0,
            like_count: 0,
            view_count: 0,
            category: self.tag.clone(),
            formats_hint: Vec::new(),
            subtitle_tag: self.tag.clone(),
            is_owned_library: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedLibrary {
    pub items: Vec<SavedAsset>,
}

impl SavedLibrary {
    pub fn file_path() -> PathBuf {
        app_data_dir().join("library.json")
    }

    pub fn load() -> Self {
        let path = Self::file_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(lib) = serde_json::from_str::<Self>(&raw) {
                return lib;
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

    pub fn contains(&self, provider: Provider, uid: &str) -> bool {
        self.items
            .iter()
            .any(|i| i.provider == provider && i.uid.eq_ignore_ascii_case(uid))
    }

    pub fn toggle_catalog(&mut self, item: &CatalogItem, default_tag: &str) -> bool {
        if let Some(pos) = self
            .items
            .iter()
            .position(|i| i.provider == item.provider && i.uid.eq_ignore_ascii_case(&item.uid))
        {
            self.items.remove(pos);
            self.save();
            false
        } else {
            self.items.insert(0, SavedAsset::from_catalog(item, default_tag));
            self.save();
            true
        }
    }

    pub fn remove(&mut self, provider: Provider, uid: &str) {
        self.items
            .retain(|i| !(i.provider == provider && i.uid.eq_ignore_ascii_case(uid)));
        self.save();
    }

    pub fn update_tag(&mut self, provider: Provider, uid: &str, new_tag: String) {
        if let Some(item) = self
            .items
            .iter_mut()
            .find(|i| i.provider == provider && i.uid.eq_ignore_ascii_case(uid))
        {
            item.tag = new_tag;
            self.save();
        }
    }

    pub fn unique_tags(&self) -> Vec<String> {
        let mut tags: Vec<String> = self
            .items
            .iter()
            .map(|i| i.tag.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect();
        tags.sort();
        tags.dedup();
        tags
    }
}
