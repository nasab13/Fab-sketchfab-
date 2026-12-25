use crate::catalog::{
    fetch_fab_cloud_library, fetch_sketchfab_me_likes, fetch_sketchfab_me_models, search_fab,
    search_sketchfab, CatalogItem, SearchProviderFilter, SearchQuery, SearchSort,
};
use crate::endpoints::{
    AppConfig, DownloadPreset, UiLanguage, UiTheme, EPIC_OAUTH_HOST_DEFAULT, FAB_HOST_DEFAULT,
    SKETCHFAB_API_BASE,
};
use crate::entitlement::{AccessKind, PreDownloadVerdict};
use crate::epic_auth::{epic_login_url, login_with_authorization_code, EpicSession};
use crate::fab::{download_fab_formats, inspect_listing, FabListingInfo};
use crate::history::{DownloadHistory, DownloadHistoryEntry};
use crate::http_client::HttpClient;
use crate::integrity::{extract_and_verify_model_package_with_backup, IntegrityReport};
use crate::library::SavedLibrary;
use crate::persian::{configure_unicode_fonts, shape_persian_visual, wrap_and_shape_persian};
use crate::sketchfab::{
    download_option_to_disk_resumable, inspect_model, request_download_options,
    verify_sketchfab_token, SketchfabAccountInfo, SketchfabDownloadOption, SketchfabModelInfo,
};
use crate::theme::{
    self, accent_button, badge, bold_text, card, card_tinted, cta_button, danger_button,
    draw_icon, paint_icon, secondary_button, status_dot, Icon, Palette,
};
use crate::thumbs::ThumbCache;
use crate::url_parser::{parse_model_url, sanitize_windows_folder_name, Provider};
use anyhow::Result;
use eframe::egui::{self, Color32, Margin, RichText, Rounding, Stroke, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Search,
    Library,
    Download,
    Queue,
    History,
    Verifier,
    Accounts,
    Settings,
    Logs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LibraryTab {
    Saved,
    FabCloud,
    SketchfabModels,
    SketchfabLikes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
struct LogEntry {
    level: LogLevel,
    timestamp: String,
    text: String,
}

#[derive(Debug, Clone)]
struct Toast {
    level: LogLevel,
    message: String,
    expires_at: Instant,
}

#[derive(Debug, Clone)]
enum InspectedAsset {
    Sketchfab {
        info: SketchfabModelInfo,
        options: Vec<SketchfabDownloadOption>,
        selected: Vec<bool>,
        thumbnail_url: Option<String>,
    },
    Fab {
        listing: FabListingInfo,
        selected: Vec<bool>,
        thumbnail_url: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum JobStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
struct QueueJob {
    id: u64,
    provider: Provider,
    title: String,
    url: String,
    chosen_formats: Option<Vec<String>>,
    status: JobStatus,
    progress: f32,
    stage: String,
    bytes_done: u64,
    bytes_total: u64,
    speed_bps: f64,
    last_sample: Option<(Instant, u64)>,
    output_dir: Option<PathBuf>,
    report: Option<IntegrityReport>,
    error: Option<String>,
}

#[derive(Debug)]
enum WorkerEvent {
    SearchResult {
        append: bool,
        items: Vec<CatalogItem>,
        next_sf: Option<String>,
        next_fab: Option<String>,
        warnings: Vec<String>,
    },
    LibraryCloudResult {
        tab: LibraryTab,
        append: bool,
        result: Result<(Vec<CatalogItem>, Option<String>), String>,
    },
    Inspected {
        source_url: String,
        result: Result<InspectedAsset, String>,
    },
    SketchfabVerified(Result<SketchfabAccountInfo, String>),
    EpicLoggedIn(Result<EpicSession, String>),
    EpicVerified(Result<EpicSession, String>),
    LocalVerifyFinished(Result<(PathBuf, IntegrityReport), String>),
    JobProgress {
        job_id: u64,
        fraction: f32,
        stage: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    JobFinished {
        job_id: u64,
        result: Result<(Provider, String, String, PathBuf, Vec<String>, IntegrityReport), String>,
    },
}

pub struct DownloaderApp {
    config: AppConfig,
    epic_session: EpicSession,
    history: DownloadHistory,
    saved: SavedLibrary,
    thumbs: ThumbCache,
    persian_font_ready: bool,

    page: Page,
    library_tab: LibraryTab,

    // Search / Discover state
    search_query: SearchQuery,
    search_results: Vec<CatalogItem>,
    search_loading: bool,
    search_warnings: Vec<String>,
    has_searched_once: bool,

    // Cloud Library cache
    fab_lib_items: Vec<CatalogItem>,
    fab_lib_cursor: Option<String>,
    sf_models_items: Vec<CatalogItem>,
    sf_models_cursor: Option<String>,
    sf_likes_items: Vec<CatalogItem>,
    sf_likes_cursor: Option<String>,
    cloud_loading: bool,
    cloud_error: Option<String>,
    saved_filter: String,
    saved_tag_filter: String,

    // Direct URL & Batch state
    url_input: String,
    batch_mode: bool,
    batch_input: String,
    inspected: Option<InspectedAsset>,
    inspected_url: Option<String>,
    inspect_loading: bool,

    // Download Queue
    next_job_id: u64,
    queue: Vec<QueueJob>,
    active_job_id: Option<u64>,
    active_cancel: Arc<AtomicBool>,

    // Accounts state
    epic_code_input: String,
    show_sf_token: bool,
    sf_account: Option<SketchfabAccountInfo>,
    sf_verify_msg: Option<(bool, String)>,
    epic_verify_msg: Option<(bool, String)>,
    auth_busy: bool,

    // Standalone Texture Fixer
    verify_folder_input: String,
    verify_extract_zips: bool,
    verify_keep_zips: bool,
    verify_fix_paths: bool,
    verify_backup: bool,
    verify_busy: bool,
    verify_report: Option<(PathBuf, IntegrityReport)>,

    // History & Logs
    history_filter: String,
    log_filter: Option<LogLevel>,
    logs: Vec<LogEntry>,

    toast: Option<Toast>,
    error_banner: Option<String>,
    rx: mpsc::Receiver<WorkerEvent>,
    tx: mpsc::Sender<WorkerEvent>,
}

impl DownloaderApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut config = AppConfig::load();
        let persian_font_ready = configure_unicode_fonts(&cc.egui_ctx);
        if !persian_font_ready {
            config.language = UiLanguage::English;
        }
        let pal = Palette::from_theme(config.theme);
        theme::apply_theme(&cc.egui_ctx, &pal, persian_font_ready);

        let epic_session = EpicSession::load();
        let history = DownloadHistory::load();
        let saved = SavedLibrary::load();
        let verify_folder_input = config.download_dir.to_string_lossy().into_owned();
        let verify_backup = config.backup_before_fix;
        let (tx, rx) = mpsc::channel();

        let mut app = Self {
            config,
            epic_session,
            history,
            saved,
            thumbs: ThumbCache::new(),
            persian_font_ready,
            page: Page::Search,
            library_tab: LibraryTab::Saved,
            search_query: SearchQuery::default(),
            search_results: Vec::new(),
            search_loading: false,
            search_warnings: Vec::new(),
            has_searched_once: false,
            fab_lib_items: Vec::new(),
            fab_lib_cursor: None,
            sf_models_items: Vec::new(),
            sf_models_cursor: None,
            sf_likes_items: Vec::new(),
            sf_likes_cursor: None,
            cloud_loading: false,
            cloud_error: None,
            saved_filter: String::new(),
            saved_tag_filter: String::new(),
            url_input: String::new(),
            batch_mode: false,
            batch_input: String::new(),
            inspected: None,
            inspected_url: None,
            inspect_loading: false,
            next_job_id: 1,
            queue: Vec::new(),
            active_job_id: None,
            active_cancel: Arc::new(AtomicBool::new(false)),
            epic_code_input: String::new(),
            show_sf_token: false,
            sf_account: None,
            sf_verify_msg: None,
            epic_verify_msg: None,
            auth_busy: false,
            verify_folder_input,
            verify_extract_zips: true,
            verify_keep_zips: true,
            verify_fix_paths: true,
            verify_backup,
            verify_busy: false,
            verify_report: None,
            history_filter: String::new(),
            log_filter: None,
            logs: Vec::new(),
            toast: None,
            error_banner: None,
            rx,
            tx,
        };
        app.push_log(LogLevel::Info, "AssetVault 3D Studio v0.3.0 ready.");
        app
    }

    fn pal(&self) -> Palette {
        Palette::from_theme(self.config.theme)
    }

    fn is_fa(&self) -> bool {
        self.config.language == UiLanguage::Persian && self.persian_font_ready
    }

    fn tr(&self, fa: &str, en: &str) -> String {
        if self.is_fa() {
            shape_persian_visual(fa)
        } else {
            en.to_string()
        }
    }

    fn tr_wrapped(&self, ui: &mut egui::Ui, fa: &str, en: &str, max_chars_fa: usize, color: Color32, size: f32) {
        if self.is_fa() {
            for line in wrap_and_shape_persian(fa, max_chars_fa) {
                ui.label(RichText::new(line).size(size).color(color));
            }
        } else {
            ui.label(RichText::new(en).size(size).color(color));
        }
    }

    fn set_theme(&mut self, ctx: &egui::Context, theme: UiTheme) {
        self.config.theme = theme;
        let _ = self.config.save();
        let pal = self.pal();
        theme::apply_theme(ctx, &pal, self.persian_font_ready);
    }

    fn show_toast(&mut self, level: LogLevel, msg: impl Into<String>) {
        self.toast = Some(Toast {
            level,
            message: msg.into(),
            expires_at: Instant::now() + std::time::Duration::from_secs(4),
        });
    }

    fn push_log(&mut self, level: LogLevel, msg: impl Into<String>) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() % 86_400)
            .unwrap_or(0);
        self.logs.push(LogEntry {
            level,
            timestamp: format!("{:02}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60),
            text: msg.into(),
        });
        if self.logs.len() > 500 {
            self.logs.drain(0..100);
        }
    }

    fn read_clipboard(&mut self) -> Option<String> {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(txt) if !txt.trim().is_empty() => Some(txt.trim().to_string()),
            Ok(_) => {
                let m = self.tr("کلیپ‌بورد خالی است.", "Clipboard is empty.");
                self.show_toast(LogLevel::Warning, m);
                None
            }
            Err(e) => {
                self.push_log(LogLevel::Warning, format!("Clipboard read error: {e}"));
                let m = self.tr("خواندن کلیپ‌بورد ناموفق بود؛ از Ctrl+V استفاده کنید.", "Clipboard unavailable; use Ctrl+V.");
                self.show_toast(LogLevel::Warning, m);
                None
            }
        }
    }

    fn write_clipboard(&mut self, text: &str, fa_ok: &str, en_ok: &str) {
        if arboard::Clipboard::new()
            .and_then(|mut c| c.set_text(text.to_owned()))
            .is_ok()
        {
            let m = self.tr(fa_ok, en_ok);
            self.show_toast(LogLevel::Success, m);
        } else {
            let m = self.tr("کپی انجام نشد.", "Copy failed.");
            self.show_toast(LogLevel::Warning, m);
        }
    }

    fn enqueue_url(
        &mut self,
        ctx: &egui::Context,
        raw_url: &str,
        title_hint: Option<String>,
        chosen_formats: Option<Vec<String>>,
    ) {
        let target = match parse_model_url(raw_url) {
            Ok(t) => t,
            Err(e) => {
                self.error_banner = Some(e.to_string());
                return;
            }
        };
        let title = title_hint
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{} {}", target.provider.label(), &target.uid[..target.uid.len().min(8)]));
        let id = self.next_job_id;
        self.next_job_id += 1;
        self.queue.insert(
            0,
            QueueJob {
                id,
                provider: target.provider,
                title: title.clone(),
                url: target.canonical_url,
                chosen_formats,
                status: JobStatus::Queued,
                progress: 0.0,
                stage: "Waiting in queue...".to_string(),
                bytes_done: 0,
                bytes_total: 0,
                speed_bps: 0.0,
                last_sample: None,
                output_dir: None,
                report: None,
                error: None,
            },
        );
        self.push_log(LogLevel::Info, format!("Queued #{id}: {title}"));
        let m = self.tr("به صف دانلود اضافه شد.", "Added to download queue.");
        self.show_toast(LogLevel::Info, m);
        self.pump_queue(ctx);
    }

    fn pump_queue(&mut self, ctx: &egui::Context) {
        if self.active_job_id.is_some() {
            return;
        }
        // Pick oldest queued job (search from tail since we insert at 0)
        let Some(idx) = self.queue.iter().rposition(|j| j.status == JobStatus::Queued) else {
            return;
        };
        let job_id = self.queue[idx].id;
        let url = self.queue[idx].url.clone();
        let chosen_formats = self.queue[idx].chosen_formats.clone();
        self.queue[idx].status = JobStatus::Running;
        self.queue[idx].stage = "Resolving metadata & formats...".to_string();
        self.queue[idx].progress = 0.03;
        self.queue[idx].error = None;
        self.active_job_id = Some(job_id);
        self.active_cancel = Arc::new(AtomicBool::new(false));

        let cancel = Arc::clone(&self.active_cancel);
        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let send_prog = |frac: f32, stage: &str, done: u64, total: u64| {
                let _ = tx.send(WorkerEvent::JobProgress {
                    job_id,
                    fraction: frac,
                    stage: stage.to_string(),
                    bytes_done: done,
                    bytes_total: total,
                });
                ctx_c.request_repaint();
            };

            let res = (|| -> Result<(Provider, String, String, PathBuf, Vec<String>, IntegrityReport)> {
                let target = parse_model_url(&url)?;
                match target.provider {
                    Provider::Sketchfab => {
                        let info = inspect_model(&http, &cfg, &target.uid)?;
                        if let PreDownloadVerdict::BlockEarly(reason) = info
                            .access
                            .evaluate_pre_download(cfg.enable_entitlement_detector, &info.name)
                        {
                            anyhow::bail!("{reason}");
                        }
                        let options = request_download_options(&http, &cfg, &target.uid)?;
                        let chosen: Vec<&SketchfabDownloadOption> = if let Some(ref want) = chosen_formats {
                            options
                                .iter()
                                .filter(|o| want.iter().any(|w| w.eq_ignore_ascii_case(&o.format_code)))
                                .collect()
                        } else {
                            filter_sketchfab_preset(&options, cfg.download_preset)
                        };
                        if chosen.is_empty() {
                            anyhow::bail!("No matching Sketchfab formats available.");
                        }
                        let slug = sanitize_windows_folder_name(&info.name, &info.uid);
                        let model_root = cfg.download_dir.join("Sketchfab").join(&slug);
                        std::fs::create_dir_all(&model_root)?;

                        let codes: Vec<String> = chosen.iter().map(|o| o.format_code.clone()).collect();
                        let total = chosen.len() as f32;
                        for (i, opt) in chosen.iter().enumerate() {
                            let base = (i as f32 / total) * 0.88;
                            let span = 0.88 / total;
                            let fmt_code = opt.format_code.clone();
                            download_option_to_disk_resumable(
                                &http,
                                opt,
                                &model_root,
                                &slug,
                                cfg.max_retries,
                                &cancel,
                                |done, tot| {
                                    let f = if tot > 0 { (done as f32 / tot as f32).clamp(0.0, 1.0) } else { 0.5 };
                                    send_prog(
                                        base + span * f,
                                        &format!("[{fmt_code}] {:.1} / {:.1} MB", done as f64 / 1_048_576.0, tot as f64 / 1_048_576.0),
                                        done,
                                        tot,
                                    );
                                },
                            )?;
                        }
                        send_prog(0.92, "Extracting & verifying textures/buffers...", 0, 0);
                        let report = extract_and_verify_model_package_with_backup(
                            &model_root,
                            cfg.auto_extract_archives,
                            cfg.keep_archives,
                            cfg.auto_fix_textures,
                            cfg.backup_before_fix,
                        )?;
                        Ok((Provider::Sketchfab, info.name, target.canonical_url, model_root, codes, report))
                    }
                    Provider::Fab => {
                        let listing = inspect_listing(&http, &cfg, Some(&mut sess), &target.uid)?;
                        let codes: Vec<String> = if let Some(ref want) = chosen_formats {
                            listing
                                .formats
                                .iter()
                                .map(|f| f.code.clone())
                                .filter(|c| want.iter().any(|w| w.eq_ignore_ascii_case(c)))
                                .collect()
                        } else {
                            listing.formats.iter().map(|f| f.code.clone()).collect()
                        };
                        if codes.is_empty() {
                            anyhow::bail!("No downloadable formats listed for this Fab asset.");
                        }
                        let slug = sanitize_windows_folder_name(&listing.title, &listing.uid);
                        let model_root = cfg.download_dir.join("Fab").join(&slug);
                        std::fs::create_dir_all(&model_root)?;

                        download_fab_formats(
                            &http,
                            &cfg,
                            &mut sess,
                            &listing,
                            &codes,
                            &model_root,
                            &cancel,
                            |frac, msg| send_prog(frac * 0.88, msg, 0, 0),
                        )?;
                        send_prog(0.92, "Extracting & verifying textures/buffers...", 0, 0);
                        let report = extract_and_verify_model_package_with_backup(
                            &model_root,
                            cfg.auto_extract_archives,
                            cfg.keep_archives,
                            cfg.auto_fix_textures,
                            cfg.backup_before_fix,
                        )?;
                        Ok((Provider::Fab, listing.title, target.canonical_url, model_root, codes, report))
                    }
                }
            })()
            .map_err(|e| format!("{e:#}"));

            let _ = tx.send(WorkerEvent::JobFinished { job_id, result: res });
            ctx_c.request_repaint();
        });
    }

    fn start_search(&mut self, ctx: &egui::Context, append: bool) {
        if self.search_loading {
            return;
        }
        if !append {
            self.search_query.sketchfab_cursor = None;
            self.search_query.fab_cursor = None;
            self.search_results.clear();
            self.search_warnings.clear();
        }
        self.search_loading = true;
        self.has_searched_once = true;
        let query = self.search_query.clone();
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let mut items = Vec::new();
            let mut warnings = Vec::new();
            let mut next_sf = None;
            let mut next_fab = None;

            if matches!(query.provider, SearchProviderFilter::Both | SearchProviderFilter::Sketchfab)
                && (!append || query.sketchfab_cursor.is_some())
            {
                match search_sketchfab(&http, &cfg, &query) {
                    Ok(page) => {
                        items.extend(page.items);
                        next_sf = page.next_cursor;
                    }
                    Err(e) => warnings.push(format!("Sketchfab: {e:#}")),
                }
            }
            if matches!(query.provider, SearchProviderFilter::Both | SearchProviderFilter::Fab)
                && (!append || query.fab_cursor.is_some())
            {
                match search_fab(&http, &cfg, &query) {
                    Ok(page) => {
                        items.extend(page.items);
                        next_fab = page.next_cursor;
                    }
                    Err(e) => warnings.push(format!("Fab: {e:#}")),
                }
            }

            let _ = tx.send(WorkerEvent::SearchResult {
                append,
                items,
                next_sf,
                next_fab,
                warnings,
            });
            ctx_c.request_repaint();
        });
    }

    fn start_load_cloud_library(&mut self, ctx: &egui::Context, tab: LibraryTab, append: bool) {
        if self.cloud_loading {
            return;
        }
        self.cloud_loading = true;
        self.cloud_error = None;
        let cursor = match tab {
            LibraryTab::FabCloud if append => self.fab_lib_cursor.clone(),
            LibraryTab::SketchfabModels if append => self.sf_models_cursor.clone(),
            LibraryTab::SketchfabLikes if append => self.sf_likes_cursor.clone(),
            _ => None,
        };
        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let res = match tab {
                LibraryTab::FabCloud => fetch_fab_cloud_library(&http, &cfg, &mut sess, cursor.as_deref()),
                LibraryTab::SketchfabModels => fetch_sketchfab_me_models(&http, &cfg, cursor.as_deref()),
                LibraryTab::SketchfabLikes => fetch_sketchfab_me_likes(&http, &cfg, cursor.as_deref()),
                LibraryTab::Saved => unreachable!(),
            }
            .map(|p| (p.items, p.next_cursor))
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::LibraryCloudResult {
                tab,
                append,
                result: res,
            });
            ctx_c.request_repaint();
        });
    }

    fn start_inspect(&mut self, ctx: &egui::Context, raw_url: String, thumb_hint: Option<String>) {
        let target = match parse_model_url(raw_url.trim()) {
            Ok(t) => t,
            Err(e) => {
                self.error_banner = Some(e.to_string());
                return;
            }
        };
        self.url_input = target.canonical_url.clone();
        self.page = Page::Download;
        self.batch_mode = false;
        self.inspect_loading = true;
        self.error_banner = None;
        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let source_url = target.canonical_url.clone();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let res = (|| -> Result<InspectedAsset> {
                match target.provider {
                    Provider::Sketchfab => {
                        let info = inspect_model(&http, &cfg, &target.uid)?;
                        let options = if !cfg.sketchfab_api_token.trim().is_empty() {
                            request_download_options(&http, &cfg, &target.uid).unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        let selected = vec![true; options.len()];
                        Ok(InspectedAsset::Sketchfab {
                            info,
                            options,
                            selected,
                            thumbnail_url: thumb_hint,
                        })
                    }
                    Provider::Fab => {
                        let listing = inspect_listing(&http, &cfg, Some(&mut sess), &target.uid)?;
                        let selected = vec![true; listing.formats.len()];
                        Ok(InspectedAsset::Fab {
                            listing,
                            selected,
                            thumbnail_url: thumb_hint,
                        })
                    }
                }
            })()
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::Inspected {
                source_url,
                result: res,
            });
            ctx_c.request_repaint();
        });
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        self.thumbs.poll(ctx);
        if let Some(ref t) = self.toast {
            if Instant::now() >= t.expires_at {
                self.toast = None;
            }
        }

        let mut need_pump = false;
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::SearchResult {
                    append,
                    items,
                    next_sf,
                    next_fab,
                    warnings,
                } => {
                    self.search_loading = false;
                    self.search_query.sketchfab_cursor = next_sf;
                    self.search_query.fab_cursor = next_fab;
                    self.search_warnings = warnings.clone();
                    for w in &warnings {
                        self.push_log(LogLevel::Warning, format!("Search notice: {w}"));
                    }
                    if append {
                        self.search_results.extend(items);
                    } else {
                        self.search_results = items;
                    }
                    self.push_log(
                        LogLevel::Info,
                        format!("Search loaded {} model(s).", self.search_results.len()),
                    );
                }
                WorkerEvent::LibraryCloudResult { tab, append, result } => {
                    self.cloud_loading = false;
                    match result {
                        Ok((items, next)) => {
                            match tab {
                                LibraryTab::FabCloud => {
                                    if append { self.fab_lib_items.extend(items); } else { self.fab_lib_items = items; }
                                    self.fab_lib_cursor = next;
                                }
                                LibraryTab::SketchfabModels => {
                                    if append { self.sf_models_items.extend(items); } else { self.sf_models_items = items; }
                                    self.sf_models_cursor = next;
                                }
                                LibraryTab::SketchfabLikes => {
                                    if append { self.sf_likes_items.extend(items); } else { self.sf_likes_items = items; }
                                    self.sf_likes_cursor = next;
                                }
                                LibraryTab::Saved => {}
                            }
                        }
                        Err(err) => {
                            self.cloud_error = Some(err.clone());
                            self.push_log(LogLevel::Error, format!("Library error: {err}"));
                        }
                    }
                }
                WorkerEvent::Inspected { source_url, result } => {
                    self.inspect_loading = false;
                    match result {
                        Ok(asset) => {
                            self.inspected_url = Some(source_url);
                            self.inspected = Some(asset);
                        }
                        Err(err) => {
                            self.error_banner = Some(err.clone());
                            self.push_log(LogLevel::Error, format!("Inspect failed: {err}"));
                        }
                    }
                }
                WorkerEvent::SketchfabVerified(res) => {
                    self.auth_busy = false;
                    match res {
                        Ok(acc) => {
                            let msg = format!("{} (@{}, {})", acc.display_name, acc.username, acc.account_type);
                            self.sf_verify_msg = Some((true, msg.clone()));
                            self.sf_account = Some(acc);
                            self.push_log(LogLevel::Success, format!("Sketchfab token verified: {msg}"));
                        }
                        Err(err) => {
                            self.sf_verify_msg = Some((false, err.clone()));
                            self.sf_account = None;
                            self.push_log(LogLevel::Error, err);
                        }
                    }
                }
                WorkerEvent::EpicLoggedIn(res) | WorkerEvent::EpicVerified(res) => {
                    self.auth_busy = false;
                    match res {
                        Ok(sess) => {
                            let msg = format!("{} ({})", sess.display_name, sess.account_id);
                            self.epic_verify_msg = Some((true, msg.clone()));
                            self.epic_session = sess;
                            self.epic_code_input.clear();
                            self.push_log(LogLevel::Success, format!("Epic session verified: {msg}"));
                        }
                        Err(err) => {
                            self.epic_verify_msg = Some((false, err.clone()));
                            self.push_log(LogLevel::Error, err);
                        }
                    }
                }
                WorkerEvent::LocalVerifyFinished(res) => {
                    self.verify_busy = false;
                    match res {
                        Ok((dir, report)) => {
                            self.push_log(LogLevel::Success, format!("Verified {}: {}", dir.display(), report.summary_line()));
                            self.verify_report = Some((dir, report));
                        }
                        Err(err) => {
                            self.error_banner = Some(err.clone());
                            self.push_log(LogLevel::Error, format!("Verify failed: {err}"));
                        }
                    }
                }
                WorkerEvent::JobProgress { job_id, fraction, stage, bytes_done, bytes_total } => {
                    if let Some(job) = self.queue.iter_mut().find(|j| j.id == job_id) {
                        job.progress = fraction.clamp(0.0, 1.0);
                        job.stage = stage;
                        if bytes_done > 0 {
                            let now = Instant::now();
                            if let Some((pt, pb)) = job.last_sample {
                                let dt = now.duration_since(pt).as_secs_f64();
                                if dt >= 0.25 && bytes_done >= pb {
                                    let inst = (bytes_done - pb) as f64 / dt;
                                    job.speed_bps = if job.speed_bps > 0.0 { job.speed_bps * 0.65 + inst * 0.35 } else { inst };
                                    job.last_sample = Some((now, bytes_done));
                                }
                            } else {
                                job.last_sample = Some((now, bytes_done));
                            }
                            job.bytes_done = bytes_done;
                            job.bytes_total = bytes_total;
                        }
                    }
                }
                WorkerEvent::JobFinished { job_id, result } => {
                    if self.active_job_id == Some(job_id) {
                        self.active_job_id = None;
                        need_pump = true;
                    }
                    if let Some(job) = self.queue.iter_mut().find(|j| j.id == job_id) {
                        match result {
                            Ok((prov, title, src_url, out_dir, fmts, report)) => {
                                job.status = JobStatus::Completed;
                                job.progress = 1.0;
                                job.title = title.clone();
                                job.stage = report.summary_line();
                                job.output_dir = Some(out_dir.clone());
                                job.report = Some(report.clone());
                                self.push_log(LogLevel::Success, format!("Done '{title}' -> {} ({})", out_dir.display(), report.summary_line()));
                                for miss in &report.missing_items {
                                    self.push_log(LogLevel::Warning, format!("  ! {miss}"));
                                }
                                self.history.push(DownloadHistoryEntry::new(prov, title, src_url, out_dir, fmts, &report));
                                self.epic_session = EpicSession::load();
                            }
                            Err(err) => {
                                let cancelled = err.to_ascii_lowercase().contains("cancel");
                                job.status = if cancelled { JobStatus::Cancelled } else { JobStatus::Failed };
                                job.stage = if cancelled { "Cancelled".to_string() } else { "Failed".to_string() };
                                job.error = Some(err.clone());
                                self.push_log(if cancelled { LogLevel::Warning } else { LogLevel::Error }, format!("Job #{job_id}: {err}"));
                            }
                        }
                    }
                }
            }
        }
        if need_pump {
            self.pump_queue(ctx);
        }
    }
}

