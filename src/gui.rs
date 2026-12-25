use crate::endpoints::{
    AppConfig, UiLanguage, EPIC_OAUTH_HOST_DEFAULT, FAB_HOST_DEFAULT, SKETCHFAB_API_BASE,
};
use crate::entitlement::{AccessKind, PreDownloadVerdict};
use crate::epic_auth::{epic_login_url, login_with_authorization_code, EpicSession};
use crate::fab::{download_fab_formats, inspect_listing, FabListingInfo};
use crate::history::{DownloadHistory, DownloadHistoryEntry};
use crate::http_client::HttpClient;
use crate::integrity::{extract_and_verify_model_package, IntegrityReport};
use crate::persian::{configure_unicode_fonts, shape_persian_visual, wrap_and_shape_persian};
use crate::sketchfab::{
    download_option_to_disk, inspect_model, request_download_options, verify_sketchfab_token,
    SketchfabAccountInfo, SketchfabDownloadOption, SketchfabModelInfo,
};
use crate::theme::{
    self, badge, bold_text, card, card_tinted, danger_button, draw_icon, paint_icon,
    primary_button, secondary_button, status_dot, success_button, Icon, ACCENT, ACCENT_HOVER,
    ACCENT_SOFT, BG_CANVAS, BG_CARD, BG_ELEVATED, BG_HOVER, BG_INPUT, BG_SIDEBAR,
    BORDER_SUBTLE, DANGER, DANGER_BG, DANGER_BORDER, FAB_BG, FAB_COLOR, SKETCHFAB_BG,
    SKETCHFAB_COLOR, SUCCESS, SUCCESS_BG, SUCCESS_BORDER, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY, WARNING, WARNING_BG, WARNING_BORDER,
};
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
    Download,
    Accounts,
    Verifier,
    History,
    Settings,
    Logs,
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
    },
    Fab {
        listing: FabListingInfo,
        selected: Vec<bool>,
    },
}

#[derive(Debug)]
enum WorkerEvent {
    Progress {
        fraction: f32,
        status: String,
        bytes_done: u64,
        bytes_total: u64,
    },
    Inspected {
        source_url: String,
        result: Result<InspectedAsset, String>,
    },
    SketchfabVerified(Result<SketchfabAccountInfo, String>),
    EpicLoggedIn(Result<EpicSession, String>),
    EpicVerified(Result<EpicSession, String>),
    LocalVerifyFinished(Result<(PathBuf, IntegrityReport), String>),
    DownloadFinished(
        Result<
            (
                Provider,
                String,
                String,
                PathBuf,
                Vec<String>,
                IntegrityReport,
                Option<InspectedAsset>,
            ),
            String,
        >,
    ),
}

pub struct DownloaderApp {
    config: AppConfig,
    epic_session: EpicSession,
    history: DownloadHistory,
    persian_font_ready: bool,

    page: Page,
    url_input: String,
    epic_code_input: String,
    show_sf_token: bool,
    sf_account: Option<SketchfabAccountInfo>,
    sf_verify_msg: Option<(bool, String)>,
    epic_verify_msg: Option<(bool, String)>,

    // Standalone Texture Verifier page state
    verify_folder_input: String,
    verify_extract_zips: bool,
    verify_keep_zips: bool,
    verify_fix_paths: bool,
    verify_report: Option<(PathBuf, IntegrityReport)>,

    // History & Log filters
    history_filter: String,
    log_filter: Option<LogLevel>,
    logs: Vec<LogEntry>,

    // Inspected model cache (tied to its source URL so stale models are never reused!)
    inspected: Option<InspectedAsset>,
    inspected_url: Option<String>,

    // Active job & speed telemetry
    busy: bool,
    busy_label: String,
    progress: f32,
    bytes_done: u64,
    bytes_total: u64,
    speed_bps: f64,
    last_speed_sample: Option<(Instant, u64)>,
    download_started_at: Option<Instant>,
    status_line: String,
    toast: Option<Toast>,
    error_banner: Option<String>,
    last_output_dir: Option<PathBuf>,
    last_report: Option<IntegrityReport>,

    cancel_flag: Arc<AtomicBool>,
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
        theme::apply_theme(&cc.egui_ctx, persian_font_ready);

        let epic_session = EpicSession::load();
        let history = DownloadHistory::load();
        let verify_folder_input = config.download_dir.to_string_lossy().into_owned();
        let (tx, rx) = mpsc::channel();

        let mut app = Self {
            config,
            epic_session,
            history,
            persian_font_ready,
            page: Page::Download,
            url_input: String::new(),
            epic_code_input: String::new(),
            show_sf_token: false,
            sf_account: None,
            sf_verify_msg: None,
            epic_verify_msg: None,
            verify_folder_input,
            verify_extract_zips: true,
            verify_keep_zips: true,
            verify_fix_paths: true,
            verify_report: None,
            history_filter: String::new(),
            log_filter: None,
            logs: Vec::new(),
            inspected: None,
            inspected_url: None,
            busy: false,
            busy_label: String::new(),
            progress: 0.0,
            bytes_done: 0,
            bytes_total: 0,
            speed_bps: 0.0,
            last_speed_sample: None,
            download_started_at: None,
            status_line: "Ready".to_string(),
            toast: None,
            error_banner: None,
            last_output_dir: None,
            last_report: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            rx,
            tx,
        };
        app.status_line = app.tr("آماده برای دانلود مدل", "Ready to download 3D models");
        app.push_log(LogLevel::Info, "AssetVault 3D initialized.");
        app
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

    fn show_toast(&mut self, level: LogLevel, msg: impl Into<String>) {
        self.toast = Some(Toast {
            level,
            message: msg.into(),
            expires_at: Instant::now() + std::time::Duration::from_secs(5),
        });
    }

