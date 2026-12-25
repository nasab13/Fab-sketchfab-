use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Sketchfab REST Data API v3 base URL (officially documented at sketchfab.com/developers).
pub const SKETCHFAB_API_BASE: &str = "https://api.sketchfab.com/v3";

/// Fab web & Epic Games Launcher integration host.
/// Note: Fab does not publish a public OpenAPI spec; `/i/` endpoints serve public listing
/// inspection, while `/p/egl/` and `/e/` accept the Epic Games Launcher OAuth bearer token.
/// Isolated here and overridable in `AppConfig` if Epic updates paths in future builds.
pub const FAB_HOST_DEFAULT: &str = "https://www.fab.com";

/// Epic Games OAuth2 token host used by Epic Games Launcher.
pub const EPIC_OAUTH_HOST_DEFAULT: &str =
    "https://account-public-service-prod03.ol.epicgames.com";

/// Public Epic Games Launcher OAuth client identifier and secret (identifies the launcher client,
/// same public pair used by Epic Games Launcher, Legendary, and GodotFab).
pub const EPIC_LAUNCHER_CLIENT_ID: &str = "34a02cf8f4414e29b15921876da36f9a";
pub const EPIC_LAUNCHER_CLIENT_SECRET: &str = "daafbccc737745039dffe53d94fc76cf";

/// Epic BuildPatchServices binary manifest magic (`0x44BEC00C`, little-endian).
pub const EPIC_MANIFEST_MAGIC: u32 = 0x44BE_C00C;

/// Epic BuildPatchServices binary chunk magic (`0xB1FE3AA2`, little-endian).
pub const EPIC_CHUNK_MAGIC: u32 = 0xB1FE_3AA2;

/// Companion format code on Fab where sellers frequently upload standalone `textures.zip` packs.
pub const FAB_ADDITIONAL_FILES_FORMAT: &str = "additional-files";

/// Unreal Engine format code on Fab.
pub const FAB_UNREAL_FORMAT: &str = "unreal-engine";

/// Refresh Epic access token when fewer than this many seconds remain before expiry.
pub const EPIC_TOKEN_REFRESH_MARGIN_SECS: i64 = 600;

/// Default User-Agent sent with HTTP requests.
pub const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) FabSketchfabDownloader/0.1.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiLanguage {
    Persian,
    English,
}

impl Default for UiLanguage {
    fn default() -> Self {
        Self::Persian
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiTheme {
    StudioCarbon,
    ObsidianContrast,
    SlatePro,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self::StudioCarbon
    }
}

impl UiTheme {
    pub fn label(self) -> &'static str {
        match self {
            UiTheme::StudioCarbon => "Studio Carbon",
            UiTheme::ObsidianContrast => "Obsidian Contrast",
            UiTheme::SlatePro => "Architectural Slate",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadPreset {
    AllFormats,
    BestQuality,
    GlbOnly,
}

impl Default for DownloadPreset {
    fn default() -> Self {
        Self::AllFormats
    }
}

impl DownloadPreset {
    pub fn label(self) -> &'static str {
        match self {
            DownloadPreset::AllFormats => "All Supported Formats",
            DownloadPreset::BestQuality => "Best Quality (Source + glTF/FBX)",
            DownloadPreset::GlbOnly => "Lightweight (GLB / USDZ)",
        }
    }
}

/// Persistent user configuration & endpoint overrides.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Sketchfab Personal API Token (from https://sketchfab.com/settings/password)
    /// or OAuth2 access token.
    pub sketchfab_api_token: String,
    /// Output root directory where models are downloaded.
    pub download_dir: PathBuf,
    /// Automatically extract downloaded `.zip` archives.
    pub auto_extract_archives: bool,
    /// Automatically download `additional-files` (separate texture packs) on Fab listings.
    pub include_fab_additional_files: bool,
    /// Automatically run 3D model & texture integrity check and relative-path fixer after download.
    pub auto_fix_textures: bool,
    /// Keep a `.bak` backup copy before rewriting model/material files during auto-fix.
    pub backup_before_fix: bool,
    /// Keep original `.zip` archive after extraction.
    pub keep_archives: bool,
    /// Optional standalone free/paid/downloadable detector (`src/entitlement.rs`).
    /// Kept disabled by default so the official API responses decide access directly.
    pub enable_entitlement_detector: bool,
    /// Preferred format selection preset when queuing instant downloads.
    pub download_preset: DownloadPreset,
    /// Number of parallel chunk download workers for Epic BuildPatchServices manifests.
    pub parallel_chunks: usize,
    /// Maximum HTTP retry attempts for resumable downloads.
    pub max_retries: usize,
    /// Preferred Unreal Engine version string (e.g. `"UE_5.5"`, empty = newest available).
    pub preferred_ue_version: String,
    /// UI display language.
    pub language: UiLanguage,
    /// Studio visual theme preset.
    pub theme: UiTheme,
    /// Overridable Sketchfab API base URL.
    pub sketchfab_api_base: String,
    /// Overridable Fab host URL.
    pub fab_host: String,
    /// Overridable Epic OAuth host URL.
    pub epic_oauth_host: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        let default_dl = default_download_dir();
        Self {
            sketchfab_api_token: String::new(),
            download_dir: default_dl,
            auto_extract_archives: true,
            include_fab_additional_files: true,
            auto_fix_textures: true,
            backup_before_fix: true,
            keep_archives: false,
            enable_entitlement_detector: false,
            download_preset: DownloadPreset::AllFormats,
            parallel_chunks: 4,
            max_retries: 4,
            preferred_ue_version: String::new(),
            language: UiLanguage::Persian,
            theme: UiTheme::StudioCarbon,
            sketchfab_api_base: SKETCHFAB_API_BASE.to_string(),
            fab_host: FAB_HOST_DEFAULT.to_string(),
            epic_oauth_host: EPIC_OAUTH_HOST_DEFAULT.to_string(),
        }
    }
}