fn filter_sketchfab_preset(opts: &[SketchfabDownloadOption], preset: DownloadPreset) -> Vec<&SketchfabDownloadOption> {
    match preset {
        DownloadPreset::AllFormats => opts.iter().collect(),
        DownloadPreset::BestQuality => {
            let best: Vec<_> = opts
                .iter()
                .filter(|o| matches!(o.format_code.as_str(), "source" | "gltf"))
                .collect();
            if best.is_empty() { opts.iter().collect() } else { best }
        }
        DownloadPreset::GlbOnly => {
            let light: Vec<_> = opts
                .iter()
                .filter(|o| matches!(o.format_code.as_str(), "glb" | "usdz"))
                .collect();
            if light.is_empty() { opts.iter().collect() } else { light }
        }
    }
}

impl eframe::App for DownloaderApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_events(ctx);
        let p = self.pal();

        // Sidebar
        egui::SidePanel::left("studio_sidebar")
            .exact_width(226.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(p.bg_sidebar)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(12.0, 14.0)),
            )
            .show(ctx, |ui| self.render_sidebar(ui, ctx, &p));

        // Slim studio status bar
        egui::TopBottomPanel::bottom("studio_status")
            .exact_height(32.0)
            .frame(
                egui::Frame::none()
                    .fill(p.bg_sidebar)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .inner_margin(Margin::symmetric(16.0, 5.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(aid) = self.active_job_id {
                        if let Some(job) = self.queue.iter().find(|j| j.id == aid) {
                            ui.spinner();
                            ui.label(RichText::new(format!("{} — {}", job.title, job.stage)).size(11.5).color(p.text_primary));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if job.speed_bps > 0.0 {
                                    ui.label(RichText::new(format!("{:.2} MB/s", job.speed_bps / 1_048_576.0)).size(11.0).color(p.accent).strong());
                                }
                                ui.add(egui::ProgressBar::new(job.progress).desired_width(140.0).desired_height(10.0));
                            });
                            return;
                        }
                    }
                    status_dot(ui, p.success, 8.0);
                    ui.label(RichText::new(self.tr("آماده", "Idle — Ready")).size(11.5).color(p.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(concat!("v", env!("CARGO_PKG_VERSION"))).size(11.0).color(p.text_muted));
                    });
                });
            });

        // Main Workspace Canvas
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(p.bg_canvas)
                    .inner_margin(Margin::symmetric(24.0, 20.0)),
            )
            .show(ctx, |ui| {
                if let Some(toast) = self.toast.clone() {
                    let (fg, bg, border, ic) = match toast.level {
                        LogLevel::Success => (p.success, p.success_bg, p.success_border, Icon::Check),
                        LogLevel::Warning => (p.warning, p.warning_bg, p.warning_border, Icon::Warning),
                        LogLevel::Error => (p.danger, p.danger_bg, p.danger_border, Icon::Close),
                        LogLevel::Info => (p.accent, p.accent_soft, p.accent, Icon::Compass),
                    };
                    card_tinted(ui, bg, border, 9.0, |ui| {
                        ui.horizontal(|ui| {
                            draw_icon(ui, ic, 15.0, fg);
                            ui.label(RichText::new(&toast.message).size(12.2).color(p.text_primary));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("X").clicked() { self.toast = None; }
                            });
                        });
                    });
                    ui.add_space(10.0);
                }

                if let Some(err) = self.error_banner.clone() {
                    card_tinted(ui, p.danger_bg, p.danger_border, 11.0, |ui| {
                        ui.horizontal(|ui| {
                            draw_icon(ui, Icon::Warning, 16.0, p.danger);
                            ui.label(RichText::new(&err).size(12.2).color(p.text_primary));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("X").clicked() { self.error_banner = None; }
                            });
                        });
                    });
                    ui.add_space(10.0);
                }

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Search => self.render_search_page(ui, ctx, &p),
                        Page::Library => self.render_library_page(ui, ctx, &p),
                        Page::Download => self.render_download_page(ui, ctx, &p),
                        Page::Queue => self.render_queue_page(ui, ctx, &p),
                        Page::History => self.render_history_page(ui, ctx, &p),
                        Page::Verifier => self.render_verifier_page(ui, ctx, &p),
                        Page::Accounts => self.render_accounts_page(ui, ctx, &p),
                        Page::Settings => self.render_settings_page(ui, ctx, &p),
                        Page::Logs => self.render_logs_page(ui, &p),
                    });
            });
    }
}