    fn push_log(&mut self, level: LogLevel, msg: impl Into<String>) {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() % 86_400)
            .unwrap_or(0);
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        self.logs.push(LogEntry {
            level,
            timestamp: format!("{h:02}:{m:02}:{s:02}"),
            text: msg.into(),
        });
        if self.logs.len() > 400 {
            self.logs.drain(0..80);
        }
    }

    fn read_clipboard(&mut self) -> Option<String> {
        match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(txt) if !txt.trim().is_empty() => Some(txt.trim().to_string()),
            Ok(_) => {
                self.show_toast(
                    LogLevel::Warning,
                    self.tr("کلیپ‌بورد خالی است.", "Clipboard is empty."),
                );
                None
            }
            Err(e) => {
                let msg = format!("Clipboard unavailable: {e}");
                self.push_log(LogLevel::Warning, msg.clone());
                self.show_toast(
                    LogLevel::Warning,
                    self.tr("دسترسی به کلیپ‌بورد ممکن نشد؛ از Ctrl+V استفاده کنید.", "Clipboard read failed; use Ctrl+V."),
                );
                None
            }
        }
    }

    fn write_clipboard(&mut self, text: &str, ok_fa: &str, ok_en: &str) {
        match arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_owned())) {
            Ok(()) => {
                let msg = self.tr(ok_fa, ok_en);
                self.show_toast(LogLevel::Success, msg);
            }
            Err(e) => {
                self.push_log(LogLevel::Warning, format!("Clipboard write failed: {e}"));
                self.show_toast(
                    LogLevel::Warning,
                    self.tr("کپی در کلیپ‌بورد انجام نشد.", "Failed to copy to clipboard."),
                );
            }
        }
    }

    fn reset_telemetry(&mut self) {
        self.progress = 0.0;
        self.bytes_done = 0;
        self.bytes_total = 0;
        self.speed_bps = 0.0;
        self.last_speed_sample = None;
        self.download_started_at = Some(Instant::now());
    }

    fn poll_worker_events(&mut self) {
        if let Some(ref t) = self.toast {
            if Instant::now() >= t.expires_at {
                self.toast = None;
            }
        }

        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::Progress {
                    fraction,
                    status,
                    bytes_done,
                    bytes_total,
                } => {
                    self.progress = fraction.clamp(0.0, 1.0);
                    self.status_line = status;
                    if bytes_done > 0 {
                        let now = Instant::now();
                        if let Some((prev_t, prev_b)) = self.last_speed_sample {
                            let dt = now.duration_since(prev_t).as_secs_f64();
                            if dt >= 0.25 && bytes_done >= prev_b {
                                let inst = (bytes_done - prev_b) as f64 / dt;
                                self.speed_bps = if self.speed_bps > 0.0 {
                                    self.speed_bps * 0.65 + inst * 0.35
                                } else {
                                    inst
                                };
                                self.last_speed_sample = Some((now, bytes_done));
                            }
                        } else {
                            self.last_speed_sample = Some((now, bytes_done));
                        }
                        self.bytes_done = bytes_done;
                        self.bytes_total = bytes_total;
                    }
                }
                WorkerEvent::Inspected { source_url, result } => {
                    self.busy = false;
                    self.progress = 0.0;
                    self.download_started_at = None;
                    match result {
                        Ok(asset) => {
                            let summary = match &asset {
                                InspectedAsset::Sketchfab { info, options, .. } => format!(
                                    "Sketchfab: '{}' by {} ({}) — {} format(s)",
                                    info.name,
                                    info.author,
                                    info.access.price_or_access_label,
                                    options.len()
                                ),
                                InspectedAsset::Fab { listing, .. } => format!(
                                    "Fab: '{}' by {} ({}) — {} format(s)",
                                    listing.title,
                                    listing.seller,
                                    listing.access.price_or_access_label,
                                    listing.formats.len()
                                ),
                            };
                            self.status_line = summary.clone();
                            self.push_log(LogLevel::Success, summary);
                            self.inspected_url = Some(source_url);
                            self.inspected = Some(asset);
                            let ok_msg = self.tr("مشخصات و فرمت‌های مدل دریافت شد.", "Model metadata & formats loaded.");
                            self.show_toast(LogLevel::Success, ok_msg);
                        }
                        Err(err) => {
                            self.status_line = self.tr("بررسی مدل ناموفق بود", "Inspection failed");
                            self.push_log(LogLevel::Error, format!("Inspect error: {err}"));
                            self.error_banner = Some(err);
                        }
                    }
                }
                WorkerEvent::SketchfabVerified(res) => {
                    self.busy = false;
                    self.download_started_at = None;
                    match res {
                        Ok(acc) => {
                            let msg = format!(
                                "Sketchfab OK: {} (@{}, {})",
                                acc.display_name, acc.username, acc.account_type
                            );
                            self.push_log(LogLevel::Success, msg.clone());
                            self.sf_verify_msg = Some((true, msg.clone()));
                            self.sf_account = Some(acc);
                            self.status_line = msg;
                            let ok_msg = self.tr("توکن Sketchfab معتبر است.", "Sketchfab token verified.");
                            self.show_toast(LogLevel::Success, ok_msg);
                        }
                        Err(err) => {
                            self.push_log(LogLevel::Error, format!("Sketchfab verify error: {err}"));
                            self.sf_verify_msg = Some((false, err.clone()));
                            self.sf_account = None;
                            self.error_banner = Some(err);
                        }
                    }
                }
                WorkerEvent::EpicLoggedIn(res) => {
                    self.busy = false;
                    self.download_started_at = None;
                    match res {
                        Ok(sess) => {
                            let msg = format!(
                                "Signed in to Epic Games as {} ({})",
                                sess.display_name, sess.account_id
                            );
                            self.push_log(LogLevel::Success, msg.clone());
                            self.epic_verify_msg = Some((true, msg.clone()));
                            self.status_line = msg;
                            self.epic_session = sess;
                            self.epic_code_input.clear();
                            let ok_msg = self.tr("ورود به اکانت Epic انجام شد.", "Signed in to Epic Games.");
                            self.show_toast(LogLevel::Success, ok_msg);
                        }
                        Err(err) => {
                            self.push_log(LogLevel::Error, format!("Epic login error: {err}"));
                            self.epic_verify_msg = Some((false, err.clone()));
                            self.error_banner = Some(err);
                        }
                    }
                }
                WorkerEvent::EpicVerified(res) => {
                    self.busy = false;
                    self.download_started_at = None;
                    match res {
                        Ok(sess) => {
                            let msg = format!("Epic session active: {} ({})", sess.display_name, sess.account_id);
                            self.push_log(LogLevel::Success, msg.clone());
                            self.epic_verify_msg = Some((true, msg));
                            self.epic_session = sess;
                            let ok_msg = self.tr("سشن Epic معتبر و فعال است.", "Epic session is active.");
                            self.show_toast(LogLevel::Success, ok_msg);
                        }
                        Err(err) => {
                            self.push_log(LogLevel::Error, format!("Epic verify error: {err}"));
                            self.epic_verify_msg = Some((false, err.clone()));
                            self.error_banner = Some(err);
                        }
                    }
                }
                WorkerEvent::LocalVerifyFinished(res) => {
                    self.busy = false;
                    self.progress = 1.0;
                    self.download_started_at = None;
                    match res {
                        Ok((dir, report)) => {
                            let msg = format!(
                                "Verified {} — {}",
                                dir.display(),
                                report.summary_line()
                            );
                            self.push_log(
                                if report.is_completely_healthy() {
                                    LogLevel::Success
                                } else {
                                    LogLevel::Warning
                                },
                                msg.clone(),
                            );
                            for d in &report.details {
                                self.push_log(LogLevel::Info, format!("  + {d}"));
                            }
                            for m in &report.missing_items {
                                self.push_log(LogLevel::Warning, format!("  ! {m}"));
                            }
                            self.status_line = report.summary_line();
                            self.verify_report = Some((dir, report));
                            let ok_msg = self.tr("بررسی و تعمیر تکسچرها تمام شد.", "Texture verification completed.");
                            self.show_toast(LogLevel::Success, ok_msg);
                        }
                        Err(err) => {
                            self.progress = 0.0;
                            self.push_log(LogLevel::Error, format!("Verify error: {err}"));
                            self.error_banner = Some(err);
                        }
                    }
                }
                WorkerEvent::DownloadFinished(res) => {
                    self.busy = false;
                    self.download_started_at = None;
                    match res {
                        Ok((provider, title, source_url, out_dir, formats, report, updated_asset)) => {
                            self.progress = 1.0;
                            if let Some(asset) = updated_asset {
                                self.inspected_url = Some(source_url.clone());
                                self.inspected = Some(asset);
                            }
                            let msg = format!(
                                "Completed '{}' -> {} ({})",
                                title,
                                out_dir.display(),
                                report.summary_line()
                            );
                            self.status_line = msg.clone();
                            self.push_log(
                                if report.is_completely_healthy() {
                                    LogLevel::Success
                                } else {
                                    LogLevel::Warning
                                },
                                msg,
                            );
                            for detail in &report.details {
                                self.push_log(LogLevel::Info, format!("  + {detail}"));
                            }
                            for miss in &report.missing_items {
                                self.push_log(LogLevel::Warning, format!("  ! {miss}"));
                            }
                            let entry = DownloadHistoryEntry::new(
                                provider,
                                title,
                                source_url,
                                out_dir.clone(),
                                formats,
                                &report,
                            );
                            self.history.push(entry);
                            self.last_output_dir = Some(out_dir);
                            self.last_report = Some(report);
                            self.epic_session = EpicSession::load();
                            let ok_msg = self.tr("دانلود کامل و بررسی تکسچرها انجام شد.", "Download & integrity check complete.");
                            self.show_toast(LogLevel::Success, ok_msg);
                        }
                        Err(err) => {
                            self.progress = 0.0;
                            self.status_line = self.tr("دانلود متوقف شد", "Download stopped");
                            self.push_log(LogLevel::Error, format!("Download error: {err}"));
                            self.error_banner = Some(err);
                        }
                    }
                }
            }
        }
    }

    fn start_inspect(&mut self, ctx: egui::Context) {
        let raw_url = self.url_input.trim().to_string();
        if raw_url.is_empty() {
            self.error_banner = Some(self.tr(
                "ابتدا لینک مدل Sketchfab یا Fab را وارد کنید.",
                "Please paste a Sketchfab or Fab model URL first.",
            ));
            return;
        }
        let target = match parse_model_url(&raw_url) {
            Ok(t) => t,
            Err(e) => {
                self.error_banner = Some(e.to_string());
                return;
            }
        };

        self.error_banner = None;
        self.last_report = None;
        self.busy = true;
        self.busy_label = format!("Inspecting {}", target.provider.label());
        self.reset_telemetry();
        self.progress = 0.15;
        self.status_line = format!("Inspecting {} ({})...", target.provider.label(), target.uid);
        self.cancel_flag.store(false, Ordering::Relaxed);

        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let tx = self.tx.clone();
        let source_url = target.canonical_url.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let outcome = (|| -> Result<InspectedAsset> {
                match target.provider {
                    Provider::Sketchfab => {
                        let info = inspect_model(&http, &cfg, &target.uid)?;
                        let options = if !cfg.sketchfab_api_token.trim().is_empty()
                            && info
                                .access
                                .allows_download_attempt(cfg.enable_entitlement_detector)
                        {
                            request_download_options(&http, &cfg, &target.uid).unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        let selected = vec![true; options.len()];
                        Ok(InspectedAsset::Sketchfab {
                            info,
                            options,
                            selected,
                        })
                    }
                    Provider::Fab => {
                        let listing = inspect_listing(&http, &cfg, Some(&mut sess), &target.uid)?;
                        let selected = vec![true; listing.formats.len()];
                        Ok(InspectedAsset::Fab { listing, selected })
                    }
                }
            })()
            .map_err(|e| format!("{e:#}"));

            let _ = tx.send(WorkerEvent::Inspected {
                source_url,
                result: outcome,
            });
            ctx.request_repaint();
        });
    }

    fn start_download(&mut self, ctx: egui::Context, use_existing_selection: bool) {
        let raw_url = self.url_input.trim().to_string();
        let parsed_opt = if !raw_url.is_empty() {
            match parse_model_url(&raw_url) {
                Ok(t) => Some(t),
                Err(e) => {
                    if !use_existing_selection {
                        self.error_banner = Some(e.to_string());
                        return;
                    }
                    None
                }
            }
        } else if !use_existing_selection {
            self.error_banner = Some(self.tr(
                "ابتدا لینک مدل Sketchfab یا Fab را وارد کنید.",
                "Please paste a Sketchfab or Fab model link first.",
            ));
            return;
        } else {
            None
        };

        // Never reuse stale inspected data if URL changed!
        let can_reuse = use_existing_selection
            && self.inspected.is_some()
            && match (&parsed_opt, &self.inspected_url) {
                (Some(t), Some(u)) => u == &t.canonical_url,
                (None, Some(_)) => true,
                _ => false,
            };

        // Actionable pre-flight guidance if account is missing
        if let Some(ref target) = parsed_opt {
            match target.provider {
                Provider::Sketchfab if self.config.sketchfab_api_token.trim().is_empty() => {
                    self.error_banner = Some(self.tr(
                        "برای دانلود از Sketchfab ابتدا توکن API خود را در بخش «اکانت‌ها» وارد کنید.",
                        "Sketchfab requires your API Token. Open the Accounts tab to configure it.",
                    ));
                    return;
                }
                Provider::Fab if !self.epic_session.is_logged_in() => {
                    self.error_banner = Some(self.tr(
                        "برای دانلود از Fab ابتدا در بخش «اکانت‌ها» وارد اکانت Epic Games شوید.",
                        "Fab requires Epic Games login. Open the Accounts tab to sign in.",
                    ));
                    return;
                }
                _ => {}
            }
        }

        self.error_banner = None;
        self.last_report = None;
        self.busy = true;
        self.busy_label = self.tr("در حال دانلود...", "Downloading...");
        self.reset_telemetry();
        self.progress = 0.02;
        self.status_line = self.tr("شروع دانلود...", "Starting download...");
        self.cancel_flag.store(false, Ordering::Relaxed);
        let _ = self.config.save();

        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let existing = if can_reuse {
            self.inspected.clone()
        } else {
            None
        };
        let existing_url = self.inspected_url.clone();
        let cancel = Arc::clone(&self.cancel_flag);
        let tx = self.tx.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let send_prog = |frac: f32, msg: &str, done: u64, total: u64| {
                let _ = tx.send(WorkerEvent::Progress {
                    fraction: frac,
                    status: msg.to_string(),
                    bytes_done: done,
                    bytes_total: total,
                });
                ctx.request_repaint();
            };

            let result = (|| -> Result<(
                Provider,
                String,
                String,
                PathBuf,
                Vec<String>,
                IntegrityReport,
                Option<InspectedAsset>,
            )> {
                let (asset, source_url) = if let Some(ready) = existing {
                    let u = parsed_opt
                        .as_ref()
                        .map(|t| t.canonical_url.clone())
                        .or(existing_url)
                        .unwrap_or_default();
                    (ready, u)
                } else {
                    let target =
                        parsed_opt.ok_or_else(|| anyhow::anyhow!("No model URL provided"))?;
                    send_prog(
                        0.04,
                        &format!("Resolving {} model {}...", target.provider.label(), target.uid),
                        0,
                        0,
                    );
                    let resolved = match target.provider {
                        Provider::Sketchfab => {
                            let info = inspect_model(&http, &cfg, &target.uid)?;
                            if let PreDownloadVerdict::BlockEarly(reason) = info
                                .access
                                .evaluate_pre_download(cfg.enable_entitlement_detector, &info.name)
                            {
                                anyhow::bail!("{reason}");
                            }
                            let options = request_download_options(&http, &cfg, &target.uid)?;
                            let selected = vec![true; options.len()];
                            InspectedAsset::Sketchfab {
                                info,
                                options,
                                selected,
                            }
                        }
                        Provider::Fab => {
                            let listing =
                                inspect_listing(&http, &cfg, Some(&mut sess), &target.uid)?;
                            let selected = vec![true; listing.formats.len()];
                            InspectedAsset::Fab { listing, selected }
                        }
                    };
                    (resolved, target.canonical_url)
                };

                match &asset {
                    InspectedAsset::Sketchfab {
                        info,
                        options,
                        selected,
                    } => {
                        if let PreDownloadVerdict::BlockEarly(reason) = info
                            .access
                            .evaluate_pre_download(cfg.enable_entitlement_detector, &info.name)
                        {
                            anyhow::bail!("{reason}");
                        }
                        let live_opts;
                        let chosen_opts: Vec<&SketchfabDownloadOption> = if options.is_empty() {
                            live_opts = request_download_options(&http, &cfg, &info.uid)?;
                            live_opts.iter().collect()
                        } else {
                            options
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| selected.get(*i).copied().unwrap_or(true))
                                .map(|(_, o)| o)
                                .collect()
                        };

                        if chosen_opts.is_empty() {
                            anyhow::bail!("Select at least one Sketchfab format to download.");
                        }

                        let slug = sanitize_windows_folder_name(&info.name, &info.uid);
                        let model_root = cfg.download_dir.join("Sketchfab").join(&slug);
                        std::fs::create_dir_all(&model_root)?;

                        let chosen_codes: Vec<String> =
                            chosen_opts.iter().map(|o| o.format_code.clone()).collect();
                        let total = chosen_opts.len() as f32;
                        for (idx, opt) in chosen_opts.iter().enumerate() {
                            let base = (idx as f32 / total) * 0.88;
                            let span = 0.88 / total;
                            let fmt_code = opt.format_code.clone();
                            download_option_to_disk(
                                &http,
                                opt,
                                &model_root,
                                &slug,
                                &cancel,
                                |done, tot| {
                                    let frac = if tot > 0 {
                                        (done as f32 / tot as f32).clamp(0.0, 1.0)
                                    } else {
                                        0.5
                                    };
                                    send_prog(
                                        base + span * frac,
                                        &format!(
                                            "[Sketchfab:{}] {:.1} / {:.1} MB",
                                            fmt_code,
                                            done as f64 / 1_048_576.0,
                                            tot as f64 / 1_048_576.0
                                        ),
                                        done,
                                        tot,
                                    );
                                },
                            )?;
                        }

                        send_prog(
                            0.92,
                            "Extracting & verifying 3D model + texture paths...",
                            0,
                            0,
                        );
                        let report = extract_and_verify_model_package(
                            &model_root,
                            cfg.auto_extract_archives,
                            cfg.keep_archives,
                            cfg.auto_fix_textures,
                        )?;
                        Ok((
                            Provider::Sketchfab,
                            info.name.clone(),
                            source_url,
                            model_root,
                            chosen_codes,
                            report,
                            Some(asset),
                        ))
                    }
                    InspectedAsset::Fab { listing, selected } => {
                        let chosen_codes: Vec<String> = listing
                            .formats
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| selected.get(*i).copied().unwrap_or(true))
                            .map(|(_, f)| f.code.clone())
                            .collect();

                        if chosen_codes.is_empty() {
                            anyhow::bail!("Select at least one Fab format to download.");
                        }

                        let slug = sanitize_windows_folder_name(&listing.title, &listing.uid);
                        let model_root = cfg.download_dir.join("Fab").join(&slug);
                        std::fs::create_dir_all(&model_root)?;

                        download_fab_formats(
                            &http,
                            &cfg,
                            &mut sess,
                            listing,
                            &chosen_codes,
                            &model_root,
                            &cancel,
                            |frac, msg| {
                                send_prog(frac * 0.88, msg, 0, 0);
                            },
                        )?;

                        send_prog(
                            0.92,
                            "Extracting archives & fixing texture/buffer paths...",
                            0,
                            0,
                        );
                        let report = extract_and_verify_model_package(
                            &model_root,
                            cfg.auto_extract_archives,
                            cfg.keep_archives,
                            cfg.auto_fix_textures,
                        )?;
                        Ok((
                            Provider::Fab,
                            listing.title.clone(),
                            source_url,
                            model_root,
                            chosen_codes,
                            report,
                            Some(asset),
                        ))
                    }
                }
            })()
            .map_err(|e| format!("{e:#}"));

            let _ = tx.send(WorkerEvent::DownloadFinished(result));
            ctx.request_repaint();
        });
    }

    fn start_verify_sketchfab(&mut self, ctx: egui::Context) {
        self.config.sanitize();
        let _ = self.config.save();
        if self.config.sketchfab_api_token.is_empty() {
            self.sf_verify_msg = Some((false, "Token is empty.".to_string()));
            return;
        }
        self.error_banner = None;
        self.busy = true;
        self.busy_label = self.tr("در حال بررسی توکن Sketchfab...", "Verifying Sketchfab token...");
        self.sf_verify_msg = None;
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let http = HttpClient::new();
            let res = verify_sketchfab_token(&http, &cfg).map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::SketchfabVerified(res));
            ctx.request_repaint();
        });
    }

    fn start_epic_login(&mut self, ctx: egui::Context) {
        let raw = self.epic_code_input.trim().to_string();
        if raw.is_empty() {
            self.epic_verify_msg = Some((
                false,
                "Paste the authorizationCode or JSON from Epic login page first.".to_string(),
            ));
            return;
        }
        self.error_banner = None;
        self.busy = true;
        self.busy_label = self.tr("در حال ورود به Epic Games...", "Signing in to Epic Games...");
        self.epic_verify_msg = None;
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let http = HttpClient::new();
            let res =
                login_with_authorization_code(&http, &cfg, &raw).map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::EpicLoggedIn(res));
            ctx.request_repaint();
        });
    }

    fn start_verify_epic(&mut self, ctx: egui::Context) {
        self.error_banner = None;
        self.busy = true;
        self.busy_label = self.tr("در حال بررسی اتصال Epic Games...", "Verifying Epic Games session...");
        self.epic_verify_msg = None;
        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let tx = self.tx.clone();
        thread::spawn(move || {
            let http = HttpClient::new();
            let res = sess
                .verify_session_live(&http, &cfg)
                .map(|()| sess)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::EpicVerified(res));
            ctx.request_repaint();
        });
    }

    fn start_local_verify(&mut self, ctx: egui::Context, folder: PathBuf) {
        if !folder.is_dir() {
            self.error_banner = Some(format!(
                "Folder does not exist: {}",
                folder.display()
            ));
            return;
        }
        self.error_banner = None;
        self.busy = true;
        self.busy_label = self.tr("در حال بررسی و تعمیر تکسچرها...", "Checking & fixing 3D model textures...");
        self.progress = 0.25;
        let extract = self.verify_extract_zips;
        let keep = self.verify_keep_zips;
        let fix = self.verify_fix_paths;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let res = extract_and_verify_model_package(&folder, extract, keep, fix)
                .map(|report| (folder, report))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::LocalVerifyFinished(res));
            ctx.request_repaint();
        });
    }
}