impl AppConfig {
    /// Resolves config file path: uses portable `fab_sketchfab_config.json` next to executable
    /// if it already exists, otherwise `%APPDATA%\FabSketchfabDownloader\config.json`.
    pub fn config_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let portable = dir.join("fab_sketchfab_config.json");
                if portable.is_file() {
                    return portable;
                }
            }
        }
        app_data_dir().join("config.json")
    }

    /// Resolves Epic OAuth session file path.
    pub fn epic_auth_path() -> PathBuf {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let portable = dir.join("fab_epic_auth.json");
                if portable.is_file() {
                    return portable;
                }
            }
        }
        app_data_dir().join("epic_auth.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<Self>(&raw) {
                cfg.sanitize();
                return cfg;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::config_path();
        write_private_file(&path, &serde_json::to_vec_pretty(self)?)
            .with_context(|| format!("Failed to save config to {}", path.display()))
    }

    pub fn sanitize(&mut self) {
        self.sketchfab_api_token = self.sketchfab_api_token.trim().to_string();
        if self.parallel_chunks == 0 || self.parallel_chunks > 16 {
            self.parallel_chunks = 4;
        }
        if self.max_retries == 0 || self.max_retries > 10 {
            self.max_retries = 4;
        }
        if self.sketchfab_api_base.trim().is_empty() {
            self.sketchfab_api_base = SKETCHFAB_API_BASE.to_string();
        }
        self.sketchfab_api_base = self.sketchfab_api_base.trim_end_matches('/').to_string();
        if self.fab_host.trim().is_empty() {
            self.fab_host = FAB_HOST_DEFAULT.to_string();
        }
        self.fab_host = self.fab_host.trim_end_matches('/').to_string();
        if self.epic_oauth_host.trim().is_empty() {
            self.epic_oauth_host = EPIC_OAUTH_HOST_DEFAULT.to_string();
        }
        self.epic_oauth_host = self.epic_oauth_host.trim_end_matches('/').to_string();
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("com", "FabSketchfabTools", "FabSketchfabDownloader") {
        proj.config_dir().to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(".fab_sketchfab_downloader")
    }
}

pub fn default_download_dir() -> PathBuf {
    if let Some(user_dirs) = directories::UserDirs::new() {
        if let Some(dl) = user_dirs.download_dir() {
            return dl.join("3DModels");
        }
        return user_dirs.home_dir().join("Downloads").join("3DModels");
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("downloads")
}

/// Writes sensitive JSON (such as tokens/config) atomically and restricts permissions on Unix.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}