impl DownloaderApp {
    fn render_sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        // Minimal studio brand lockup
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), egui::Sense::hover());
            ui.painter().rect_filled(rect, Rounding::same(7.0), p.cta_bg);
            paint_icon(ui.painter(), rect.shrink(5.0), Icon::Cube, p.cta_fg);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(bold_text("AssetVault", 15.0, p.text_primary, self.persian_font_ready));
                ui.label(RichText::new("3D STUDIO").size(9.5).color(p.text_muted).strong());
            });
        });

        ui.add_space(14.0);
        let active_queue_cnt = self
            .queue
            .iter()
            .filter(|j| matches!(j.status, JobStatus::Queued | JobStatus::Running))
            .count();

        let groups: &[(&str, &str, &[(Page, Icon, &str, &str, Option<usize>)])] = &[
            (
                "کشف و مرور",
                "DISCOVER",
                &[
                    (Page::Search, Icon::Compass, "جستجوی مدل", "Search", None),
                    (Page::Library, Icon::Bookmark, "کتابخانه من", "Library", Some(self.saved.items.len())),
                ],
            ),
            (
                "دانلودها",
                "DOWNLOADS",
                &[
                    (Page::Download, Icon::Download, "دانلود لینک", "Direct URL", None),
                    (Page::Queue, Icon::Queue, "صف دانلود", "Queue", if active_queue_cnt > 0 { Some(active_queue_cnt) } else { None }),
                    (Page::History, Icon::History, "تاریخچه", "History", if self.history.entries.is_empty() { None } else { Some(self.history.entries.len()) }),
                ],
            ),
            (
                "ابزارها",
                "TOOLS",
                &[(Page::Verifier, Icon::Wrench, "تعمیر تکسچر", "Texture Fixer", None)],
            ),
            (
                "سیستم",
                "SYSTEM",
                &[
                    (Page::Accounts, Icon::User, "اکانت‌ها", "Accounts", None),
                    (Page::Settings, Icon::Settings, "تنظیمات", "Settings", None),
                    (Page::Logs, Icon::Terminal, "گزارش و لاگ", "Logs", None),
                ],
            ),
        ];

        for (grp_fa, grp_en, items) in groups {
            ui.label(RichText::new(self.tr(grp_fa, grp_en)).size(9.5).color(p.text_muted).strong());
            ui.add_space(2.0);
            for &(pg, icon, fa, en, badge_num) in *items {
                let active = self.page == pg;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), egui::Sense::click());
                let fill = if active { p.bg_elevated } else if resp.hovered() { p.bg_hover } else { Color32::TRANSPARENT };
                let stroke = if active { Stroke::new(1.0_f32, p.border_strong) } else { Stroke::NONE };
                ui.painter().rect(rect, Rounding::same(6.0), fill, stroke);
                if active {
                    let bar = egui::Rect::from_min_size(egui::pos2(rect.left() + 2.0, rect.top() + 7.0), Vec2::new(2.5, rect.height() - 14.0));
                    ui.painter().rect_filled(bar, Rounding::same(1.5), p.cta_bg);
                }
                let ic_rect = egui::Rect::from_center_size(egui::pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(15.0));
                paint_icon(ui.painter(), ic_rect, icon, if active { p.text_primary } else { p.text_muted });
                ui.painter().text(
                    egui::pos2(rect.left() + 34.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    self.tr(fa, en),
                    egui::FontId::proportional(12.6),
                    if active { p.text_primary } else { p.text_secondary },
                );
                if let Some(n) = badge_num {
                    let pr = egui::Rect::from_center_size(egui::pos2(rect.right() - 18.0, rect.center().y), Vec2::new(22.0, 16.0));
                    ui.painter().rect_filled(pr, Rounding::same(4.0), if pg == Page::Queue { p.accent_soft } else { p.bg_card });
                    ui.painter().text(
                        pr.center(),
                        egui::Align2::CENTER_CENTER,
                        n.to_string(),
                        egui::FontId::proportional(10.0),
                        if pg == Page::Queue { p.accent } else { p.text_muted },
                    );
                }
                if resp.clicked() {
                    self.page = pg;
                }
            }
            ui.add_space(10.0);
        }

        // Compact anchored footer
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            // Language switch
            if self.persian_font_ready {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 6.0) * 0.5;
                    let fa_on = self.config.language == UiLanguage::Persian;
                    if ui
                        .add(
                            egui::Button::new(RichText::new(shape_persian_visual("فارسی")).size(11.5).color(if fa_on { p.cta_fg } else { p.text_secondary }))
                                .fill(if fa_on { p.cta_bg } else { p.bg_elevated })
                                .rounding(Rounding::same(5.0))
                                .min_size(Vec2::new(w, 26.0)),
                        )
                        .clicked()
                    {
                        self.config.language = UiLanguage::Persian;
                        let _ = self.config.save();
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("EN").size(11.5).color(if !fa_on { p.cta_fg } else { p.text_secondary }))
                                .fill(if !fa_on { p.cta_bg } else { p.bg_elevated })
                                .rounding(Rounding::same(5.0))
                                .min_size(Vec2::new(w, 26.0)),
                        )
                        .clicked()
                    {
                        self.config.language = UiLanguage::English;
                        let _ = self.config.save();
                    }
                });
                ui.add_space(8.0);
            }

            // Theme swatch dots
            ui.horizontal(|ui| {
                ui.label(RichText::new(self.tr("تم", "THEME")).size(9.5).color(p.text_muted).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (th, sw) in [
                        (UiTheme::SlatePro, Color32::from_rgb(45, 212, 191)),
                        (UiTheme::ObsidianContrast, Color32::from_rgb(163, 230, 53)),
                        (UiTheme::StudioCarbon, Color32::from_rgb(244, 244, 245)),
                    ] {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::click());
                        ui.painter().circle_filled(r.center(), 5.5, sw);
                        if self.config.theme == th {
                            ui.painter().circle_stroke(r.center(), 7.5, Stroke::new(1.0_f32, p.text_primary));
                        }
                        if resp.clicked() {
                            self.set_theme(ctx, th);
                        }
                    }
                });
            });
            ui.add_space(6.0);

            // Compact inline connection status strip
            let sf_ok = !self.config.sketchfab_api_token.trim().is_empty();
            let fab_ok = self.epic_session.is_logged_in();
            ui.horizontal(|ui| {
                status_dot(ui, if sf_ok { p.success } else { p.text_muted }, 7.0);
                ui.label(RichText::new("SF").size(10.5).color(if sf_ok { p.text_primary } else { p.text_muted }));
                ui.add_space(8.0);
                status_dot(ui, if fab_ok { p.success } else { p.text_muted }, 7.0);
                ui.label(RichText::new("Fab").size(10.5).color(if fab_ok { p.text_primary } else { p.text_muted }));
            });
            ui.separator();
        });
    }

    fn page_header(&self, ui: &mut egui::Ui, p: &Palette, fa: &str, en: &str, sub_fa: &str, sub_en: &str) {
        ui.label(bold_text(self.tr(fa, en), 21.0, p.text_primary, self.persian_font_ready));
        ui.add_space(2.0);
        ui.label(RichText::new(self.tr(sub_fa, sub_en)).size(12.2).color(p.text_muted));
        ui.add_space(14.0);
    }

    // ─── PAGE 1: IN-APP SEARCH / DISCOVER ──────────────────────────────────
    fn render_search_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(
            ui,
            p,
            "جستجوی مدل‌های سه‌بعدی",
            "Discover & Search",
            "مستقیماً داخل برنامه روی Sketchfab و Fab جستجو کنید، ذخیره کنید یا به صف دانلود بفرستید.",
            "Search Sketchfab and Fab directly inside the app — bookmark, inspect, or queue downloads without leaving.",
        );

        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 122.0).max(200.0);
                let resp = ui.add_sized(
                    [w, 36.0],
                    egui::TextEdit::singleline(&mut self.search_query.text)
                        .margin(Margin::symmetric(12.0, 8.0))
                        .hint_text("Search 3D models (e.g. sci-fi helmet, tree, chair, character)..."),
                );
                if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.start_search(ctx, false);
                }
                let s_lbl = self.tr("جستجو", "Search");
                if cta_button(ui, p, &s_lbl, !self.search_loading, Vec2::new(112.0, 36.0), self.persian_font_ready).clicked() {
                    self.start_search(ctx, false);
                }
            });

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                for (pf, lbl) in [
                    (SearchProviderFilter::Both, "All Sites"),
                    (SearchProviderFilter::Sketchfab, "Sketchfab"),
                    (SearchProviderFilter::Fab, "Fab"),
                ] {
                    let sel = self.search_query.provider == pf;
                    if ui
                        .add(
                            egui::Button::new(RichText::new(lbl).size(11.5).color(if sel { p.cta_fg } else { p.text_secondary }))
                                .fill(if sel { p.cta_bg } else { p.bg_input })
                                .stroke(Stroke::new(1.0_f32, if sel { p.cta_bg } else { p.border }))
                                .rounding(Rounding::same(5.0)),
                        )
                        .clicked()
                    {
                        self.search_query.provider = pf;
                    }
                }

                ui.separator();
                egui::ComboBox::from_id_salt("search_sort")
                    .selected_text(self.search_query.sort.label())
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for s in [SearchSort::Popular, SearchSort::MostViewed, SearchSort::Newest, SearchSort::Relevance] {
                            ui.selectable_value(&mut self.search_query.sort, s, s.label());
                        }
                    });

                egui::ComboBox::from_id_salt("search_fmt")
                    .selected_text(if self.search_query.format_filter.is_empty() { "Any Format" } else { self.search_query.format_filter.as_str() })
                    .width(105.0)
                    .show_ui(ui, |ui| {
                        for (val, lbl) in [("", "Any Format"), ("gltf", "glTF"), ("fbx", "FBX"), ("obj", "OBJ"), ("blend", "Blender")] {
                            ui.selectable_value(&mut self.search_query.format_filter, val.to_string(), lbl);
                        }
                    });

                ui.checkbox(&mut self.search_query.only_animated, "Animated");
                ui.checkbox(&mut self.search_query.only_rigged, "Rigged");
                ui.checkbox(&mut self.search_query.only_staffpicked, "Staff Pick");
            });
        });

        for w in &self.search_warnings {
            ui.add_space(8.0);
            card_tinted(ui, p.warning_bg, p.warning_border, 9.0, |ui| {
                ui.horizontal(|ui| {
                    draw_icon(ui, Icon::Warning, 14.0, p.warning);
                    ui.label(RichText::new(w).size(11.8).color(p.text_primary));
                });
            });
        }

        ui.add_space(14.0);
        if self.search_loading && self.search_results.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.spinner();
                ui.add_space(8.0);
                ui.label(RichText::new(self.tr("در حال دریافت مدل‌ها...", "Searching catalog...")).color(p.text_muted));
            });
            return;
        }

        if self.search_results.is_empty() {
            card(ui, p, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    draw_icon(ui, Icon::Compass, 28.0, p.text_muted);
                    ui.add_space(8.0);
                    ui.label(bold_text(
                        if self.has_searched_once {
                            self.tr("نتیجه‌ای پیدا نشد", "No models matched your search")
                        } else {
                            self.tr("عبارتی جستجو کنید تا مدل‌ها نمایش داده شوند", "Browse Sketchfab & Fab inside AssetVault")
                        },
                        15.0,
                        p.text_primary,
                        self.persian_font_ready,
                    ));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        for preset in ["sci-fi", "medieval", "tree", "car", "character"] {
                            if secondary_button(ui, p, preset, true, Vec2::new(72.0, 26.0)).clicked() {
                                self.search_query.text = preset.to_string();
                                self.start_search(ctx, false);
                            }
                        }
                    });
                    ui.add_space(26.0);
                });
            });
            return;
        }

        let items = self.search_results.clone();
        self.render_catalog_grid(ui, ctx, p, &items);

        let has_more = self.search_query.sketchfab_cursor.is_some() || self.search_query.fab_cursor.is_some();
        if has_more {
            ui.add_space(12.0);
            ui.vertical_centered(|ui| {
                let lbl = if self.search_loading { "Loading..." } else { "Load More Results" };
                if secondary_button(ui, p, lbl, !self.search_loading, Vec2::new(180.0, 34.0)).clicked() {
                    self.start_search(ctx, true);
                }
            });
        }
    }

    fn render_catalog_grid(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette, items: &[CatalogItem]) {
        let cols = if ui.available_width() >= 900.0 { 3 } else { 2 };
        let gap = 12.0;
        let card_w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).max(200.0);

        let mut inspect_req: Option<(String, Option<String>)> = None;
        let mut queue_req: Option<CatalogItem> = None;
        let mut toggle_save: Option<CatalogItem> = None;

        for chunk in items.chunks(cols) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for item in chunk {
                    let is_saved = self.saved.contains(item.provider, &item.uid);
                    ui.allocate_ui(Vec2::new(card_w, 248.0), |ui| {
                        egui::Frame::none()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0_f32, p.border))
                            .rounding(Rounding::same(8.0))
                            .show(ui, |ui| {
                                ui.set_width(card_w);
                                // 16:9 Thumbnail Area
                                let thumb_h = (card_w * 0.52).clamp(112.0, 148.0);
                                let (thumb_rect, _) = ui.allocate_exact_size(Vec2::new(card_w, thumb_h), egui::Sense::hover());
                                ui.painter().rect_filled(thumb_rect, Rounding { nw: 8.0, ne: 8.0, sw: 0.0, se: 0.0 }, p.bg_input);

                                if let Some(ref turl) = item.thumbnail_url {
                                    if let Some(tex) = self.thumbs.get_or_request(ctx, turl) {
                                        ui.painter().image(
                                            tex.id(),
                                            thumb_rect,
                                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                            Color32::WHITE,
                                        );
                                    } else {
                                        let ir = egui::Rect::from_center_size(thumb_rect.center(), Vec2::splat(24.0));
                                        paint_icon(ui.painter(), ir, Icon::Cube, p.text_muted);
                                    }
                                } else {
                                    let ir = egui::Rect::from_center_size(thumb_rect.center(), Vec2::splat(24.0));
                                    paint_icon(ui.painter(), ir, Icon::Cube, p.text_muted);
                                }

                                // Provider badge overlay (top-left)
                                let (pf_txt, pf_fg, pf_bg) = match item.provider {
                                    Provider::Sketchfab => ("SF", p.sketchfab, p.sketchfab_bg),
                                    Provider::Fab => ("FAB", p.fab, p.fab_bg),
                                };
                                let b_rect = egui::Rect::from_min_size(egui::pos2(thumb_rect.left() + 8.0, thumb_rect.top() + 8.0), Vec2::new(34.0, 18.0));
                                ui.painter().rect_filled(b_rect, Rounding::same(4.0), pf_bg);
                                ui.painter().rect_stroke(b_rect, Rounding::same(4.0), Stroke::new(1.0_f32, pf_fg));
                                ui.painter().text(b_rect.center(), egui::Align2::CENTER_CENTER, pf_txt, egui::FontId::proportional(9.5), pf_fg);

                                // Bookmark toggle overlay (top-right)
                                let bm_rect = egui::Rect::from_min_size(egui::pos2(thumb_rect.right() - 32.0, thumb_rect.top() + 8.0), Vec2::splat(24.0));
                                let bm_resp = ui.interact(bm_rect, ui.id().with(("bm", &item.uid)), egui::Sense::click());
                                ui.painter().rect_filled(bm_rect, Rounding::same(5.0), Color32::from_rgba_unmultiplied(15, 15, 18, 210));
                                paint_icon(
                                    ui.painter(),
                                    bm_rect.shrink(4.5),
                                    if is_saved { Icon::BookmarkFilled } else { Icon::Bookmark },
                                    if is_saved { p.accent } else { p.text_secondary },
                                );
                                if bm_resp.clicked() {
                                    toggle_save = Some(item.clone());
                                }

                                // Card Body
                                egui::Frame::none()
                                    .inner_margin(Margin::symmetric(10.0, 8.0))
                                    .show(ui, |ui| {
                                        ui.set_width(card_w - 20.0);
                                        let short_title = truncate_chars(&item.title, 28);
                                        ui.label(bold_text(short_title, 12.8, p.text_primary, self.persian_font_ready));
                                        ui.label(RichText::new(truncate_chars(&item.author, 26)).size(11.0).color(p.text_muted));
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if item.face_count > 0 {
                                                ui.label(RichText::new(format!("{}k faces", (item.face_count / 1000).max(1))).size(10.2).color(p.text_secondary));
                                            }
                                            if item.like_count > 0 {
                                                ui.label(RichText::new(format!("• {} likes", item.like_count)).size(10.2).color(p.text_muted));
                                            }
                                            if item.is_owned_library {
                                                badge(ui, "OWNED", p.success, p.success_bg, p.success_border);
                                            }
                                        });
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            let half = (card_w - 28.0) * 0.5;
                                            if secondary_button(ui, p, "Inspect", true, Vec2::new(half, 26.0)).clicked() {
                                                inspect_req = Some((item.page_url.clone(), item.thumbnail_url.clone()));
                                            }
                                            if cta_button(ui, p, "+ Queue", true, Vec2::new(half, 26.0), self.persian_font_ready).clicked() {
                                                queue_req = Some(item.clone());
                                            }
                                        });
                                    });
                            });
                    });
                }
            });
            ui.add_space(gap);
        }

        if let Some(it) = toggle_save {
            let added = self.saved.toggle_catalog(&it, "Favorites");
            let msg = if added {
                self.tr("در کتابخانه ذخیره شد.", "Saved to Library.")
            } else {
                self.tr("از کتابخانه حذف شد.", "Removed from Library.")
            };
            self.show_toast(LogLevel::Info, msg);
        }
        if let Some((url, thumb)) = inspect_req {
            self.start_inspect(ctx, url, thumb);
        }
        if let Some(it) = queue_req {
            self.enqueue_url(ctx, &it.page_url, Some(it.title), None);
        }
    }

    // ─── PAGE 2: LIBRARY (SAVED + CLOUD ACCOUNTS) ──────────────────────────
    fn render_library_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(
            ui,
            p,
            "کتابخانه و ذخیره‌شده‌ها",
            "Library & Collections",
            "مدل‌های بوکمارک‌شده محلی + کتابخانه واقعی اکانت Fab و Sketchfab شما.",
            "Your local bookmarked collections alongside your live Fab & Sketchfab cloud libraries.",
        );

        ui.horizontal(|ui| {
            for (tab, label) in [
                (LibraryTab::Saved, format!("Saved ({})", self.saved.items.len())),
                (LibraryTab::FabCloud, "Fab Cloud Library".to_string()),
                (LibraryTab::SketchfabModels, "Sketchfab My Models".to_string()),
                (LibraryTab::SketchfabLikes, "Sketchfab Likes".to_string()),
            ] {
                let active = self.library_tab == tab;
                if ui
                    .add(
                        egui::Button::new(RichText::new(label).size(12.2).color(if active { p.cta_fg } else { p.text_secondary }))
                            .fill(if active { p.cta_bg } else { p.bg_elevated })
                            .stroke(Stroke::new(1.0_f32, if active { p.cta_bg } else { p.border }))
                            .rounding(Rounding::same(6.0))
                            .min_size(Vec2::new(120.0, 32.0)),
                    )
                    .clicked()
                {
                    self.library_tab = tab;
                    self.cloud_error = None;
                    if tab != LibraryTab::Saved {
                        let empty = match tab {
                            LibraryTab::FabCloud => self.fab_lib_items.is_empty(),
                            LibraryTab::SketchfabModels => self.sf_models_items.is_empty(),
                            LibraryTab::SketchfabLikes => self.sf_likes_items.is_empty(),
                            LibraryTab::Saved => false,
                        };
                        if empty {
                            self.start_load_cloud_library(ctx, tab, false);
                        }
                    }
                }
            }
        });
        ui.add_space(12.0);

        match self.library_tab {
            LibraryTab::Saved => {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 180.0).max(160.0);
                    ui.add_sized([w, 32.0], egui::TextEdit::singleline(&mut self.saved_filter).margin(Margin::symmetric(10.0, 6.0)).hint_text("Filter saved models..."));
                    let tags = self.saved.unique_tags();
                    egui::ComboBox::from_id_salt("saved_tag")
                        .selected_text(if self.saved_tag_filter.is_empty() { "All Tags" } else { self.saved_tag_filter.as_str() })
                        .width(140.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.saved_tag_filter, String::new(), "All Tags");
                            for t in tags {
                                ui.selectable_value(&mut self.saved_tag_filter, t.clone(), t);
                            }
                        });
                });
                ui.add_space(12.0);

                let needle = self.saved_filter.trim().to_ascii_lowercase();
                let filtered: Vec<CatalogItem> = self
                    .saved
                    .items
                    .iter()
                    .filter(|i| {
                        (self.saved_tag_filter.is_empty() || i.tag == self.saved_tag_filter)
                            && (needle.is_empty() || i.title.to_ascii_lowercase().contains(&needle) || i.author.to_ascii_lowercase().contains(&needle))
                    })
                    .map(|i| i.to_catalog_item())
                    .collect();

                if filtered.is_empty() {
                    card(ui, p, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(28.0);
                            draw_icon(ui, Icon::Bookmark, 28.0, p.text_muted);
                            ui.add_space(8.0);
                            ui.label(bold_text(self.tr("هنوز مدلی ذخیره نکرده‌اید", "No saved models yet"), 15.0, p.text_primary, self.persian_font_ready));
                            ui.label(RichText::new(self.tr("از صفحه جستجو روی آیکون بوکمارک کلیک کنید تا مدل‌ها اینجا ذخیره شوند.", "Click the bookmark icon on any Search result to save it here.")).size(12.0).color(p.text_muted));
                            ui.add_space(24.0);
                        });
                    });
                } else {
                    self.render_catalog_grid(ui, ctx, p, &filtered);
                }
            }
            cloud_tab => {
                ui.horizontal(|ui| {
                    if secondary_button(ui, p, "Refresh Library", !self.cloud_loading, Vec2::new(130.0, 30.0)).clicked() {
                        self.start_load_cloud_library(ctx, cloud_tab, false);
                    }
                    if self.cloud_loading {
                        ui.spinner();
                        ui.label(RichText::new("Loading from account...").size(12.0).color(p.text_muted));
                    }
                });
                ui.add_space(10.0);

                if let Some(ref err) = self.cloud_error {
                    card_tinted(ui, p.danger_bg, p.danger_border, 10.0, |ui| {
                        ui.label(RichText::new(err).size(12.2).color(p.text_primary));
                    });
                    ui.add_space(10.0);
                }

                let (items, has_more) = match cloud_tab {
                    LibraryTab::FabCloud => (self.fab_lib_items.clone(), self.fab_lib_cursor.is_some()),
                    LibraryTab::SketchfabModels => (self.sf_models_items.clone(), self.sf_models_cursor.is_some()),
                    LibraryTab::SketchfabLikes => (self.sf_likes_items.clone(), self.sf_likes_cursor.is_some()),
                    LibraryTab::Saved => (Vec::new(), false),
                };
                if items.is_empty() && !self.cloud_loading {
                    card(ui, p, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(24.0);
                            ui.label(RichText::new("No items loaded. Make sure the matching account is connected in Accounts.").color(p.text_muted));
                            ui.add_space(8.0);
                            if secondary_button(ui, p, "Go to Accounts", true, Vec2::new(130.0, 30.0)).clicked() {
                                self.page = Page::Accounts;
                            }
                            ui.add_space(24.0);
                        });
                    });
                } else {
                    self.render_catalog_grid(ui, ctx, p, &items);
                    if has_more {
                        ui.vertical_centered(|ui| {
                            if secondary_button(ui, p, "Load More", !self.cloud_loading, Vec2::new(140.0, 32.0)).clicked() {
                                self.start_load_cloud_library(ctx, cloud_tab, true);
                            }
                        });
                    }
                }
            }
        }
    }

    // ─── PAGE 3: DIRECT URL / BATCH / FORMAT INSPECTOR ─────────────────────
    fn render_download_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(
            ui,
            p,
            "دانلود مستقیم و گروهی",
            "Direct URL & Inspector",
            "تک‌لینک یا چند لینک به‌صورت همزمان وارد کنید، فرمت‌ها را انتخاب کنید و با Resume کامل دانلود کنید.",
            "Paste a single link or a batch list — choose formats or download with resumable HTTP Range retries.",
        );

        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                for (bm, lbl) in [(false, "Single Link"), (true, "Batch URLs")] {
                    let sel = self.batch_mode == bm;
                    if ui
                        .add(
                            egui::Button::new(RichText::new(lbl).size(12.0).color(if sel { p.cta_fg } else { p.text_secondary }))
                                .fill(if sel { p.cta_bg } else { p.bg_input })
                                .rounding(Rounding::same(5.0)),
                        )
                        .clicked()
                    {
                        self.batch_mode = bm;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("dl_preset")
                        .selected_text(self.config.download_preset.label())
                        .width(205.0)
                        .show_ui(ui, |ui| {
                            for pr in [DownloadPreset::AllFormats, DownloadPreset::BestQuality, DownloadPreset::GlbOnly] {
                                if ui.selectable_value(&mut self.config.download_preset, pr, pr.label()).changed() {
                                    let _ = self.config.save();
                                }
                            }
                        });
                });
            });
            ui.add_space(10.0);

            if !self.batch_mode {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 140.0).max(220.0);
                    let resp = ui.add_sized(
                        [w, 36.0],
                        egui::TextEdit::singleline(&mut self.url_input)
                            .margin(Margin::symmetric(12.0, 8.0))
                            .hint_text("https://sketchfab.com/3d-models/...   |   https://www.fab.com/listings/..."),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let u = self.url_input.clone();
                        self.enqueue_url(ctx, &u, None, None);
                    }
                    if secondary_button(ui, p, &self.tr("جایگذاری", "Paste"), true, Vec2::new(88.0, 36.0)).clicked() {
                        if let Some(c) = self.read_clipboard() {
                            self.url_input = c;
                        }
                    }
                    if secondary_button(ui, p, "X", !self.url_input.is_empty(), Vec2::new(36.0, 36.0)).clicked() {
                        self.url_input.clear();
                        self.inspected = None;
                        self.inspected_url = None;
                    }
                });
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if cta_button(ui, p, &self.tr("افزودن به صف و دانلود", "Download / + Queue"), true, Vec2::new(190.0, 36.0), self.persian_font_ready).clicked() {
                        let u = self.url_input.clone();
                        self.enqueue_url(ctx, &u, None, None);
                        self.page = Page::Queue;
                    }
                    if accent_button(ui, p, &self.tr("بررسی و انتخاب فرمت", "Inspect Formats"), !self.inspect_loading, Vec2::new(170.0, 36.0), self.persian_font_ready).clicked() {
                        let u = self.url_input.clone();
                        self.start_inspect(ctx, u, None);
                    }
                    if !self.url_input.trim().is_empty() {
                        match parse_model_url(self.url_input.trim()) {
                            Ok(t) => match t.provider {
                                Provider::Sketchfab => badge(ui, "SKETCHFAB", p.sketchfab, p.sketchfab_bg, p.sketchfab),
                                Provider::Fab => badge(ui, "FAB", p.fab, p.fab_bg, p.fab),
                            },
                            Err(_) => badge(ui, "INVALID URL", p.warning, p.warning_bg, p.warning_border),
                        }
                    }
                });
            } else {
                ui.add(
                    egui::TextEdit::multiline(&mut self.batch_input)
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .hint_text("Paste one Sketchfab or Fab URL per line..."),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if cta_button(ui, p, "Queue All Links", true, Vec2::new(170.0, 34.0), self.persian_font_ready).clicked() {
                        let lines: Vec<String> = self
                            .batch_input
                            .lines()
                            .map(|l| l.trim().to_string())
                            .filter(|l| !l.is_empty())
                            .collect();
                        let mut count = 0usize;
                        for line in lines {
                            if parse_model_url(&line).is_ok() {
                                self.enqueue_url(ctx, &line, None, None);
                                count += 1;
                            }
                        }
                        if count > 0 {
                            self.batch_input.clear();
                            self.page = Page::Queue;
                        } else {
                            self.error_banner = Some("No valid Sketchfab or Fab links found in batch list.".to_string());
                        }
                    }
                    if secondary_button(ui, p, "Paste List", true, Vec2::new(100.0, 34.0)).clicked() {
                        if let Some(c) = self.read_clipboard() {
                            if !self.batch_input.is_empty() { self.batch_input.push('\n'); }
                            self.batch_input.push_str(&c);
                        }
                    }
                });
            }
        });

        if self.inspect_loading {
            ui.add_space(16.0);
            card(ui, p, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Fetching model metadata and available formats...").color(p.text_secondary));
                });
            });
        } else if self.inspected.is_some() {
            ui.add_space(14.0);
            self.render_inspected_panel(ui, ctx, p);
        }
    }

    fn render_inspected_panel(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let mut queue_req: Option<(String, String, Vec<String>)> = None;
        let mut bookmark_req: Option<CatalogItem> = None;
        let has_bold = self.persian_font_ready;
        let source_url = self.inspected_url.clone().unwrap_or_default();

        if let Some(ref mut asset) = self.inspected {
            card(ui, p, |ui| match asset {
                InspectedAsset::Sketchfab { info, options, selected, thumbnail_url } => {
                    let is_saved = self.saved.contains(Provider::Sketchfab, &info.uid);
                    ui.horizontal(|ui| {
                        badge(ui, "SKETCHFAB", p.sketchfab, p.sketchfab_bg, p.sketchfab);
                        render_access_badge(ui, p, info.access.kind, &info.access.price_or_access_label);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, p, if is_saved { "Saved" } else { "Save to Library" }, true, Vec2::new(115.0, 26.0)).clicked() {
                                bookmark_req = Some(CatalogItem {
                                    provider: Provider::Sketchfab,
                                    uid: info.uid.clone(),
                                    title: info.name.clone(),
                                    author: info.author.clone(),
                                    page_url: source_url.clone(),
                                    thumbnail_url: thumbnail_url.clone(),
                                    face_count: info.face_count,
                                    like_count: 0,
                                    view_count: 0,
                                    category: String::new(),
                                    formats_hint: Vec::new(),
                                    subtitle_tag: String::new(),
                                    is_owned_library: false,
                                });
                            }
                            if !info.viewer_url.is_empty() && ui.small_button("Web").clicked() {
                                let _ = open::that(&info.viewer_url);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(bold_text(&info.name, 17.0, p.text_primary, has_bold));
                    ui.label(RichText::new(format!("by {}  •  {} faces  •  {} verts", info.author, info.face_count, info.vertex_count)).size(12.0).color(p.text_muted));
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    if options.is_empty() {
                        ui.label(RichText::new("Archive previews (configure your Sketchfab API Token in Accounts to fetch downloadable links):").size(12.0).color(p.warning));
                        for prev in &info.archives_preview {
                            ui.label(RichText::new(format!("• {} — {:.2} MB", prev.format_code.to_ascii_uppercase(), prev.size_bytes as f64 / 1_048_576.0)).size(12.0).color(p.text_secondary));
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(bold_text("Available Formats", 13.0, p.text_primary, has_bold));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("None").clicked() { selected.fill(false); }
                                if ui.small_button("All").clicked() { selected.fill(true); }
                            });
                        });
                        for (i, opt) in options.iter().enumerate() {
                            if let Some(sel) = selected.get_mut(i) {
                                card_tinted(ui, if *sel { p.accent_soft } else { p.bg_input }, if *sel { p.accent } else { p.border }, 8.0, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.checkbox(sel, "");
                                        badge(ui, &opt.format_code.to_ascii_uppercase(), p.sketchfab, p.sketchfab_bg, p.sketchfab);
                                        ui.label(RichText::new(opt.display_label()).size(12.2).color(p.text_primary));
                                    });
                                });
                                ui.add_space(3.0);
                            }
                        }
                        ui.add_space(8.0);
                        if cta_button(ui, p, "Queue Selected Formats", true, Vec2::new(205.0, 34.0), has_bold).clicked() {
                            let codes: Vec<String> = options.iter().enumerate().filter(|(i, _)| selected.get(*i).copied().unwrap_or(true)).map(|(_, o)| o.format_code.clone()).collect();
                            queue_req = Some((source_url.clone(), info.name.clone(), codes));
                        }
                    }
                }
                InspectedAsset::Fab { listing, selected, thumbnail_url } => {
                    let is_saved = self.saved.contains(Provider::Fab, &listing.uid);
                    ui.horizontal(|ui| {
                        badge(ui, "FAB", p.fab, p.fab_bg, p.fab);
                        render_access_badge(ui, p, listing.access.kind, &listing.access.price_or_access_label);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, p, if is_saved { "Saved" } else { "Save to Library" }, true, Vec2::new(115.0, 26.0)).clicked() {
                                bookmark_req = Some(CatalogItem {
                                    provider: Provider::Fab,
                                    uid: listing.uid.clone(),
                                    title: listing.title.clone(),
                                    author: listing.seller.clone(),
                                    page_url: listing.page_url.clone(),
                                    thumbnail_url: thumbnail_url.clone(),
                                    face_count: 0,
                                    like_count: 0,
                                    view_count: 0,
                                    category: String::new(),
                                    formats_hint: Vec::new(),
                                    subtitle_tag: String::new(),
                                    is_owned_library: false,
                                });
                            }
                            if ui.small_button("Web").clicked() { let _ = open::that(&listing.page_url); }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(bold_text(&listing.title, 17.0, p.text_primary, has_bold));
                    ui.label(RichText::new(format!("by {}", listing.seller)).size(12.0).color(p.text_muted));
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);
                    for (i, fmt) in listing.formats.iter().enumerate() {
                        if let Some(sel) = selected.get_mut(i) {
                            card_tinted(ui, if *sel { p.accent_soft } else { p.bg_input }, if *sel { p.accent } else { p.border }, 8.0, |ui| {
                                ui.horizontal(|ui| {
                                    ui.checkbox(sel, "");
                                    badge(ui, &fmt.code.to_ascii_uppercase(), p.fab, p.fab_bg, p.fab);
                                    ui.label(RichText::new(fmt.display_summary()).size(12.2).color(p.text_primary));
                                    if let Some(ref e) = fmt.fetch_error {
                                        badge(ui, e, p.warning, p.warning_bg, p.warning_border);
                                    }
                                });
                            });
                            ui.add_space(3.0);
                        }
                    }
                    ui.add_space(8.0);
                    if cta_button(ui, p, "Queue Selected Fab Formats", true, Vec2::new(215.0, 34.0), has_bold).clicked() {
                        let codes: Vec<String> = listing.formats.iter().enumerate().filter(|(i, _)| selected.get(*i).copied().unwrap_or(true)).map(|(_, f)| f.code.clone()).collect();
                        queue_req = Some((listing.page_url.clone(), listing.title.clone(), codes));
                    }
                }
            });
        }

        if let Some(it) = bookmark_req {
            self.saved.toggle_catalog(&it, "Favorites");
        }
        if let Some((u, title, codes)) = queue_req {
            if !codes.is_empty() {
                self.enqueue_url(ctx, &u, Some(title), Some(codes));
                self.page = Page::Queue;
            }
        }
    }

    // ─── PAGE 4: MULTI-JOB DOWNLOAD QUEUE ──────────────────────────────────
    fn render_queue_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(
            ui,
            p,
            "صف دانلود هوشمند",
            "Download Queue",
            "دانلودهای ادامه‌پذیر (Resume) با تلاش مجدد خودکار و بررسی سلامت فایل‌ها.",
            "Resumable multi-job queue with Range recovery, automatic retries, and post-download integrity checks.",
        );

        ui.horizontal(|ui| {
            if secondary_button(ui, p, "Retry Failed", self.queue.iter().any(|j| matches!(j.status, JobStatus::Failed | JobStatus::Cancelled)), Vec2::new(110.0, 30.0)).clicked() {
                for j in &mut self.queue {
                    if matches!(j.status, JobStatus::Failed | JobStatus::Cancelled) {
                        j.status = JobStatus::Queued;
                        j.progress = 0.0;
                        j.stage = "Queued for retry...".to_string();
                        j.error = None;
                    }
                }
                self.pump_queue(ctx);
            }
            if secondary_button(ui, p, "Clear Completed", self.queue.iter().any(|j| j.status == JobStatus::Completed), Vec2::new(125.0, 30.0)).clicked() {
                self.queue.retain(|j| j.status != JobStatus::Completed);
            }
            if self.active_job_id.is_some() && danger_button(ui, p, "Cancel Active", true).clicked() {
                self.active_cancel.store(true, Ordering::Relaxed);
            }
        });
        ui.add_space(12.0);

        if self.queue.is_empty() {
            card(ui, p, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(28.0);
                    draw_icon(ui, Icon::Queue, 28.0, p.text_muted);
                    ui.add_space(8.0);
                    ui.label(bold_text(self.tr("صف دانلود خالی است", "Queue is empty"), 15.0, p.text_primary, self.persian_font_ready));
                    ui.label(RichText::new("Queue models from Search, Library, or Direct URL.").size(12.0).color(p.text_muted));
                    ui.add_space(24.0);
                });
            });
            return;
        }

        let mut remove_id = None;
        let mut retry_id = None;
        for job in &self.queue {
            card(ui, p, |ui| {
                ui.horizontal(|ui| {
                    match job.provider {
                        Provider::Sketchfab => badge(ui, "SKETCHFAB", p.sketchfab, p.sketchfab_bg, p.sketchfab),
                        Provider::Fab => badge(ui, "FAB", p.fab, p.fab_bg, p.fab),
                    }
                    match job.status {
                        JobStatus::Queued => badge(ui, "QUEUED", p.text_secondary, p.bg_input, p.border),
                        JobStatus::Running => badge(ui, "RUNNING", p.accent, p.accent_soft, p.accent),
                        JobStatus::Completed => badge(ui, "DONE", p.success, p.success_bg, p.success_border),
                        JobStatus::Failed => badge(ui, "FAILED", p.danger, p.danger_bg, p.danger_border),
                        JobStatus::Cancelled => badge(ui, "CANCELLED", p.warning, p.warning_bg, p.warning_border),
                    }
                    ui.label(bold_text(&job.title, 13.5, p.text_primary, self.persian_font_ready));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if job.status != JobStatus::Running && ui.small_button("X").clicked() {
                            remove_id = Some(job.id);
                        }
                        if job.speed_bps > 0.0 && job.status == JobStatus::Running {
                            ui.label(RichText::new(format!("{:.2} MB/s", job.speed_bps / 1_048_576.0)).size(11.5).color(p.accent).strong());
                        }
                    });
                });
                ui.add_space(6.0);
                if job.status == JobStatus::Running || job.status == JobStatus::Completed {
                    ui.add(egui::ProgressBar::new(job.progress).desired_height(8.0).show_percentage());
                }
                ui.label(RichText::new(&job.stage).size(11.5).color(p.text_secondary));
                if let Some(ref e) = job.error {
                    ui.label(RichText::new(e).size(11.5).color(p.danger));
                }
                ui.horizontal(|ui| {
                    if let Some(ref dir) = job.output_dir {
                        if secondary_button(ui, p, "Open Folder", true, Vec2::new(98.0, 26.0)).clicked() {
                            let _ = open::that(dir);
                        }
                    }
                    if matches!(job.status, JobStatus::Failed | JobStatus::Cancelled) {
                        if secondary_button(ui, p, "Retry", true, Vec2::new(72.0, 26.0)).clicked() {
                            retry_id = Some(job.id);
                        }
                    }
                });
            });
            ui.add_space(8.0);
        }

        if let Some(id) = remove_id {
            self.queue.retain(|j| j.id != id);
        }
        if let Some(id) = retry_id {
            if let Some(j) = self.queue.iter_mut().find(|j| j.id == id) {
                j.status = JobStatus::Queued;
                j.progress = 0.0;
                j.error = None;
                j.stage = "Queued for retry...".to_string();
            }
            self.pump_queue(ctx);
        }
    }

    // ─── PAGE 5: HISTORY ───────────────────────────────────────────────────
    fn render_history_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(ui, p, "تاریخچه دانلودها", "Download History", "تمام فایل‌های دانلودشده به همراه وضعیت تکسچرها.", "Completed downloads with integrity report status.");
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 120.0).max(180.0);
            ui.add_sized([w, 32.0], egui::TextEdit::singleline(&mut self.history_filter).margin(Margin::symmetric(10.0, 6.0)).hint_text("Search history..."));
            if danger_button(ui, p, "Clear All", !self.history.entries.is_empty()).clicked() {
                self.history.clear();
            }
        });
        ui.add_space(12.0);
        if self.history.entries.is_empty() {
            card(ui, p, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(24.0);
                    ui.label(RichText::new("No downloads recorded yet.").color(p.text_muted));
                    ui.add_space(24.0);
                });
            });
            return;
        }
        let needle = self.history_filter.trim().to_ascii_lowercase();
        let mut del = None;
        let mut reverify = None;
        let mut copy_u = None;
        let mut redl = None;
        for (i, e) in self.history.entries.iter().enumerate() {
            if !needle.is_empty() && !e.title.to_ascii_lowercase().contains(&needle) {
                continue;
            }
            card(ui, p, |ui| {
                ui.horizontal(|ui| {
                    match e.provider {
                        Provider::Sketchfab => badge(ui, "SKETCHFAB", p.sketchfab, p.sketchfab_bg, p.sketchfab),
                        Provider::Fab => badge(ui, "FAB", p.fab, p.fab_bg, p.fab),
                    }
                    if e.missing_count == 0 {
                        badge(ui, "HEALTHY", p.success, p.success_bg, p.success_border);
                    } else {
                        badge(ui, &format!("{} MISSING", e.missing_count), p.warning, p.warning_bg, p.warning_border);
                    }
                    ui.label(bold_text(&e.title, 13.5, p.text_primary, self.persian_font_ready));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(e.formatted_age()).size(11.0).color(p.text_muted));
                    });
                });
                ui.label(RichText::new(e.output_dir.display().to_string()).size(11.0).color(p.text_muted));
                ui.horizontal(|ui| {
                    if secondary_button(ui, p, "Open Folder", true, Vec2::new(98.0, 26.0)).clicked() { let _ = open::that(&e.output_dir); }
                    if secondary_button(ui, p, "Re-verify", !self.verify_busy, Vec2::new(82.0, 26.0)).clicked() { reverify = Some(e.output_dir.clone()); }
                    if secondary_button(ui, p, "Copy URL", true, Vec2::new(78.0, 26.0)).clicked() { copy_u = Some(e.source_url.clone()); }
                    if secondary_button(ui, p, "+ Queue", true, Vec2::new(74.0, 26.0)).clicked() { redl = Some((e.source_url.clone(), e.title.clone())); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("X").clicked() { del = Some(i); }
                    });
                });
            });
            ui.add_space(6.0);
        }
        if let Some(i) = del { self.history.remove_at(i); }
        if let Some(u) = copy_u { self.write_clipboard(&u, "کپی شد.", "URL copied."); }
        if let Some((u, t)) = redl { self.enqueue_url(ctx, &u, Some(t), None); self.page = Page::Queue; }
        if let Some(dir) = reverify {
            self.verify_folder_input = dir.to_string_lossy().into_owned();
            self.page = Page::Verifier;
            self.start_local_verify(ctx, dir);
        }
    }

    // ─── PAGE 6: TEXTURE VERIFIER ──────────────────────────────────────────
    fn start_local_verify(&mut self, ctx: &egui::Context, folder: PathBuf) {
        if !folder.is_dir() {
            self.error_banner = Some(format!("Folder not found: {}", folder.display()));
            return;
        }
        self.verify_busy = true;
        let ex = self.verify_extract_zips;
        let kp = self.verify_keep_zips;
        let fx = self.verify_fix_paths;
        let bk = self.verify_backup;
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        thread::spawn(move || {
            let res = extract_and_verify_model_package_with_backup(&folder, ex, kp, fx, bk)
                .map(|r| (folder, r))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::LocalVerifyFinished(res));
            ctx_c.request_repaint();
        });
    }

    fn render_verifier_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(ui, p, "بررسی و تعمیر تکسچرها", "Texture & Model Fixer", "اسکن پوشه محلی برای استخراج ZIP، بکاپ .bak و اصلاح مسیر تکسچرها.", "Scan local folders to extract archives, create .bak backups, and repair glTF/GLB/OBJ+MTL/FBX paths.");
        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 205.0).max(200.0);
                ui.add_sized([w, 34.0], egui::TextEdit::singleline(&mut self.verify_folder_input).margin(Margin::symmetric(10.0, 7.0)));
                if secondary_button(ui, p, "Browse...", !self.verify_busy, Vec2::new(98.0, 34.0)).clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.verify_folder_input = d.to_string_lossy().into_owned();
                    }
                }
                if secondary_button(ui, p, "Open", true, Vec2::new(72.0, 34.0)).clicked() {
                    let _ = open::that(&self.verify_folder_input);
                }
            });
            ui.add_space(8.0);
            ui.checkbox(&mut self.verify_extract_zips, "Extract ZIP archives (nested up to 2 passes)");
            ui.checkbox(&mut self.verify_keep_zips, "Keep raw ZIP archives");
            ui.checkbox(&mut self.verify_fix_paths, "Auto-repair relative texture & buffer paths");
            ui.checkbox(&mut self.verify_backup, "Save .bak backup copy before rewriting files");
            ui.add_space(10.0);
            if cta_button(ui, p, "Scan & Repair Folder", !self.verify_busy, Vec2::new(190.0, 36.0), self.persian_font_ready).clicked() {
                let dir = PathBuf::from(self.verify_folder_input.trim());
                self.start_local_verify(ctx, dir);
            }
        });
        if let Some((dir, rep)) = self.verify_report.clone() {
            ui.add_space(12.0);
            card_tinted(ui, if rep.is_completely_healthy() { p.success_bg } else { p.warning_bg }, if rep.is_completely_healthy() { p.success_border } else { p.warning_border }, 14.0, |ui| {
                ui.horizontal(|ui| {
                    ui.label(bold_text(rep.summary_line(), 13.5, p.text_primary, self.persian_font_ready));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if secondary_button(ui, p, "Open Folder", true, Vec2::new(98.0, 26.0)).clicked() { let _ = open::that(&dir); }
                    });
                });
                for m in rep.missing_items.iter().take(15) {
                    ui.label(RichText::new(format!("• {m}")).size(11.8).color(p.warning));
                }
            });
        }
    }

    // ─── PAGE 7: ACCOUNTS ──────────────────────────────────────────────────
    fn render_accounts_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(ui, p, "اکانت‌ها و ورود", "Accounts & Auth", "اتصال و تست زنده اکانت Sketchfab و Epic Games (Fab).", "Connect and verify your Sketchfab API Token and Epic Games (Fab) account.");

        card(ui, p, |ui| {
            let has_tok = !self.config.sketchfab_api_token.trim().is_empty();
            ui.horizontal(|ui| {
                ui.label(bold_text("Sketchfab API Token", 15.0, p.text_primary, self.persian_font_ready));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.sf_account.is_some() { badge(ui, "VERIFIED", p.success, p.success_bg, p.success_border); }
                    else if has_tok { badge(ui, "SAVED", p.accent, p.accent_soft, p.accent); }
                    else { badge(ui, "NOT SET", p.warning, p.warning_bg, p.warning_border); }
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 180.0).max(200.0);
                ui.add_sized([w, 34.0], egui::TextEdit::singleline(&mut self.config.sketchfab_api_token).password(!self.show_sf_token).margin(Margin::symmetric(10.0, 7.0)).hint_text("32-char Personal API Token"));
                if secondary_button(ui, p, "Paste", true, Vec2::new(76.0, 34.0)).clicked() {
                    if let Some(c) = self.read_clipboard() { self.config.sketchfab_api_token = c; self.config.sanitize(); let _ = self.config.save(); }
                }
                if secondary_button(ui, p, if self.show_sf_token { "Hide" } else { "Show" }, true, Vec2::new(66.0, 34.0)).clicked() {
                    self.show_sf_token = !self.show_sf_token;
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if cta_button(ui, p, "Save & Test Token", !self.auth_busy && has_tok, Vec2::new(150.0, 32.0), self.persian_font_ready).clicked() {
                    self.config.sanitize(); let _ = self.config.save();
                    self.auth_busy = true;
                    let cfg = self.config.clone(); let tx = self.tx.clone(); let ctx_c = ctx.clone();
                    thread::spawn(move || {
                        let res = verify_sketchfab_token(&HttpClient::new(), &cfg).map_err(|e| format!("{e:#}"));
                        let _ = tx.send(WorkerEvent::SketchfabVerified(res));
                        ctx_c.request_repaint();
                    });
                }
                if secondary_button(ui, p, "Open Token Page", true, Vec2::new(135.0, 32.0)).clicked() {
                    let _ = open::that("https://sketchfab.com/settings/password");
                }
                if has_tok && danger_button(ui, p, "Remove", !self.auth_busy).clicked() {
                    self.config.sketchfab_api_token.clear(); self.sf_account = None; self.sf_verify_msg = None; let _ = self.config.save();
                }
            });
            if let Some((ok, ref m)) = self.sf_verify_msg {
                ui.label(RichText::new(m).size(12.0).color(if ok { p.success } else { p.danger }));
            }
        });

        ui.add_space(12.0);
        card(ui, p, |ui| {
            let logged = self.epic_session.is_logged_in();
            ui.horizontal(|ui| {
                ui.label(bold_text("Fab — Epic Games Account", 15.0, p.text_primary, self.persian_font_ready));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if logged { badge(ui, "CONNECTED", p.success, p.success_bg, p.success_border); }
                    else { badge(ui, "NOT CONNECTED", p.warning, p.warning_bg, p.warning_border); }
                });
            });
            ui.add_space(6.0);
            if logged {
                ui.horizontal(|ui| {
                    ui.label(bold_text(&self.epic_session.display_name, 13.5, p.text_primary, self.persian_font_ready));
                    ui.label(RichText::new(&self.epic_session.account_id).size(11.5).color(p.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if danger_button(ui, p, "Sign Out", !self.auth_busy).clicked() {
                            let _ = EpicSession::clear(); self.epic_session = EpicSession::default(); self.epic_verify_msg = None;
                        }
                        if secondary_button(ui, p, "Verify Session", !self.auth_busy, Vec2::new(115.0, 28.0)).clicked() {
                            self.auth_busy = true;
                            let cfg = self.config.clone(); let mut s = self.epic_session.clone(); let tx = self.tx.clone(); let ctx_c = ctx.clone();
                            thread::spawn(move || {
                                let res = s.verify_session_live(&HttpClient::new(), &cfg).map(|()| s).map_err(|e| format!("{e:#}"));
                                let _ = tx.send(WorkerEvent::EpicVerified(res));
                                ctx_c.request_repaint();
                            });
                        }
                    });
                });
            } else {
                ui.horizontal(|ui| {
                    if secondary_button(ui, p, "Step 1: Open Epic Login", true, Vec2::new(180.0, 32.0)).clicked() {
                        let _ = open::that(epic_login_url());
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 245.0).max(180.0);
                    ui.add_sized([w, 34.0], egui::TextEdit::singleline(&mut self.epic_code_input).margin(Margin::symmetric(10.0, 7.0)).hint_text("Paste authorizationCode or full JSON"));
                    if secondary_button(ui, p, "Paste", true, Vec2::new(76.0, 34.0)).clicked() {
                        if let Some(c) = self.read_clipboard() { self.epic_code_input = c; }
                    }
                    if cta_button(ui, p, "Step 2: Sign In", !self.auth_busy, Vec2::new(140.0, 34.0), self.persian_font_ready).clicked() {
                        self.auth_busy = true;
                        let cfg = self.config.clone(); let raw = self.epic_code_input.clone(); let tx = self.tx.clone(); let ctx_c = ctx.clone();
                        thread::spawn(move || {
                            let res = login_with_authorization_code(&HttpClient::new(), &cfg, &raw).map_err(|e| format!("{e:#}"));
                            let _ = tx.send(WorkerEvent::EpicLoggedIn(res));
                            ctx_c.request_repaint();
                        });
                    }
                });
            }
            if let Some((ok, ref m)) = self.epic_verify_msg {
                ui.label(RichText::new(m).size(12.0).color(if ok { p.success } else { p.danger }));
            }
        });
    }

    // ─── PAGE 8: SETTINGS ──────────────────────────────────────────────────
    fn render_settings_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.page_header(ui, p, "تنظیمات", "Settings", "تم استودیویی، مسیر دانلود، رفتار Retry/Resume و ماژول اختیاری entitlement.", "Theme presets, storage path, resume/retry engine, and optional entitlement module.");
        let mut changed = false;

        card(ui, p, |ui| {
            ui.label(bold_text("Studio Theme", 14.0, p.text_primary, self.persian_font_ready));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                for th in [UiTheme::StudioCarbon, UiTheme::ObsidianContrast, UiTheme::SlatePro] {
                    let sel = self.config.theme == th;
                    if ui
                        .add(
                            egui::Button::new(RichText::new(th.label()).size(12.2).color(if sel { p.cta_fg } else { p.text_secondary }))
                                .fill(if sel { p.cta_bg } else { p.bg_input })
                                .stroke(Stroke::new(1.0_f32, if sel { p.cta_bg } else { p.border }))
                                .min_size(Vec2::new(150.0, 32.0)),
                        )
                        .clicked()
                    {
                        self.set_theme(ctx, th);
                    }
                }
            });
        });
        ui.add_space(10.0);

        card(ui, p, |ui| {
            ui.label(bold_text("Download Folder", 14.0, p.text_primary, self.persian_font_ready));
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 195.0).max(200.0);
                let mut ps = self.config.download_dir.to_string_lossy().into_owned();
                if ui.add_sized([w, 32.0], egui::TextEdit::singleline(&mut ps).margin(Margin::symmetric(10.0, 6.0))).changed() {
                    self.config.download_dir = PathBuf::from(ps);
                    changed = true;
                }
                if secondary_button(ui, p, "Browse...", true, Vec2::new(92.0, 32.0)).clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() { self.config.download_dir = d; changed = true; }
                }
                if secondary_button(ui, p, "Open", true, Vec2::new(72.0, 32.0)).clicked() {
                    let _ = std::fs::create_dir_all(&self.config.download_dir);
                    let _ = open::that(&self.config.download_dir);
                }
            });
        });
        ui.add_space(10.0);

        card(ui, p, |ui| {
            ui.label(bold_text("Complete Download & Texture Protection", 14.0, p.text_primary, self.persian_font_ready));
            changed |= ui.checkbox(&mut self.config.auto_extract_archives, "Auto-extract downloaded .zip archives (up to 2 nested passes)").changed();
            changed |= ui.checkbox(&mut self.config.include_fab_additional_files, "Auto-download Fab 'additional-files' companion texture packs").changed();
            changed |= ui.checkbox(&mut self.config.auto_fix_textures, "Auto-verify & repair relative texture/buffer paths").changed();
            changed |= ui.checkbox(&mut self.config.backup_before_fix, "Create .bak backup before modifying model/material files").changed();
            changed |= ui.checkbox(&mut self.config.keep_archives, "Keep raw .zip archives after extraction").changed();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Resumable HTTP retries:").color(p.text_secondary));
                changed |= ui.add(egui::Slider::new(&mut self.config.max_retries, 1..=10)).changed();
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Parallel UE manifest chunks:").color(p.text_secondary));
                changed |= ui.add(egui::Slider::new(&mut self.config.parallel_chunks, 1..=16)).changed();
            });
        });
        ui.add_space(10.0);

        card(ui, p, |ui| {
            ui.horizontal(|ui| {
                draw_icon(ui, Icon::Shield, 16.0, p.fab);
                ui.label(bold_text("Standalone Access Detector (src/entitlement.rs)", 14.0, p.text_primary, self.persian_font_ready));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    badge(ui, if self.config.enable_entitlement_detector { "ACTIVE" } else { "OFF BY DEFAULT" }, p.text_secondary, p.bg_input, p.border);
                });
            });
            changed |= ui.checkbox(&mut self.config.enable_entitlement_detector, "Enable optional client-side free/paid pre-detector").changed();
            self.tr_wrapped(
                ui,
                "این ماژول به‌صورت پیش‌فرض خاموش است تا سپر یا ماژول جدید خودتان را بدون تداخل اضافه کنید.",
                "Disabled by default so requests go straight to the official APIs without extra client-side blocking.",
                78,
                p.text_muted,
                11.5,
            );
        });
        ui.add_space(10.0);

        card(ui, p, |ui| {
            egui::CollapsingHeader::new("Advanced API Endpoints").default_open(false).show(ui, |ui| {
                ui.label(RichText::new("Sketchfab API Base").size(11.5).color(p.text_muted));
                changed |= ui.add_sized([ui.available_width(), 28.0], egui::TextEdit::singleline(&mut self.config.sketchfab_api_base)).changed();
                ui.label(RichText::new("Fab Host").size(11.5).color(p.text_muted));
                changed |= ui.add_sized([ui.available_width(), 28.0], egui::TextEdit::singleline(&mut self.config.fab_host)).changed();
                ui.label(RichText::new("Epic OAuth Host").size(11.5).color(p.text_muted));
                changed |= ui.add_sized([ui.available_width(), 28.0], egui::TextEdit::singleline(&mut self.config.epic_oauth_host)).changed();
                if secondary_button(ui, p, "Reset Defaults", true, Vec2::new(125.0, 26.0)).clicked() {
                    self.config.sketchfab_api_base = SKETCHFAB_API_BASE.to_string();
                    self.config.fab_host = FAB_HOST_DEFAULT.to_string();
                    self.config.epic_oauth_host = EPIC_OAUTH_HOST_DEFAULT.to_string();
                    changed = true;
                }
            });
        });

        if changed {
            self.config.sanitize();
            let _ = self.config.save();
        }
    }

    // ─── PAGE 9: LOGS ──────────────────────────────────────────────────────
    fn render_logs_page(&mut self, ui: &mut egui::Ui, p: &Palette) {
        self.page_header(ui, p, "گزارش و لاگ", "Activity & Integrity Log", "رویدادهای جستجو، صف دانلود، Resume و تعمیر تکسچرها.", "Real-time trace of search, downloads, retries, and texture repairs.");
        ui.horizontal(|ui| {
            for (lvl, name) in [(None, "All"), (Some(LogLevel::Info), "Info"), (Some(LogLevel::Success), "Success"), (Some(LogLevel::Warning), "Warning"), (Some(LogLevel::Error), "Error")] {
                let active = self.log_filter == lvl;
                if ui.add(egui::Button::new(RichText::new(name).size(11.5).color(if active { p.cta_fg } else { p.text_secondary })).fill(if active { p.cta_bg } else { p.bg_elevated }).min_size(Vec2::new(66.0, 28.0))).clicked() {
                    self.log_filter = lvl;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_button(ui, p, "Clear", !self.logs.is_empty()).clicked() { self.logs.clear(); }
                if secondary_button(ui, p, "Copy All", !self.logs.is_empty(), Vec2::new(82.0, 28.0)).clicked() {
                    let dump = self.logs.iter().map(|l| format!("[{}] {:?}: {}", l.timestamp, l.level, l.text)).collect::<Vec<_>>().join("\n");
                    self.write_clipboard(&dump, "لاگ کپی شد.", "Logs copied.");
                }
            });
        });
        ui.add_space(10.0);
        card_tinted(ui, p.bg_input, p.border, 12.0, |ui| {
            egui::ScrollArea::vertical().max_height(500.0).stick_to_bottom(true).show(ui, |ui| {
                for entry in &self.logs {
                    if let Some(f) = self.log_filter {
                        if entry.level != f { continue; }
                    }
                    let c = match entry.level {
                        LogLevel::Info => p.text_secondary,
                        LogLevel::Success => p.success,
                        LogLevel::Warning => p.warning,
                        LogLevel::Error => p.danger,
                    };
                    ui.horizontal(|ui| {
                        ui.monospace(RichText::new(&entry.timestamp).size(11.0).color(p.text_muted));
                        ui.monospace(RichText::new(&entry.text).size(11.5).color(c));
                    });
                }
            });
        });
    }
}

fn render_access_badge(ui: &mut egui::Ui, p: &Palette, kind: AccessKind, label: &str) {
    let upper = label.to_ascii_uppercase();
    match kind {
        AccessKind::FreeDownloadable => badge(ui, &upper, p.success, p.success_bg, p.success_border),
        AccessKind::PaidListing => badge(ui, &upper, p.warning, p.warning_bg, p.warning_border),
        AccessKind::RestrictedViewerOnly => badge(ui, &upper, p.danger, p.danger_bg, p.danger_border),
        AccessKind::Unknown => badge(ui, &upper, p.text_secondary, p.bg_input, p.border),
    }
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() { format!("{head}…") } else { head }
}