impl eframe::App for DownloaderApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker_events();

        // ─── LEFT SIDEBAR NAVIGATION ───────────────────────────────────────
        egui::SidePanel::left("main_sidebar")
            .exact_width(232.0)
            .resizable(false)
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(12.0, 14.0)),
            )
            .show(ctx, |ui| {
                self.render_sidebar(ui);
            });

        // ─── SLIM BOTTOM STATUS BAR ────────────────────────────────────────
        egui::TopBottomPanel::bottom("bottom_status_bar")
            .exact_height(38.0)
            .frame(
                egui::Frame::none()
                    .fill(BG_SIDEBAR)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .inner_margin(Margin::symmetric(16.0, 6.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if self.busy {
                        ui.spinner();
                        let cancel_lbl = self.tr("لغو", "Cancel");
                        if danger_button(ui, &cancel_lbl, true).clicked() {
                            self.cancel_flag.store(true, Ordering::Relaxed);
                            self.status_line = self.tr("در حال لغو...", "Cancelling...");
                        }
                        ui.add(
                            egui::ProgressBar::new(self.progress)
                                .desired_width(170.0)
                                .show_percentage(),
                        );
                    } else {
                        status_dot(ui, SUCCESS, 10.0);
                    }
                    ui.label(
                        RichText::new(&self.status_line)
                            .size(12.0)
                            .color(TEXT_SECONDARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.speed_bps > 0.0 && self.busy {
                            ui.label(
                                RichText::new(format!("{:.2} MB/s", self.speed_bps / 1_048_576.0))
                                    .size(11.5)
                                    .color(ACCENT_HOVER)
                                    .strong(),
                            );
                        }
                        ui.label(
                            RichText::new(concat!("v", env!("CARGO_PKG_VERSION")))
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                    });
                });
            });

        // ─── MAIN CONTENT CANVAS ───────────────────────────────────────────
        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(BG_CANVAS)
                    .inner_margin(Margin::symmetric(24.0, 20.0)),
            )
            .show(ctx, |ui| {
                // Toast notification
                if let Some(toast) = self.toast.clone() {
                    let (fg, bg, border, icon) = match toast.level {
                        LogLevel::Success => (SUCCESS, SUCCESS_BG, SUCCESS_BORDER, Icon::Check),
                        LogLevel::Warning => (WARNING, WARNING_BG, WARNING_BORDER, Icon::Warning),
                        LogLevel::Error => (DANGER, DANGER_BG, DANGER_BORDER, Icon::Close),
                        LogLevel::Info => (ACCENT_HOVER, ACCENT_SOFT, ACCENT, Icon::Globe),
                    };
                    card_tinted(ui, bg, border, 10.0, |ui| {
                        ui.horizontal(|ui| {
                            draw_icon(ui, icon, 16.0, fg);
                            ui.label(RichText::new(&toast.message).size(12.5).color(TEXT_PRIMARY));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("X").clicked() {
                                    self.toast = None;
                                }
                            });
                        });
                    });
                    ui.add_space(10.0);
                }

                // Persistent dismissible error banner
                if let Some(err) = self.error_banner.clone() {
                    card_tinted(ui, DANGER_BG, DANGER_BORDER, 12.0, |ui| {
                        ui.horizontal(|ui| {
                            draw_icon(ui, Icon::Warning, 18.0, DANGER);
                            ui.vertical(|ui| {
                                ui.label(bold_text(
                                    self.tr("خطا", "Error"),
                                    13.0,
                                    Color32::from_rgb(255, 195, 195),
                                    self.persian_font_ready,
                                ));
                                ui.label(
                                    RichText::new(&err)
                                        .size(12.5)
                                        .color(Color32::from_rgb(255, 220, 220)),
                                );
                            });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("X").clicked() {
                                    self.error_banner = None;
                                }
                            });
                        });
                    });
                    ui.add_space(10.0);
                }

                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Download => self.render_download_page(ui, ctx),
                        Page::Accounts => self.render_accounts_page(ui, ctx),
                        Page::Verifier => self.render_verifier_page(ui, ctx),
                        Page::History => self.render_history_page(ui, ctx),
                        Page::Settings => self.render_settings_page(ui),
                        Page::Logs => self.render_logs_page(ui),
                    });
            });
    }
}

impl DownloaderApp {
    fn render_sidebar(&mut self, ui: &mut egui::Ui) {
        // Brand Logo Header
        ui.horizontal(|ui| {
            let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), egui::Sense::hover());
            ui.painter()
                .rect_filled(logo_rect, Rounding::same(9.0), ACCENT_SOFT);
            ui.painter().rect_stroke(
                logo_rect,
                Rounding::same(9.0),
                Stroke::new(1.0_f32, ACCENT),
            );
            paint_icon(ui.painter(), logo_rect.shrink(6.0), Icon::Cube, ACCENT_HOVER);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(bold_text(
                    "AssetVault 3D",
                    16.0,
                    TEXT_PRIMARY,
                    self.persian_font_ready,
                ));
                ui.label(
                    RichText::new("Sketchfab & Fab")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            });
        });

        ui.add_space(18.0);
        ui.label(
            RichText::new(self.tr("بخش‌ها", "WORKSPACE"))
                .size(10.5)
                .color(TEXT_MUTED)
                .strong(),
        );
        ui.add_space(6.0);

        let nav_items = [
            (Page::Download, Icon::Download, self.tr("دانلود مدل", "Download")),
            (Page::Accounts, Icon::User, self.tr("اکانت‌ها و ورود", "Accounts")),
            (Page::Verifier, Icon::Wrench, self.tr("بررسی تکسچر", "Texture Fixer")),
            (Page::History, Icon::History, self.tr("تاریخچه دانلود", "History")),
            (Page::Settings, Icon::Settings, self.tr("تنظیمات", "Settings")),
            (Page::Logs, Icon::Terminal, self.tr("گزارش و لاگ", "Activity Log")),
        ];

        for (target_page, icon, label) in nav_items {
            let active = self.page == target_page;
            let count_badge = match target_page {
                Page::History if !self.history.entries.is_empty() => {
                    Some(self.history.entries.len().to_string())
                }
                Page::Logs if !self.logs.is_empty() => Some(self.logs.len().to_string()),
                _ => None,
            };

            let desired = Vec2::new(ui.available_width(), 38.0);
            let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());

            let fill = if active {
                ACCENT_SOFT
            } else if resp.hovered() {
                BG_HOVER
            } else {
                Color32::TRANSPARENT
            };
            let stroke = if active {
                Stroke::new(1.0_f32, Color32::from_rgb(42, 82, 152))
            } else {
                Stroke::NONE
            };
            ui.painter().rect(rect, Rounding::same(8.0), fill, stroke);

            if active {
                let bar = egui::Rect::from_min_size(
                    egui::pos2(rect.left() + 2.0, rect.top() + 8.0),
                    Vec2::new(3.0, rect.height() - 16.0),
                );
                ui.painter().rect_filled(bar, Rounding::same(2.0), ACCENT_HOVER);
            }

            let fg = if active {
                TEXT_PRIMARY
            } else if resp.hovered() {
                TEXT_PRIMARY
            } else {
                TEXT_SECONDARY
            };
            let icon_rect = egui::Rect::from_center_size(
                egui::pos2(rect.left() + 22.0, rect.center().y),
                Vec2::splat(17.0),
            );
            paint_icon(
                ui.painter(),
                icon_rect,
                icon,
                if active { ACCENT_HOVER } else { TEXT_MUTED },
            );

            ui.painter().text(
                egui::pos2(rect.left() + 40.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &label,
                egui::FontId::proportional(13.2),
                fg,
            );

            if let Some(cnt) = count_badge {
                let pill_rect = egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 22.0, rect.center().y),
                    Vec2::new(26.0, 18.0),
                );
                ui.painter()
                    .rect_filled(pill_rect, Rounding::same(9.0), BG_ELEVATED);
                ui.painter().text(
                    pill_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    cnt,
                    egui::FontId::proportional(10.5),
                    TEXT_SECONDARY,
                );
            }

            if resp.clicked() {
                self.page = target_page;
            }
            ui.add_space(2.0);
        }

        // Push footer to bottom
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            // Language switch pill
            if self.persian_font_ready {
                ui.horizontal(|ui| {
                    let fa_sel = self.config.language == UiLanguage::Persian;
                    let en_sel = !fa_sel;
                    let w = (ui.available_width() - 6.0) * 0.5;
                    if ui
                        .add(
                            egui::Button::new(RichText::new(shape_persian_visual("فارسی")).size(12.0).color(if fa_sel { Color32::WHITE } else { TEXT_SECONDARY }))
                                .fill(if fa_sel { ACCENT } else { BG_ELEVATED })
                                .min_size(Vec2::new(w, 28.0)),
                        )
                        .clicked()
                    {
                        self.config.language = UiLanguage::Persian;
                        let _ = self.config.save();
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("EN").size(12.0).color(if en_sel { Color32::WHITE } else { TEXT_SECONDARY }))
                                .fill(if en_sel { ACCENT } else { BG_ELEVATED })
                                .min_size(Vec2::new(w, 28.0)),
                        )
                        .clicked()
                    {
                        self.config.language = UiLanguage::English;
                        let _ = self.config.save();
                    }
                });
                ui.add_space(8.0);
            }

            // Live Account Connection Status Card in sidebar footer
            card_tinted(ui, BG_CARD, BORDER_SUBTLE, 10.0, |ui| {
                let sf_ok = !self.config.sketchfab_api_token.trim().is_empty();
                let fab_ok = self.epic_session.is_logged_in();

                ui.horizontal(|ui| {
                    status_dot(ui, if fab_ok { SUCCESS } else { WARNING }, 8.0);
                    ui.label(
                        RichText::new(if fab_ok {
                            format!("Fab: {}", self.epic_session.display_name)
                        } else {
                            "Fab: Not connected".to_string()
                        })
                        .size(11.5)
                        .color(if fab_ok { TEXT_PRIMARY } else { TEXT_MUTED }),
                    );
                });
                ui.horizontal(|ui| {
                    status_dot(ui, if sf_ok { SUCCESS } else { WARNING }, 8.0);
                    ui.label(
                        RichText::new(if sf_ok {
                            if let Some(ref a) = self.sf_account {
                                format!("SF: @{}", a.username)
                            } else {
                                "Sketchfab: Token set".to_string()
                            }
                        } else {
                            "Sketchfab: No token".to_string()
                        })
                        .size(11.5)
                        .color(if sf_ok { TEXT_PRIMARY } else { TEXT_MUTED }),
                    );
                });
            });
            ui.add_space(6.0);
        });
    }

    fn render_page_header(&self, ui: &mut egui::Ui, title_fa: &str, title_en: &str, sub_fa: &str, sub_en: &str) {
        ui.label(bold_text(
            self.tr(title_fa, title_en),
            23.0,
            TEXT_PRIMARY,
            self.persian_font_ready,
        ));
        ui.add_space(2.0);
        ui.label(
            RichText::new(self.tr(sub_fa, sub_en))
                .size(13.0)
                .color(TEXT_SECONDARY),
        );
        ui.add_space(16.0);
    }

    // ─── PAGE 1: DOWNLOAD ──────────────────────────────────────────────────
    fn render_download_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.render_page_header(
            ui,
            "دانلود مدل سه‌بعدی",
            "Download 3D Model",
            "لینک مدل Sketchfab یا Fab را قرار دهید تا تمام فرمت‌ها و تکسچرها کامل دانلود و بررسی شوند.",
            "Paste a Sketchfab or Fab model link to fetch supported formats, textures, and auto-verify paths.",
        );

        // Friendly onboarding banner if neither account is configured
        if !self.epic_session.is_logged_in() && self.config.sketchfab_api_token.trim().is_empty() {
            card_tinted(ui, WARNING_BG, WARNING_BORDER, 14.0, |ui| {
                ui.horizontal(|ui| {
                    draw_icon(ui, Icon::Warning, 20.0, WARNING);
                    ui.vertical(|ui| {
                        ui.label(bold_text(
                            self.tr("هنوز هیچ اکانتی متصل نشده است", "No accounts configured yet"),
                            13.5,
                            Color32::from_rgb(254, 226, 160),
                            self.persian_font_ready,
                        ));
                        ui.label(
                            RichText::new(self.tr(
                                "برای دانلود مدل‌ها، توکن Sketchfab یا ورود Epic Games (Fab) را تنظیم کنید.",
                                "Connect your Sketchfab API token or Epic Games account (Fab) to start downloading.",
                            ))
                            .size(12.2)
                            .color(Color32::from_rgb(245, 212, 150)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let go_lbl = self.tr("رفتن به اکانت‌ها", "Go to Accounts");
                        if secondary_button(ui, &go_lbl, true, Vec2::new(130.0, 32.0)).clicked() {
                            self.page = Page::Accounts;
                        }
                    });
                });
            });
            ui.add_space(12.0);
        }

        // Main URL Input Card
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(bold_text(
                    self.tr("لینک مدل", "Model URL"),
                    14.0,
                    TEXT_PRIMARY,
                    self.persian_font_ready,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let trimmed = self.url_input.trim();
                    if !trimmed.is_empty() {
                        match parse_model_url(trimmed) {
                            Ok(t) => match t.provider {
                                Provider::Sketchfab => badge(
                                    ui,
                                    "SKETCHFAB DETECTED",
                                    SKETCHFAB_COLOR,
                                    SKETCHFAB_BG,
                                    SKETCHFAB_COLOR,
                                ),
                                Provider::Fab => {
                                    badge(ui, "FAB DETECTED", FAB_COLOR, FAB_BG, FAB_COLOR)
                                }
                            },
                            Err(_) => badge(
                                ui,
                                "INVALID LINK",
                                WARNING,
                                WARNING_BG,
                                WARNING_BORDER,
                            ),
                        }
                    } else {
                        badge(
                            ui,
                            "SKETCHFAB / FAB",
                            TEXT_MUTED,
                            BG_INPUT,
                            BORDER_SUBTLE,
                        );
                    }
                });
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let text_w = (ui.available_width() - 150.0).max(200.0);
                let resp = ui.add_sized(
                    [text_w, 38.0],
                    egui::TextEdit::singleline(&mut self.url_input)
                        .margin(Margin::symmetric(12.0, 9.0))
                        .hint_text("https://sketchfab.com/3d-models/...   |   https://www.fab.com/listings/..."),
                );
                if resp.lost_focus()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    && !self.busy
                {
                    self.start_download(ctx.clone(), false);
                }

                let paste_lbl = self.tr("جایگذاری", "Paste");
                if secondary_button(ui, &paste_lbl, !self.busy, Vec2::new(92.0, 38.0)).clicked() {
                    if let Some(clip) = self.read_clipboard() {
                        self.url_input = clip;
                        self.error_banner = None;
                    }
                }
                if secondary_button(ui, "X", !self.url_input.is_empty() && !self.busy, Vec2::new(38.0, 38.0)).clicked() {
                    self.url_input.clear();
                    self.inspected = None;
                    self.inspected_url = None;
                    self.error_banner = None;
                }
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                let dl_lbl = self.tr(
                    "شروع دانلود کامل",
                    "Download Complete Model",
                );
                if success_button(ui, &dl_lbl, !self.busy, Vec2::new(220.0, 40.0), self.persian_font_ready).clicked() {
                    self.start_download(ctx.clone(), false);
                }

                let inspect_lbl = self.tr(
                    "بررسی و انتخاب فرمت‌ها",
                    "Inspect & Pick Formats",
                );
                if primary_button(ui, &inspect_lbl, !self.busy, Vec2::new(190.0, 40.0), self.persian_font_ready).clicked() {
                    self.start_inspect(ctx.clone());
                }

                if let Some(ref dir) = self.last_output_dir {
                    let open_lbl = self.tr("باز کردن پوشه", "Open Folder");
                    if secondary_button(ui, &open_lbl, true, Vec2::new(125.0, 40.0)).clicked() {
                        let _ = open::that(dir);
                    }
                }
            });
        });

        // Active Download Progress Card
        if self.busy {
            ui.add_space(14.0);
            card_tinted(ui, ACCENT_SOFT, ACCENT, 16.0, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(bold_text(
                        &self.busy_label,
                        14.0,
                        TEXT_PRIMARY,
                        self.persian_font_ready,
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cancel_lbl = self.tr("لغو دانلود", "Cancel");
                        if danger_button(ui, &cancel_lbl, true).clicked() {
                            self.cancel_flag.store(true, Ordering::Relaxed);
                            self.status_line = self.tr("در حال لغو...", "Cancelling...");
                        }
                        if self.speed_bps > 0.0 {
                            ui.label(
                                RichText::new(format!("{:.2} MB/s", self.speed_bps / 1_048_576.0))
                                    .size(12.5)
                                    .color(ACCENT_HOVER)
                                    .strong(),
                            );
                        }
                    });
                });
                ui.add_space(8.0);
                ui.add(
                    egui::ProgressBar::new(self.progress)
                        .desired_height(14.0)
                        .show_percentage(),
                );
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&self.status_line).size(12.0).color(TEXT_SECONDARY));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(started) = self.download_started_at {
                            ui.label(
                                RichText::new(format!("{}s", started.elapsed().as_secs()))
                                    .size(11.5)
                                    .color(TEXT_MUTED),
                            );
                        }
                        if self.bytes_total > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "{:.1} / {:.1} MB",
                                    self.bytes_done as f64 / 1_048_576.0,
                                    self.bytes_total as f64 / 1_048_576.0
                                ))
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                            );
                        }
                    });
                });
            });
        }

        // Inspected Model & Format Picker Card
        if self.inspected.is_some() {
            ui.add_space(14.0);
            self.render_inspected_card(ui, ctx);
        }

        // Integrity Report Card
        if let Some(report) = self.last_report.clone() {
            ui.add_space(14.0);
            let out_dir = self.last_output_dir.clone();
            self.render_integrity_dashboard(ui, &report, out_dir.as_ref());
        }

        // Empty State Feature Highlights
        if self.inspected.is_none() && self.last_report.is_none() && !self.busy {
            ui.add_space(18.0);
            let has_bold = self.persian_font_ready;
            ui.columns(3, |cols| {
                card(&mut cols[0], |ui| {
                    ui.set_min_height(112.0);
                    draw_icon(ui, Icon::Globe, 20.0, SKETCHFAB_COLOR);
                    ui.add_space(6.0);
                    ui.label(bold_text("Sketchfab & Fab", 14.0, TEXT_PRIMARY, has_bold));
                    ui.add_space(4.0);
                    self.tr_wrapped(
                        ui,
                        "پشتیبانی از دانلود رسمی مدل‌های رایگان و مدل‌های اکانت شما.",
                        "Official downloads for free models and items owned in your library.",
                        28,
                        TEXT_SECONDARY,
                        12.0,
                    );
                });
                card(&mut cols[1], |ui| {
                    ui.set_min_height(112.0);
                    draw_icon(ui, Icon::Wrench, 20.0, SUCCESS);
                    ui.add_space(6.0);
                    ui.label(bold_text(
                        self.tr("تعمیر خودکار تکسچر", "Auto Texture Fixer"),
                        14.0,
                        TEXT_PRIMARY,
                        has_bold,
                    ));
                    ui.add_space(4.0);
                    self.tr_wrapped(
                        ui,
                        "استخراج ZIP و اصلاح مسیر تکسچر در glTF و GLB و OBJ و FBX.",
                        "Auto-extracts archives and repairs paths in glTF, GLB, OBJ/MTL & FBX.",
                        28,
                        TEXT_SECONDARY,
                        12.0,
                    );
                });
                card(&mut cols[2], |ui| {
                    ui.set_min_height(112.0);
                    draw_icon(ui, Icon::Shield, 20.0, FAB_COLOR);
                    ui.add_space(6.0);
                    ui.label(bold_text(
                        self.tr("ماژول لایسنس مستقل", "Modular Access Check"),
                        14.0,
                        TEXT_PRIMARY,
                        has_bold,
                    ));
                    ui.add_space(4.0);
                    self.tr_wrapped(
                        ui,
                        "تشخیص رایگان یا پولی در entitlement.rs است و قابل خاموش شدن.",
                        "Free/paid detection lives isolated in entitlement.rs and is optional.",
                        28,
                        TEXT_SECONDARY,
                        12.0,
                    );
                });
            });
        }
    }

    fn render_inspected_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut trigger_selected_download = false;
        let detector_on = self.config.enable_entitlement_detector;
        let has_bold = self.persian_font_ready;
        let lbl_all = self.tr("انتخاب همه", "Select All");
        let lbl_none = self.tr("هیچ‌کدام", "Select None");
        let lbl_dl_sel = self.tr("دانلود فرمت‌های انتخاب‌شده", "Download Selected Formats");

        if let Some(ref mut asset) = self.inspected {
            card(ui, |ui| match asset {
                InspectedAsset::Sketchfab {
                    info,
                    options,
                    selected,
                } => {
                    ui.horizontal(|ui| {
                        badge(ui, "SKETCHFAB", SKETCHFAB_COLOR, SKETCHFAB_BG, SKETCHFAB_COLOR);
                        render_access_badge(ui, info.access.kind, &info.access.price_or_access_label);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !info.viewer_url.is_empty() && ui.small_button("Open Web").clicked() {
                                let _ = open::that(&info.viewer_url);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(bold_text(&info.name, 18.0, TEXT_PRIMARY, has_bold));
                    ui.label(
                        RichText::new(format!(
                            "by {}  •  {}  •  {} faces  •  {} verts",
                            info.author,
                            info.access.license_label,
                            info.face_count,
                            info.vertex_count
                        ))
                        .size(12.2)
                        .color(TEXT_SECONDARY),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);

                    if !info.access.allows_download_attempt(detector_on) {
                        card_tinted(ui, DANGER_BG, DANGER_BORDER, 10.0, |ui| {
                            ui.label(
                                RichText::new("This Sketchfab model is marked non-downloadable (Viewer Only) by its author.")
                                    .size(12.5)
                                    .color(Color32::from_rgb(255, 190, 190)),
                            );
                        });
                    } else if options.is_empty() {
                        ui.label(
                            RichText::new("Preview archives (add your Sketchfab API Token in Accounts to fetch signed download URLs):")
                                .size(12.5)
                                .color(WARNING),
                        );
                        ui.add_space(6.0);
                        for prev in &info.archives_preview {
                            card_tinted(ui, BG_INPUT, BORDER_SUBTLE, 8.0, |ui| {
                                ui.horizontal(|ui| {
                                    badge(ui, &prev.format_code.to_ascii_uppercase(), SKETCHFAB_COLOR, SKETCHFAB_BG, SKETCHFAB_COLOR);
                                    ui.label(
                                        RichText::new(format!("{:.2} MB", prev.size_bytes as f64 / 1_048_576.0))
                                            .size(12.5)
                                            .color(TEXT_PRIMARY),
                                    );
                                });
                            });
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(bold_text("Available Formats", 13.5, TEXT_PRIMARY, has_bold));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if secondary_button(ui, &lbl_none, true, Vec2::new(80.0, 26.0)).clicked() {
                                    selected.fill(false);
                                }
                                if secondary_button(ui, &lbl_all, true, Vec2::new(80.0, 26.0)).clicked() {
                                    selected.fill(true);
                                }
                            });
                        });
                        ui.add_space(6.0);
                        for (i, opt) in options.iter().enumerate() {
                            if let Some(sel) = selected.get_mut(i) {
                                let fill = if *sel { ACCENT_SOFT } else { BG_INPUT };
                                let border = if *sel { ACCENT } else { BORDER_SUBTLE };
                                card_tinted(ui, fill, border, 9.0, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.checkbox(sel, "");
                                        badge(
                                            ui,
                                            &opt.format_code.to_ascii_uppercase(),
                                            SKETCHFAB_COLOR,
                                            SKETCHFAB_BG,
                                            SKETCHFAB_COLOR,
                                        );
                                        ui.label(
                                            RichText::new(opt.display_label())
                                                .size(12.8)
                                                .color(TEXT_PRIMARY),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                            }
                        }
                        ui.add_space(8.0);
                        if success_button(ui, &lbl_dl_sel, !self.busy, Vec2::new(230.0, 38.0), has_bold).clicked() {
                            trigger_selected_download = true;
                        }
                    }
                }
                InspectedAsset::Fab { listing, selected } => {
                    ui.horizontal(|ui| {
                        badge(ui, "FAB", FAB_COLOR, FAB_BG, FAB_COLOR);
                        render_access_badge(ui, listing.access.kind, &listing.access.price_or_access_label);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Open on fab.com").clicked() {
                                let _ = open::that(&listing.page_url);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.label(bold_text(&listing.title, 18.0, TEXT_PRIMARY, has_bold));
                    ui.label(
                        RichText::new(format!("by {}  •  {}", listing.seller, listing.access.license_label))
                            .size(12.2)
                            .color(TEXT_SECONDARY),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(8.0);

                    ui.horizontal(|ui| {
                        ui.label(bold_text("Supported Formats", 13.5, TEXT_PRIMARY, has_bold));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if secondary_button(ui, &lbl_none, true, Vec2::new(80.0, 26.0)).clicked() {
                                selected.fill(false);
                            }
                            if secondary_button(ui, &lbl_all, true, Vec2::new(80.0, 26.0)).clicked() {
                                selected.fill(true);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    for (i, fmt) in listing.formats.iter().enumerate() {
                        if let Some(sel) = selected.get_mut(i) {
                            let fill = if *sel { ACCENT_SOFT } else { BG_INPUT };
                            let border = if *sel { ACCENT } else { BORDER_SUBTLE };
                            card_tinted(ui, fill, border, 9.0, |ui| {
                                ui.horizontal(|ui| {
                                    ui.checkbox(sel, "");
                                    badge(
                                        ui,
                                        &fmt.code.to_ascii_uppercase(),
                                        FAB_COLOR,
                                        FAB_BG,
                                        FAB_COLOR,
                                    );
                                    ui.label(
                                        RichText::new(fmt.display_summary())
                                            .size(12.8)
                                            .color(TEXT_PRIMARY),
                                    );
                                    if let Some(ref ferr) = fmt.fetch_error {
                                        badge(ui, ferr, WARNING, WARNING_BG, WARNING_BORDER);
                                    }
                                });
                            });
                            ui.add_space(4.0);
                        }
                    }
                    ui.add_space(8.0);
                    if success_button(ui, &lbl_dl_sel, !self.busy, Vec2::new(230.0, 38.0), has_bold).clicked() {
                        trigger_selected_download = true;
                    }
                }
            });
        }

        if trigger_selected_download {
            self.start_download(ctx.clone(), true);
        }
    }

    fn render_integrity_dashboard(
        &mut self,
        ui: &mut egui::Ui,
        report: &IntegrityReport,
        out_dir: Option<&PathBuf>,
    ) {
        let healthy = report.is_completely_healthy();
        let (accent, bg, border, title_fa, title_en) = if healthy {
            (
                SUCCESS,
                SUCCESS_BG,
                SUCCESS_BORDER,
                "بررسی یکپارچگی مدل و تکسچرها: کامل و بدون نقص",
                "Model & Texture Integrity Verified — Zero Missing Files",
            )
        } else {
            (
                WARNING,
                WARNING_BG,
                WARNING_BORDER,
                "بررسی انجام شد — برخی فایل‌های ارجاعی در آرشیو نبودند",
                "Integrity Check Complete — Some Referenced Files Missing",
            )
        };

        card_tinted(ui, bg, border, 16.0, |ui| {
            ui.horizontal(|ui| {
                draw_icon(
                    ui,
                    if healthy { Icon::Check } else { Icon::Warning },
                    20.0,
                    accent,
                );
                ui.label(bold_text(
                    self.tr(title_fa, title_en),
                    14.5,
                    TEXT_PRIMARY,
                    self.persian_font_ready,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(dir) = out_dir {
                        let open_lbl = self.tr("باز کردن پوشه", "Open Folder");
                        if secondary_button(ui, &open_lbl, true, Vec2::new(115.0, 28.0)).clicked() {
                            let _ = open::that(dir);
                        }
                    }
                    let log_lbl = self.tr("مشاهده لاگ", "View Log");
                    if secondary_button(ui, &log_lbl, true, Vec2::new(90.0, 28.0)).clicked() {
                        self.page = Page::Logs;
                    }
                });
            });

            ui.add_space(12.0);
            let gap = 10.0;
            let stat_w = ((ui.available_width() - gap * 3.0) / 4.0).max(90.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                stat_tile(ui, stat_w, &self.tr("مدل‌ها", "Models"), &report.models_checked.to_string(), TEXT_PRIMARY, self.persian_font_ready);
                stat_tile(ui, stat_w, &self.tr("سالم", "Intact Refs"), &report.references_intact.to_string(), SUCCESS, self.persian_font_ready);
                stat_tile(ui, stat_w, &self.tr("اصلاح‌شده", "Auto-Fixed"), &report.references_fixed.to_string(), ACCENT_HOVER, self.persian_font_ready);
                stat_tile(
                    ui,
                    stat_w,
                    &self.tr("ناموجود", "Missing"),
                    &report.references_missing.to_string(),
                    if report.references_missing == 0 { SUCCESS } else { WARNING },
                    self.persian_font_ready,
                );
            });

            if !report.missing_items.is_empty() {
                ui.add_space(10.0);
                for miss in report.missing_items.iter().take(12) {
                    ui.label(
                        RichText::new(format!("• {miss}"))
                            .size(12.0)
                            .color(Color32::from_rgb(255, 210, 150)),
                    );
                }
            }
        });
    }

    // ─── PAGE 2: ACCOUNTS ──────────────────────────────────────────────────
    fn render_accounts_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.render_page_header(
            ui,
            "اکانت‌ها و ورود",
            "Accounts & Authentication",
            "اکانت Sketchfab و Epic Games (Fab) را اینجا متصل و تست کنید.",
            "Connect and verify your Sketchfab API Token and Epic Games (Fab) session.",
        );

        // Sketchfab Account Card
        card(ui, |ui| {
            let sf_has_token = !self.config.sketchfab_api_token.trim().is_empty();
            ui.horizontal(|ui| {
                draw_icon(ui, Icon::Globe, 20.0, SKETCHFAB_COLOR);
                ui.label(bold_text("Sketchfab API Token", 16.0, TEXT_PRIMARY, self.persian_font_ready));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.sf_account.is_some() {
                        badge(ui, "VERIFIED", SUCCESS, SUCCESS_BG, SUCCESS_BORDER);
                    } else if sf_has_token {
                        badge(ui, "TOKEN SAVED", ACCENT_HOVER, ACCENT_SOFT, ACCENT);
                    } else {
                        badge(ui, "NOT CONNECTED", WARNING, WARNING_BG, WARNING_BORDER);
                    }
                });
            });
            ui.add_space(6.0);
            self.tr_wrapped(
                ui,
                "وارد صفحه تنظیمات Sketchfab شوید، توکن 32 کاراکتری را کپی کرده و اینجا جایگذاری کنید و دکمه تست را بزنید.",
                "Open Sketchfab Account Settings, copy your 32-character API Token, paste it below, and click Test Token.",
                78,
                TEXT_SECONDARY,
                12.5,
            );
            ui.add_space(10.0);

            ui.horizontal(|ui| {
                let w = (ui.available_width() - 190.0).max(220.0);
                let resp = ui.add_sized(
                    [w, 34.0],
                    egui::TextEdit::singleline(&mut self.config.sketchfab_api_token)
                        .password(!self.show_sf_token)
                        .margin(Margin::symmetric(10.0, 7.0))
                        .hint_text("32-char Personal API Token"),
                );
                if resp.changed() {
                    self.sf_account = None;
                }
                let paste_lbl = self.tr("جایگذاری", "Paste");
                if secondary_button(ui, &paste_lbl, true, Vec2::new(84.0, 34.0)).clicked() {
                    if let Some(clip) = self.read_clipboard() {
                        self.config.sketchfab_api_token = clip;
                        self.config.sanitize();
                        let _ = self.config.save();
                        self.sf_account = None;
                    }
                }
                let eye_lbl = if self.show_sf_token {
                    self.tr("مخفی", "Hide")
                } else {
                    self.tr("نمایش", "Show")
                };
                if secondary_button(ui, &eye_lbl, true, Vec2::new(72.0, 34.0)).clicked() {
                    self.show_sf_token = !self.show_sf_token;
                }
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let test_lbl = self.tr("تست و ذخیره توکن", "Save & Test Token");
                if primary_button(ui, &test_lbl, !self.busy && sf_has_token, Vec2::new(165.0, 34.0), self.persian_font_ready).clicked() {
                    self.start_verify_sketchfab(ctx.clone());
                }
                let open_lbl = self.tr("دریافت توکن از سایت", "Get Token on Sketchfab");
                if secondary_button(ui, &open_lbl, true, Vec2::new(175.0, 34.0)).clicked() {
                    let _ = open::that("https://sketchfab.com/settings/password");
                }
                if sf_has_token {
                    let clear_lbl = self.tr("حذف توکن", "Remove");
                    if danger_button(ui, &clear_lbl, !self.busy).clicked() {
                        self.config.sketchfab_api_token.clear();
                        self.sf_account = None;
                        self.sf_verify_msg = None;
                        let _ = self.config.save();
                    }
                }
            });

            if let Some((ok, ref msg)) = self.sf_verify_msg {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(msg)
                        .size(12.2)
                        .color(if ok { SUCCESS } else { DANGER }),
                );
            }
        });

        ui.add_space(14.0);

        // Fab / Epic Games OAuth Card
        card(ui, |ui| {
            let logged = self.epic_session.is_logged_in();
            ui.horizontal(|ui| {
                draw_icon(ui, Icon::Cube, 20.0, FAB_COLOR);
                ui.label(bold_text("Fab — Epic Games Account", 16.0, TEXT_PRIMARY, self.persian_font_ready));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if logged {
                        badge(ui, "CONNECTED", SUCCESS, SUCCESS_BG, SUCCESS_BORDER);
                    } else {
                        badge(ui, "NOT CONNECTED", WARNING, WARNING_BG, WARNING_BORDER);
                    }
                });
            });
            ui.add_space(6.0);

            if logged {
                card_tinted(ui, SUCCESS_BG, SUCCESS_BORDER, 12.0, |ui| {
                    ui.horizontal(|ui| {
                        draw_icon(ui, Icon::Check, 18.0, SUCCESS);
                        ui.vertical(|ui| {
                            ui.label(bold_text(&self.epic_session.display_name, 14.0, TEXT_PRIMARY, self.persian_font_ready));
                            ui.label(
                                RichText::new(format!("Account ID: {}", self.epic_session.account_id))
                                    .size(11.8)
                                    .color(TEXT_SECONDARY),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let out_lbl = self.tr("خروج", "Sign Out");
                            if danger_button(ui, &out_lbl, !self.busy).clicked() {
                                let _ = EpicSession::clear();
                                self.epic_session = EpicSession::default();
                                self.epic_verify_msg = None;
                            }
                            let ver_lbl = self.tr("بررسی اتصال", "Verify Session");
                            if secondary_button(ui, &ver_lbl, !self.busy, Vec2::new(120.0, 30.0)).clicked() {
                                self.start_verify_epic(ctx.clone());
                            }
                        });
                    });
                });
            } else {
                self.tr_wrapped(
                    ui,
                    "ابتدا دکمه ۱ را بزنید تا صفحه ورود Epic باز شود. سپس مقدار authorizationCode یا کل متن JSON نمایش داده شده را کپی کرده و در کادر زیر قرار دهید.",
                    "Step 1: Open Epic Games login in your browser. Step 2: Copy the returned authorizationCode (or full JSON) and paste it below.",
                    78,
                    TEXT_SECONDARY,
                    12.5,
                );
                ui.add_space(10.0);

                ui.horizontal(|ui| {
                    let step1_lbl = self.tr("باز کردن صفحه ورود Epic (مرحله 1)", "1. Open Epic Login");
                    if secondary_button(ui, &step1_lbl, true, Vec2::new(225.0, 34.0)).clicked() {
                        let _ = open::that(epic_login_url());
                    }
                });

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 265.0).max(200.0);
                    ui.add_sized(
                        [w, 34.0],
                        egui::TextEdit::singleline(&mut self.epic_code_input)
                            .margin(Margin::symmetric(10.0, 7.0))
                            .hint_text("Paste authorizationCode or full JSON"),
                    );
                    let paste_lbl = self.tr("جایگذاری", "Paste");
                    if secondary_button(ui, &paste_lbl, !self.busy, Vec2::new(84.0, 34.0)).clicked() {
                        if let Some(clip) = self.read_clipboard() {
                            self.epic_code_input = clip;
                        }
                    }
                    let step2_lbl = self.tr("تایید ورود (مرحله 2)", "2. Complete Login");
                    if primary_button(ui, &step2_lbl, !self.busy, Vec2::new(155.0, 34.0), self.persian_font_ready).clicked() {
                        self.start_epic_login(ctx.clone());
                    }
                });
            }

            if let Some((ok, ref msg)) = self.epic_verify_msg {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(msg)
                        .size(12.2)
                        .color(if ok { SUCCESS } else { DANGER }),
                );
            }
        });
    }

    // ─── PAGE 3: STANDALONE TEXTURE VERIFIER ───────────────────────────────
    fn render_verifier_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.render_page_header(
            ui,
            "بررسی و تعمیر تکسچرها",
            "Texture & Model Verifier",
            "هر پوشه مدل محلی (glTF / GLB / OBJ+MTL / FBX) را اسکن و مسیرهای خراب تکسچر را خودکار اصلاح کنید.",
            "Scan any local model folder (glTF, GLB, OBJ/MTL, FBX + UDIM) to extract archives and repair broken paths.",
        );

        card(ui, |ui| {
            ui.label(bold_text(
                self.tr("پوشه هدف", "Target Folder"),
                14.0,
                TEXT_PRIMARY,
                self.persian_font_ready,
            ));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 210.0).max(220.0);
                ui.add_sized(
                    [w, 34.0],
                    egui::TextEdit::singleline(&mut self.verify_folder_input)
                        .margin(Margin::symmetric(10.0, 7.0))
                        .hint_text(r"C:\Users\...\Downloads\3DModels\MyModel"),
                );
                let browse_lbl = self.tr("انتخاب پوشه...", "Browse...");
                if secondary_button(ui, &browse_lbl, !self.busy, Vec2::new(115.0, 34.0)).clicked() {
                    if let Some(picked) = rfd::FileDialog::new().pick_folder() {
                        self.verify_folder_input = picked.to_string_lossy().into_owned();
                    }
                }
                let open_lbl = self.tr("باز کردن", "Open");
                if secondary_button(ui, &open_lbl, true, Vec2::new(78.0, 34.0)).clicked() {
                    let p = PathBuf::from(&self.verify_folder_input);
                    let _ = open::that(&p);
                }
            });

            ui.add_space(10.0);
            let lbl_ex = self.tr("استخراج فایل‌های ZIP داخل پوشه", "Extract ZIP archives inside folder");
            let lbl_kp = self.tr("نگهداری فایل ZIP اصلی", "Keep original ZIP archives");
            let lbl_fx = self.tr("اصلاح خودکار مسیر نسبی تکسچرها و بافرها", "Auto-repair relative texture and buffer paths");
            ui.checkbox(&mut self.verify_extract_zips, lbl_ex);
            ui.checkbox(&mut self.verify_keep_zips, lbl_kp);
            ui.checkbox(&mut self.verify_fix_paths, lbl_fx);

            ui.add_space(12.0);
            let run_lbl = self.tr("شروع اسکن و تعمیر", "Scan & Repair Folder");
            if primary_button(ui, &run_lbl, !self.busy, Vec2::new(200.0, 38.0), self.persian_font_ready).clicked() {
                let target = PathBuf::from(self.verify_folder_input.trim());
                self.start_local_verify(ctx.clone(), target);
            }
        });

        if let Some((dir, report)) = self.verify_report.clone() {
            ui.add_space(14.0);
            self.render_integrity_dashboard(ui, &report, Some(&dir));
            if !report.details.is_empty() {
                ui.add_space(10.0);
                card(ui, |ui| {
                    ui.label(bold_text(
                        self.tr("جزئیات عملیات", "Verification Details"),
                        13.5,
                        TEXT_PRIMARY,
                        self.persian_font_ready,
                    ));
                    ui.add_space(6.0);
                    for d in report.details.iter().take(40) {
                        ui.label(RichText::new(format!("• {d}")).size(12.0).color(TEXT_SECONDARY));
                    }
                });
            }
        }
    }

    // ─── PAGE 4: HISTORY ───────────────────────────────────────────────────
    fn render_history_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.render_page_header(
            ui,
            "تاریخچه دانلودها",
            "Download History",
            "تمام مدل‌های دانلودشده به همراه وضعیت تکسچرها و دسترسی سریع به پوشه.",
            "All completed downloads with integrity status and quick actions.",
        );

        ui.horizontal(|ui| {
            let w = (ui.available_width() - 140.0).max(180.0);
            ui.add_sized(
                [w, 32.0],
                egui::TextEdit::singleline(&mut self.history_filter)
                    .margin(Margin::symmetric(10.0, 6.0))
                    .hint_text("Search history..."),
            );
            let clear_lbl = self.tr("پاک کردن همه", "Clear All");
            if danger_button(ui, &clear_lbl, !self.history.entries.is_empty()).clicked() {
                self.history.clear();
            }
        });
        ui.add_space(12.0);

        if self.history.entries.is_empty() {
            card(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(18.0);
                    draw_icon(ui, Icon::History, 28.0, TEXT_MUTED);
                    ui.add_space(8.0);
                    ui.label(bold_text(
                        self.tr("تاریخچه خالی است", "No downloads yet"),
                        15.0,
                        TEXT_PRIMARY,
                        self.persian_font_ready,
                    ));
                    ui.label(
                        RichText::new(self.tr(
                            "بعد از اولین دانلود، مدل‌ها اینجا نمایش داده می‌شوند.",
                            "Downloaded models will appear here automatically.",
                        ))
                        .size(12.5)
                        .color(TEXT_MUTED),
                    );
                    ui.add_space(18.0);
                });
            });
            return;
        }

        let needle = self.history_filter.trim().to_ascii_lowercase();
        let mut remove_idx = None;
        let mut redownload_url = None;
        let mut copy_url = None;
        let mut reverify_dir = None;

        for (idx, entry) in self.history.entries.iter().enumerate() {
            if !needle.is_empty()
                && !entry.title.to_ascii_lowercase().contains(&needle)
                && !entry.source_url.to_ascii_lowercase().contains(&needle)
            {
                continue;
            }
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    match entry.provider {
                        Provider::Sketchfab => badge(ui, "SKETCHFAB", SKETCHFAB_COLOR, SKETCHFAB_BG, SKETCHFAB_COLOR),
                        Provider::Fab => badge(ui, "FAB", FAB_COLOR, FAB_BG, FAB_COLOR),
                    }
                    if entry.missing_count == 0 {
                        badge(ui, "OK", SUCCESS, SUCCESS_BG, SUCCESS_BORDER);
                    } else {
                        badge(
                            ui,
                            &format!("{} MISSING", entry.missing_count),
                            WARNING,
                            WARNING_BG,
                            WARNING_BORDER,
                        );
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(entry.formatted_age())
                                .size(11.5)
                                .color(TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(6.0);
                ui.label(bold_text(&entry.title, 15.0, TEXT_PRIMARY, self.persian_font_ready));
                ui.horizontal(|ui| {
                    for f in &entry.formats {
                        badge(ui, &f.to_ascii_uppercase(), TEXT_SECONDARY, BG_INPUT, BORDER_SUBTLE);
                    }
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new(entry.output_dir.display().to_string())
                        .size(11.5)
                        .color(TEXT_MUTED),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if secondary_button(ui, &self.tr("باز کردن پوشه", "Open Folder"), true, Vec2::new(105.0, 28.0)).clicked() {
                        let _ = open::that(&entry.output_dir);
                    }
                    if secondary_button(ui, &self.tr("بررسی مجدد", "Re-verify"), !self.busy, Vec2::new(90.0, 28.0)).clicked() {
                        reverify_dir = Some(entry.output_dir.clone());
                    }
                    if secondary_button(ui, &self.tr("کپی لینک", "Copy URL"), true, Vec2::new(82.0, 28.0)).clicked() {
                        copy_url = Some(entry.source_url.clone());
                    }
                    if secondary_button(ui, &self.tr("دانلود مجدد", "Re-download"), !self.busy, Vec2::new(100.0, 28.0)).clicked() {
                        redownload_url = Some(entry.source_url.clone());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("X").clicked() {
                            remove_idx = Some(idx);
                        }
                    });
                });
            });
            ui.add_space(8.0);
        }

        if let Some(i) = remove_idx {
            self.history.remove_at(i);
        }
        if let Some(u) = copy_url {
            self.write_clipboard(&u, "لینک مدل کپی شد.", "Model URL copied.");
        }
        if let Some(dir) = reverify_dir {
            self.verify_folder_input = dir.to_string_lossy().into_owned();
            self.page = Page::Verifier;
            self.start_local_verify(ctx.clone(), dir);
        }
        if let Some(u) = redownload_url {
            self.url_input = u;
            self.page = Page::Download;
            self.start_inspect(ctx.clone());
        }
    }

    // ─── PAGE 5: SETTINGS ──────────────────────────────────────────────────
    fn render_settings_page(&mut self, ui: &mut egui::Ui) {
        self.render_page_header(
            ui,
            "تنظیمات برنامه",
            "Settings",
            "مسیر ذخیره، تنظیمات خودکارسازی تکسچر، ماژول لایسنس و گزینه‌های پیشرفته.",
            "Download location, archive & texture automation, standalone entitlement module, and advanced hosts.",
        );

        let mut changed = false;

        // 1. Download location card
        card(ui, |ui| {
            ui.label(bold_text(
                self.tr("مسیر ذخیره فایل‌ها", "Download Location"),
                15.0,
                TEXT_PRIMARY,
                self.persian_font_ready,
            ));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 210.0).max(200.0);
                let mut path_str = self.config.download_dir.to_string_lossy().into_owned();
                if ui
                    .add_sized(
                        [w, 34.0],
                        egui::TextEdit::singleline(&mut path_str).margin(Margin::symmetric(10.0, 7.0)),
                    )
                    .changed()
                {
                    self.config.download_dir = PathBuf::from(path_str);
                    changed = true;
                }
                let browse_lbl = self.tr("انتخاب...", "Browse...");
                if secondary_button(ui, &browse_lbl, true, Vec2::new(105.0, 34.0)).clicked() {
                    if let Some(picked) = rfd::FileDialog::new().pick_folder() {
                        self.config.download_dir = picked;
                        changed = true;
                    }
                }
                let open_lbl = self.tr("باز کردن", "Open");
                if secondary_button(ui, &open_lbl, true, Vec2::new(84.0, 34.0)).clicked() {
                    let _ = std::fs::create_dir_all(&self.config.download_dir);
                    let _ = open::that(&self.config.download_dir);
                }
            });
        });

        ui.add_space(12.0);

        // 2. Automation & Texture Fixer card
        card(ui, |ui| {
            ui.label(bold_text(
                self.tr("آرشیو و تعمیر خودکار تکسچرها", "Packaging & Texture Automation"),
                15.0,
                TEXT_PRIMARY,
                self.persian_font_ready,
            ));
            ui.add_space(8.0);
            let lbl_extract = self.tr(
                "استخراج خودکار فایل‌های فشرده (.zip) پس از دانلود",
                "Automatically extract downloaded .zip archives",
            );
            let lbl_extra = self.tr(
                "دانلود خودکار پک تکسچرهای جانبی (additional-files) در Fab",
                "Automatically include Fab 'additional-files' companion texture packs",
            );
            let lbl_fix = self.tr(
                "بررسی و اصلاح خودکار مسیر نسبی تکسچرها و بافرها (glTF / GLB / OBJ+MTL / FBX)",
                "Verify & auto-fix relative texture/buffer paths (glTF, GLB, OBJ/MTL, FBX + UDIM)",
            );
            let lbl_keep = self.tr(
                "نگهداری فایل .zip خام پس از استخراج",
                "Keep raw .zip archive after extraction",
            );
            changed |= ui
                .checkbox(&mut self.config.auto_extract_archives, lbl_extract)
                .changed();
            changed |= ui
                .checkbox(&mut self.config.include_fab_additional_files, lbl_extra)
                .changed();
            changed |= ui
                .checkbox(&mut self.config.auto_fix_textures, lbl_fix)
                .changed();
            changed |= ui
                .checkbox(&mut self.config.keep_archives, lbl_keep)
                .changed();
        });

        ui.add_space(12.0);

        // 3. Standalone Free/Paid/License Module card
        card(ui, |ui| {
            ui.horizontal(|ui| {
                draw_icon(ui, Icon::Shield, 18.0, FAB_COLOR);
                ui.label(bold_text(
                    self.tr("ماژول مستقل تشخیص رایگان / پولی / لایسنس", "Standalone Entitlement Detector"),
                    15.0,
                    TEXT_PRIMARY,
                    self.persian_font_ready,
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if cfg!(feature = "entitlement-detector") {
                        badge(ui, "FEATURE ENABLED", SUCCESS, SUCCESS_BG, SUCCESS_BORDER);
                    } else {
                        badge(ui, "COMPILED OUT", WARNING, WARNING_BG, WARNING_BORDER);
                    }
                });
            });
            ui.add_space(6.0);
            let lbl_det = self.tr(
                "فعال‌سازی بررسی پیش از دانلود در فایل مستقل src/entitlement.rs",
                "Enable pre-download free/paid/license detection (src/entitlement.rs)",
            );
            changed |= ui
                .checkbox(&mut self.config.enable_entitlement_detector, lbl_det)
                .changed();
            self.tr_wrapped(
                ui,
                "در صورت غیرفعال کردن، وضعیت مدل به صورت نامشخص در نظر گرفته می‌شود و برنامه بدون خطا ادامه می‌دهد.",
                "When disabled, status defaults to Unknown and requests pass straight through without blocking.",
                76,
                TEXT_MUTED,
                11.8,
            );
        });

        ui.add_space(12.0);

        // 4. Performance & Unreal Preferences
        card(ui, |ui| {
            ui.label(bold_text(
                self.tr("سرعت دانلود و تنظیمات Unreal", "Performance & Unreal Engine"),
                15.0,
                TEXT_PRIMARY,
                self.persian_font_ready,
            ));
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(self.tr("تعداد دانلود همزمان چانک‌ها (Fab UE):", "Parallel manifest chunks:"))
                        .color(TEXT_SECONDARY),
                );
                changed |= ui
                    .add(egui::Slider::new(&mut self.config.parallel_chunks, 1..=16))
                    .changed();
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(self.tr("نسخه ترجیحی Unreal Engine:", "Preferred UE version:"))
                        .color(TEXT_SECONDARY),
                );
                changed |= ui
                    .add_sized(
                        [160.0, 30.0],
                        egui::TextEdit::singleline(&mut self.config.preferred_ue_version)
                            .hint_text("e.g. UE_5.5 (empty = latest)"),
                    )
                    .changed();
            });
        });

        ui.add_space(12.0);

        // 5. Advanced API Endpoints
        card(ui, |ui| {
            egui::CollapsingHeader::new(bold_text(
                self.tr("آدرس سرورهای API (پیشرفته)", "Advanced API Hosts"),
                14.0,
                TEXT_PRIMARY,
                self.persian_font_ready,
            ))
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("Sketchfab API Base").size(12.0).color(TEXT_MUTED));
                changed |= ui
                    .add_sized([ui.available_width(), 30.0], egui::TextEdit::singleline(&mut self.config.sketchfab_api_base))
                    .changed();
                ui.label(RichText::new("Fab Host").size(12.0).color(TEXT_MUTED));
                changed |= ui
                    .add_sized([ui.available_width(), 30.0], egui::TextEdit::singleline(&mut self.config.fab_host))
                    .changed();
                ui.label(RichText::new("Epic OAuth Host").size(12.0).color(TEXT_MUTED));
                changed |= ui
                    .add_sized([ui.available_width(), 30.0], egui::TextEdit::singleline(&mut self.config.epic_oauth_host))
                    .changed();
                ui.add_space(6.0);
                if secondary_button(ui, "Reset Hosts to Default", true, Vec2::new(165.0, 28.0)).clicked() {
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

    // ─── PAGE 6: ACTIVITY LOG ──────────────────────────────────────────────
    fn render_logs_page(&mut self, ui: &mut egui::Ui) {
        self.render_page_header(
            ui,
            "گزارش و لاگ عملیات",
            "Activity & Integrity Log",
            "تمامی رویدادهای شبکه، بررسی لایسنس، دانلود و تعمیر تکسچرها.",
            "Live stream of API, download, extraction, and texture verification events.",
        );

        ui.horizontal(|ui| {
            let filters = [
                (None, "All"),
                (Some(LogLevel::Info), "Info"),
                (Some(LogLevel::Success), "Success"),
                (Some(LogLevel::Warning), "Warning"),
                (Some(LogLevel::Error), "Error"),
            ];
            for (lvl, name) in filters {
                let active = self.log_filter == lvl;
                if ui
                    .add(
                        egui::Button::new(RichText::new(name).size(12.0).color(if active { Color32::WHITE } else { TEXT_SECONDARY }))
                            .fill(if active { ACCENT } else { BG_ELEVATED })
                            .min_size(Vec2::new(68.0, 28.0)),
                    )
                    .clicked()
                {
                    self.log_filter = lvl;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if danger_button(ui, &self.tr("پاک کردن", "Clear"), !self.logs.is_empty()).clicked() {
                    self.logs.clear();
                }
                if secondary_button(ui, &self.tr("کپی همه", "Copy All"), !self.logs.is_empty(), Vec2::new(84.0, 28.0)).clicked() {
                    let dump: String = self
                        .logs
                        .iter()
                        .map(|l| format!("[{}] {:?}: {}", l.timestamp, l.level, l.text))
                        .collect::<Vec<_>>()
                        .join("\n");
                    self.write_clipboard(&dump, "لاگ کپی شد.", "Logs copied to clipboard.");
                }
            });
        });

        ui.add_space(12.0);
        card_tinted(ui, BG_INPUT, BORDER_SUBTLE, 12.0, |ui| {
            egui::ScrollArea::vertical()
                .max_height(460.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let mut shown = 0usize;
                    for entry in &self.logs {
                        if let Some(f) = self.log_filter {
                            if entry.level != f {
                                continue;
                            }
                        }
                        shown += 1;
                        let color = match entry.level {
                            LogLevel::Info => TEXT_SECONDARY,
                            LogLevel::Success => SUCCESS,
                            LogLevel::Warning => WARNING,
                            LogLevel::Error => DANGER,
                        };
                        ui.horizontal(|ui| {
                            ui.monospace(RichText::new(&entry.timestamp).size(11.5).color(TEXT_MUTED));
                            ui.monospace(RichText::new(&entry.text).size(12.0).color(color));
                        });
                    }
                    if shown == 0 {
                        ui.label(RichText::new("No log entries match this filter.").color(TEXT_MUTED));
                    }
                });
        });
    }
}

fn render_access_badge(ui: &mut egui::Ui, kind: AccessKind, label: &str) {
    let upper = label.to_ascii_uppercase();
    match kind {
        AccessKind::FreeDownloadable => badge(ui, &upper, SUCCESS, SUCCESS_BG, SUCCESS_BORDER),
        AccessKind::PaidListing => badge(ui, &upper, WARNING, WARNING_BG, WARNING_BORDER),
        AccessKind::RestrictedViewerOnly => badge(ui, &upper, DANGER, DANGER_BG, DANGER_BORDER),
        AccessKind::Unknown => badge(ui, &upper, TEXT_SECONDARY, BG_INPUT, BORDER_SUBTLE),
    }
}

fn stat_tile(ui: &mut egui::Ui, width: f32, label: &str, value: &str, val_color: Color32, has_bold: bool) {
    ui.allocate_ui(Vec2::new(width, 64.0), |ui| {
        card_tinted(ui, BG_INPUT, BORDER_SUBTLE, 10.0, |ui| {
            ui.vertical(|ui| {
                ui.label(bold_text(value, 20.0, val_color, has_bold));
                ui.label(RichText::new(label).size(11.5).color(TEXT_MUTED));
            });
        });
    });
}
