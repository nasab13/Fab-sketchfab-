use crate::endpoints::{AppConfig, UiLanguage};
use crate::entitlement::PreDownloadVerdict;
use crate::epic_auth::{epic_login_url, login_with_authorization_code, EpicSession};
use crate::fab::{download_fab_formats, inspect_listing, FabListingInfo};
use crate::http_client::HttpClient;
use crate::integrity::{extract_and_verify_model_package, IntegrityReport};
use crate::persian::{configure_unicode_fonts, shape_persian_visual};
use crate::sketchfab::{
    download_option_to_disk, inspect_model, request_download_options, SketchfabDownloadOption,
    SketchfabModelInfo,
};
use crate::url_parser::{parse_model_url, sanitize_windows_folder_name, Provider};
use anyhow::Result;
use eframe::egui::{self, Color32, RichText};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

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
    },
    Inspected(Result<InspectedAsset, String>),
    EpicLoggedIn(Result<EpicSession, String>),
    DownloadFinished(
        Result<
            (
                PathBuf,
                IntegrityReport,
                String,
                Option<InspectedAsset>,
            ),
            String,
        >,
    ),
}

pub struct DownloaderApp {
    config: AppConfig,
    epic_session: EpicSession,
    persian_font_ready: bool,

    url_input: String,
    epic_code_input: String,
    show_sf_token: bool,
    show_settings: bool,

    inspected: Option<InspectedAsset>,
    busy: bool,
    progress: f32,
    status_line: String,
    error_banner: Option<String>,
    last_output_dir: Option<PathBuf>,
    last_report: Option<IntegrityReport>,
    logs: Vec<String>,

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
        setup_dark_visuals(&cc.egui_ctx);

        let epic_session = EpicSession::load();
        let (tx, rx) = mpsc::channel();

        Self {
            config,
            epic_session,
            persian_font_ready,
            url_input: String::new(),
            epic_code_input: String::new(),
            show_sf_token: false,
            show_settings: false,
            inspected: None,
            busy: false,
            progress: 0.0,
            status_line: "Ready".to_string(),
            error_banner: None,
            last_output_dir: None,
            last_report: None,
            logs: Vec::new(),
            cancel_flag: Arc::new(AtomicBool::new(false)),
            rx,
            tx,
        }
    }

    fn tr(&self, fa: &str, en: &str) -> String {
        match self.config.language {
            UiLanguage::Persian if self.persian_font_ready => shape_persian_visual(fa),
            _ => en.to_string(),
        }
    }

    fn push_log(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.logs.push(s);
        if self.logs.len() > 250 {
            self.logs.drain(0..50);
        }
    }

    fn poll_worker_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::Progress { fraction, status } => {
                    self.progress = fraction.clamp(0.0, 1.0);
                    self.status_line = status;
                }
                WorkerEvent::Inspected(res) => {
                    self.busy = false;
                    self.progress = 0.0;
                    match res {
                        Ok(asset) => {
                            let summary = match &asset {
                                InspectedAsset::Sketchfab { info, options, .. } => format!(
                                    "Sketchfab: '{}' by {} ({}) — {} downloadable format(s)",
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
                            self.push_log(summary);
                            self.inspected = Some(asset);
                        }
                        Err(err) => {
                            self.status_line = "Inspection failed".to_string();
                            self.push_log(format!("Error: {err}"));
                            self.error_banner = Some(err);
                        }
                    }
                }
                WorkerEvent::EpicLoggedIn(res) => {
                    self.busy = false;
                    match res {
                        Ok(sess) => {
                            self.push_log(format!(
                                "Signed in to Epic Games as {} ({})",
                                sess.display_name, sess.account_id
                            ));
                            self.status_line =
                                format!("Epic login OK: {}", sess.display_name);
                            self.epic_session = sess;
                            self.epic_code_input.clear();
                        }
                        Err(err) => {
                            self.push_log(format!("Epic login error: {err}"));
                            self.error_banner = Some(err);
                        }
                    }
                }
                WorkerEvent::DownloadFinished(res) => {
                    self.busy = false;
                    match res {
                        Ok((out_dir, report, title, updated_asset)) => {
                            self.progress = 1.0;
                            if let Some(asset) = updated_asset {
                                self.inspected = Some(asset);
                            }
                            let msg = format!(
                                "Completed '{}' -> {} ({})",
                                title,
                                out_dir.display(),
                                report.summary_line()
                            );
                            self.status_line = msg.clone();
                            self.push_log(msg);
                            for detail in &report.details {
                                self.push_log(format!("  + {detail}"));
                            }
                            for miss in &report.missing_items {
                                self.push_log(format!("  ! {miss}"));
                            }
                            self.last_output_dir = Some(out_dir);
                            self.last_report = Some(report);
                            // Reload Epic session in case token auto-refreshed on worker thread
                            self.epic_session = EpicSession::load();
                        }
                        Err(err) => {
                            self.progress = 0.0;
                            self.status_line = "Download stopped".to_string();
                            self.push_log(format!("Download error: {err}"));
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
            self.error_banner = Some("Please paste a Sketchfab or Fab model URL first.".into());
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
        self.busy = true;
        self.progress = 0.15;
        self.status_line = format!("Inspecting {} ({})...", target.provider.label(), target.uid);
        self.cancel_flag.store(false, Ordering::Relaxed);

        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let tx = self.tx.clone();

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

            let _ = tx.send(WorkerEvent::Inspected(outcome));
            ctx.request_repaint();
        });
    }

    /// Instant one-click download: if the current URL hasn't been inspected yet (or is different),
    /// resolves all formats automatically on the worker thread and downloads every selected/available
    /// format + companion textures + runs integrity verification!
    fn start_download(&mut self, ctx: egui::Context, use_existing_selection: bool) {
        let raw_url = self.url_input.trim().to_string();
        if raw_url.is_empty() && !use_existing_selection {
            self.error_banner = Some("Please paste a Sketchfab or Fab model link.".into());
            return;
        }

        let target_opt = if !raw_url.is_empty() {
            match parse_model_url(&raw_url) {
                Ok(t) => Some(t),
                Err(e) => {
                    self.error_banner = Some(e.to_string());
                    return;
                }
            }
        } else {
            None
        };

        self.error_banner = None;
        self.last_report = None;
        self.busy = true;
        self.progress = 0.02;
        self.status_line = "Starting download...".to_string();
        self.cancel_flag.store(false, Ordering::Relaxed);
        let _ = self.config.save();

        let cfg = self.config.clone();
        let mut sess = self.epic_session.clone();
        let existing = if use_existing_selection {
            self.inspected.clone()
        } else {
            None
        };
        let cancel = Arc::clone(&self.cancel_flag);
        let tx = self.tx.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let send_prog = |frac: f32, msg: &str| {
                let _ = tx.send(WorkerEvent::Progress {
                    fraction: frac,
                    status: msg.to_string(),
                });
                ctx.request_repaint();
            };

            let result = (|| -> Result<(PathBuf, IntegrityReport, String, Option<InspectedAsset>)> {
                // Step 1: Resolve asset & formats if not already inspected
                let asset = if let Some(ready) = existing {
                    ready
                } else {
                    let target = target_opt
                        .ok_or_else(|| anyhow::anyhow!("No model URL provided"))?;
                    send_prog(
                        0.04,
                        &format!("Resolving {} model {}...", target.provider.label(), target.uid),
                    );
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
                    }
                };

                // Step 2: Execute downloads for all chosen formats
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
                        // Refresh download links if options list was empty during anonymous inspect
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
                                    );
                                },
                            )?;
                        }

                        send_prog(0.92, "Extracting & verifying 3D model + texture paths...");
                        let report = extract_and_verify_model_package(
                            &model_root,
                            cfg.auto_extract_archives,
                            cfg.keep_archives,
                            cfg.auto_fix_textures,
                        )?;
                        Ok((model_root, report, info.name.clone(), Some(asset)))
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
                                send_prog(frac * 0.88, msg);
                            },
                        )?;

                        send_prog(
                            0.92,
                            "Extracting archives & fixing 3D model texture/buffer paths...",
                        );
                        let report = extract_and_verify_model_package(
                            &model_root,
                            cfg.auto_extract_archives,
                            cfg.keep_archives,
                            cfg.auto_fix_textures,
                        )?;
                        Ok((model_root, report, listing.title.clone(), Some(asset)))
                    }
                }
            })()
            .map_err(|e| format!("{e:#}"));

            let _ = tx.send(WorkerEvent::DownloadFinished(result));
            ctx.request_repaint();
        });
    }

    fn start_epic_login(&mut self, ctx: egui::Context) {
        let raw = self.epic_code_input.trim().to_string();
        if raw.is_empty() {
            self.error_banner =
                Some("Paste the authorizationCode from Epic Games login page first.".into());
            return;
        }
        self.error_banner = None;
        self.busy = true;
        self.status_line = "Exchanging Epic Games OAuth code...".to_string();
        let cfg = self.config.clone();
        let tx = self.tx.clone();

        thread::spawn(move || {
            let http = HttpClient::new();
            let res = login_with_authorization_code(&http, &cfg, &raw).map_err(|e| format!("{e:#}"));
            let _ = tx.send(WorkerEvent::EpicLoggedIn(res));
            ctx.request_repaint();
        });
    }
}

impl eframe::App for DownloaderApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker_events();

        egui::TopBottomPanel::top("top_header").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading(
                    RichText::new("Sketchfab & Fab 3D Downloader")
                        .strong()
                        .color(Color32::from_rgb(120, 200, 255)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if self.persian_font_ready {
                        let lang_btn = match self.config.language {
                            UiLanguage::Persian => "English",
                            UiLanguage::English => "فارسی",
                        };
                        let shaped_btn = shape_persian_visual(lang_btn);
                        if ui.button(shaped_btn).clicked() {
                            self.config.language = match self.config.language {
                                UiLanguage::Persian => UiLanguage::English,
                                UiLanguage::English => UiLanguage::Persian,
                            };
                            let _ = self.config.save();
                        }
                    }

                    let settings_label = self.tr("تنظیمات و اکانت‌ها", "Settings & Accounts");
                    if ui
                        .selectable_label(self.show_settings, format!("⚙ {settings_label}"))
                        .clicked()
                    {
                        self.show_settings = !self.show_settings;
                    }

                    // Auth badges
                    let fab_ok = self.epic_session.is_logged_in();
                    let sf_ok = !self.config.sketchfab_api_token.trim().is_empty();
                    ui.label(
                        RichText::new(if fab_ok {
                            format!("Fab: {}", self.epic_session.display_name)
                        } else {
                            "Fab: Not logged in".to_string()
                        })
                        .color(if fab_ok {
                            Color32::from_rgb(110, 230, 145)
                        } else {
                            Color32::from_rgb(220, 175, 95)
                        })
                        .small(),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(if sf_ok {
                            "Sketchfab: Token OK"
                        } else {
                            "Sketchfab: No Token"
                        })
                        .color(if sf_ok {
                            Color32::from_rgb(110, 230, 145)
                        } else {
                            Color32::from_rgb(220, 175, 95)
                        })
                        .small(),
                    );
                });
            });
            ui.add_space(6.0);
        });

        egui::TopBottomPanel::bottom("bottom_status").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if self.busy {
                    ui.spinner();
                    if ui
                        .button(
                            RichText::new(self.tr("لغو دانلود", "Cancel"))
                                .color(Color32::from_rgb(255, 120, 120)),
                        )
                        .clicked()
                    {
                        self.cancel_flag.store(true, Ordering::Relaxed);
                        self.status_line = "Cancelling...".to_string();
                    }
                }
                ui.add(
                    egui::ProgressBar::new(self.progress)
                        .show_percentage()
                        .desired_width(220.0),
                );
                ui.label(&self.status_line);
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Prompt user to expand Settings automatically if neither account is configured yet
                    if !self.epic_session.is_logged_in()
                        && self.config.sketchfab_api_token.trim().is_empty()
                    {
                        egui::Frame::group(ui.style())
                            .fill(Color32::from_rgb(42, 38, 28))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(self.tr(
                                            "برای دانلود مدل‌ها ابتدا توکن Sketchfab یا اکانت Epic (Fab) را در تنظیمات وارد کنید.",
                                            "Configure your Sketchfab API Token or Epic Games (Fab) login in Settings & Accounts to enable downloads.",
                                        ))
                                        .color(Color32::from_rgb(245, 210, 130)),
                                    );
                                    if ui
                                        .button(self.tr("باز کردن تنظیمات", "Open Settings"))
                                        .clicked()
                                    {
                                        self.show_settings = true;
                                    }
                                });
                            });
                        ui.add_space(8.0);
                    }

                    if self.show_settings {
                        self.render_settings_card(ui, ctx);
                        ui.add_space(10.0);
                    }

                    // Main URL input & 1-click download card
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.label(
                            RichText::new(self.tr(
                                "لینک مدل سه‌بعدی (Sketchfab یا Fab):",
                                "3D Model Link (sketchfab.com or fab.com):",
                            ))
                            .strong(),
                        );
                        ui.add_space(4.0);

                        ui.horizontal(|ui| {
                            let resp = ui.add_sized(
                                [ui.available_width() - 95.0, 28.0],
                                egui::TextEdit::singleline(&mut self.url_input).hint_text(
                                    "https://sketchfab.com/3d-models/...   |   https://www.fab.com/listings/...",
                                ),
                            );
                            if resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter))
                                && !self.busy
                            {
                                self.start_download(ctx.clone(), false);
                            }

                            if ui
                                .add_enabled(
                                    !self.busy,
                                    egui::Button::new(self.tr("جایگذاری", "Paste")),
                                )
                                .clicked()
                            {
                                // Attempt reading system clipboard via egui output or user paste;
                                // Note: winit clipboard can also be pasted with Ctrl+V directly.
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                            }
                        });

                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let dl_btn = egui::Button::new(
                                RichText::new(format!(
                                    "⬇  {}",
                                    self.tr(
                                        "شروع دانلود کامل (تمام فرمت‌ها + تکسچرها)",
                                        "Download Complete Model (All Formats + Textures)"
                                    )
                                ))
                                .strong()
                                .color(Color32::WHITE),
                            )
                            .fill(Color32::from_rgb(36, 128, 78))
                            .min_size(egui::vec2(260.0, 34.0));

                            if ui.add_enabled(!self.busy, dl_btn).clicked() {
                                self.start_download(ctx.clone(), false);
                            }

                            let inspect_btn = egui::Button::new(self.tr(
                                "بررسی و انتخاب فرمت‌ها",
                                "Inspect & Pick Formats",
                            ))
                            .min_size(egui::vec2(160.0, 34.0));

                            if ui.add_enabled(!self.busy, inspect_btn).clicked() {
                                self.start_inspect(ctx.clone());
                            }

                            if let Some(ref dir) = self.last_output_dir {
                                if ui
                                    .button(self.tr("باز کردن پوشه مدل", "Open Output Folder"))
                                    .clicked()
                                {
                                    let _ = open::that(dir);
                                }
                            }
                        });
                    });

                    if let Some(ref err) = self.error_banner.clone() {
                        ui.add_space(8.0);
                        egui::Frame::group(ui.style())
                            .fill(Color32::from_rgb(65, 24, 24))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!("Error: {err}"))
                                            .color(Color32::from_rgb(255, 180, 180)),
                                    );
                                    if ui.small_button("✖").clicked() {
                                        self.error_banner = None;
                                    }
                                });
                            });
                    }

                    // Inspected model & format picker card
                    if self.inspected.is_some() {
                        ui.add_space(10.0);
                        self.render_inspected_card(ui, ctx);
                    }

                    // Post-download 3D Integrity Report card
                    if let Some(ref report) = self.last_report {
                        ui.add_space(10.0);
                        self.render_integrity_card(ui, report);
                    }

                    // Activity Log
                    if !self.logs.is_empty() {
                        ui.add_space(10.0);
                        egui::CollapsingHeader::new(
                            self.tr("گزارش عملیات (Log)", "Activity & Integrity Log"),
                        )
                        .default_open(true)
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(150.0)
                                .stick_to_bottom(true)
                                .show(ui, |ui| {
                                    for line in &self.logs {
                                        ui.monospace(line);
                                    }
                                });
                        });
                    }
                });
        });
    }
}

impl DownloaderApp {
    fn render_settings_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.heading(self.tr("تنظیمات مسیر، اکانت‌ها و تعمیر تکسچر", "Accounts, Output & Texture Fixer"));
            ui.separator();

            // 1. Output Folder
            ui.horizontal(|ui| {
                ui.label(self.tr("پوشه ذخیره:", "Download Folder:"));
                let mut path_str = self.config.download_dir.to_string_lossy().into_owned();
                if ui
                    .add_sized([340.0, 24.0], egui::TextEdit::singleline(&mut path_str))
                    .changed()
                {
                    self.config.download_dir = PathBuf::from(path_str);
                }
                if ui.button(self.tr("انتخاب...", "Browse...")).clicked() {
                    if let Some(picked) = rfd::FileDialog::new().pick_folder() {
                        self.config.download_dir = picked;
                        let _ = self.config.save();
                    }
                }
                if ui.button(self.tr("باز کردن", "Open")).clicked() {
                    let _ = std::fs::create_dir_all(&self.config.download_dir);
                    let _ = open::that(&self.config.download_dir);
                }
            });

            ui.add_space(6.0);

            // 2. Sketchfab Personal API Token
            ui.horizontal(|ui| {
                ui.label("Sketchfab API Token:");
                ui.add_sized(
                    [280.0, 24.0],
                    egui::TextEdit::singleline(&mut self.config.sketchfab_api_token)
                        .password(!self.show_sf_token)
                        .hint_text("32-char API token from sketchfab.com/settings/password"),
                );
                if ui
                    .button(if self.show_sf_token { "Hide" } else { "Show" })
                    .clicked()
                {
                    self.show_sf_token = !self.show_sf_token;
                }
                if ui.button(self.tr("ذخیره", "Save")).clicked() {
                    self.config.sanitize();
                    let _ = self.config.save();
                    self.push_log("Saved Sketchfab API token.");
                }
                if ui.button("Get Token ↗").clicked() {
                    let _ = open::that("https://sketchfab.com/settings/password");
                }
            });

            ui.add_space(6.0);

            // 3. Epic Games (Fab.com) OAuth Login
            ui.horizontal(|ui| {
                ui.label("Fab (Epic Games):");
                if self.epic_session.is_logged_in() {
                    ui.label(
                        RichText::new(format!(
                            "Signed in as {} ({})",
                            self.epic_session.display_name, self.epic_session.account_id
                        ))
                        .color(Color32::from_rgb(115, 235, 150)),
                    );
                    if ui.button(self.tr("خروج", "Sign Out")).clicked() {
                        let _ = EpicSession::clear();
                        self.epic_session = EpicSession::default();
                    }
                } else {
                    if ui
                        .button(self.tr("۱. باز کردن صفحه ورود Epic", "1. Open Epic Login ↗"))
                        .clicked()
                    {
                        let _ = open::that(epic_login_url());
                    }
                    ui.add_sized(
                        [210.0, 24.0],
                        egui::TextEdit::singleline(&mut self.epic_code_input)
                            .hint_text("Paste authorizationCode or JSON"),
                    );
                    if ui
                        .add_enabled(
                            !self.busy,
                            egui::Button::new(self.tr("۲. تایید ورود", "2. Complete Login")),
                        )
                        .clicked()
                    {
                        self.start_epic_login(ctx.clone());
                    }
                }
            });

            ui.add_space(6.0);
            ui.separator();

            // 4. Integrity & Packaging checkboxes
            let lbl_extract = self.tr(
                "استخراج خودکار فایل‌های فشرده (.zip) پس از دانلود",
                "Automatically extract downloaded .zip archives",
            );
            let lbl_extra = self.tr(
                "دانلود خودکار پک تکسچرهای جانبی (additional-files) در Fab",
                "Automatically include Fab 'additional-files' companion texture packs",
            );
            let lbl_fix = self.tr(
                "بررسی و تعمیر خودکار مسیر نسبی تکسچرها و بافرها (glTF / GLB / OBJ+MTL / FBX + UDIM)",
                "Verify & auto-fix relative texture/buffer paths (glTF, GLB, OBJ/MTL, FBX + UDIM)",
            );
            let lbl_keep = self.tr(
                "نگهداری فایل .zip خام پس از استخراج",
                "Keep raw .zip archive after extraction",
            );
            let lbl_detector = self.tr(
                "فعال‌سازی ماژول مستقل تشخیص وضعیت رایگان / پولی پیش از دانلود",
                "Enable standalone Free / Paid / Downloadable pre-detector module",
            );

            let mut changed = false;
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
            changed |= ui
                .checkbox(&mut self.config.enable_entitlement_detector, lbl_detector)
                .changed();

            if changed {
                let _ = self.config.save();
            }
        });
    }

    fn render_inspected_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut trigger_selected_download = false;
        let detector_on = self.config.enable_entitlement_detector;

        if let Some(ref mut asset) = self.inspected {
            egui::Frame::group(ui.style()).show(ui, |ui| match asset {
                InspectedAsset::Sketchfab {
                    info,
                    options,
                    selected,
                } => {
                    ui.horizontal(|ui| {
                        ui.heading(&info.name);
                        ui.label(
                            RichText::new(format!(
                                "by {} | {}",
                                info.author, info.access.license_label
                            ))
                            .weak(),
                        );
                    });
                    ui.label(format!(
                        "UID: {} | Faces: {} | Vertices: {} | Status: {}",
                        info.uid,
                        info.face_count,
                        info.vertex_count,
                        info.access.price_or_access_label
                    ));
                    ui.separator();

                    if !info.access.allows_download_attempt(detector_on) {
                        ui.label(
                            RichText::new(
                                "This Sketchfab model is marked non-downloadable by its author.",
                            )
                            .color(Color32::from_rgb(255, 140, 140)),
                        );
                    } else if options.is_empty() {
                        ui.label(
                            "Preview formats (enter your Sketchfab API Token in Settings to fetch signed download links):",
                        );
                        for prev in &info.archives_preview {
                            ui.monospace(format!(
                                "  • {} ({:.2} MB)",
                                prev.format_code,
                                prev.size_bytes as f64 / 1_048_576.0
                            ));
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Available Supported Formats:").strong());
                            if ui.small_button("Select All").clicked() {
                                selected.fill(true);
                            }
                            if ui.small_button("Select None").clicked() {
                                selected.fill(false);
                            }
                        });
                        for (i, opt) in options.iter().enumerate() {
                            if let Some(sel) = selected.get_mut(i) {
                                ui.checkbox(sel, opt.display_label());
                            }
                        }
                        ui.add_space(4.0);
                        if ui
                            .add_enabled(
                                !self.busy,
                                egui::Button::new(
                                    RichText::new("⬇ Download Selected Formats").strong(),
                                )
                                .fill(Color32::from_rgb(42, 115, 185)),
                            )
                            .clicked()
                        {
                            trigger_selected_download = true;
                        }
                    }
                }
                InspectedAsset::Fab { listing, selected } => {
                    ui.horizontal(|ui| {
                        ui.heading(&listing.title);
                        ui.label(
                            RichText::new(format!(
                                "by {} | {}",
                                listing.seller, listing.access.price_or_access_label
                            ))
                            .weak(),
                        );
                        if ui.small_button("Open on fab.com ↗").clicked() {
                            let _ = open::that(&listing.page_url);
                        }
                    });
                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Supported Formats on Fab:").strong());
                        if ui.small_button("Select All").clicked() {
                            selected.fill(true);
                        }
                        if ui.small_button("Select None").clicked() {
                            selected.fill(false);
                        }
                    });

                    for (i, fmt) in listing.formats.iter().enumerate() {
                        if let Some(sel) = selected.get_mut(i) {
                            ui.checkbox(sel, fmt.display_summary());
                        }
                    }

                    ui.add_space(4.0);
                    if ui
                        .add_enabled(
                            !self.busy,
                            egui::Button::new(
                                RichText::new("⬇ Download Selected Fab Formats").strong(),
                            )
                            .fill(Color32::from_rgb(42, 115, 185)),
                        )
                        .clicked()
                    {
                        trigger_selected_download = true;
                    }
                }
            });
        }

        if trigger_selected_download {
            self.start_download(ctx.clone(), true);
        }
    }

    fn render_integrity_card(&self, ui: &mut egui::Ui, report: &IntegrityReport) {
        let fill = if report.is_completely_healthy() {
            Color32::from_rgb(22, 52, 34)
        } else {
            Color32::from_rgb(62, 44, 20)
        };
        egui::Frame::group(ui.style()).fill(fill).show(ui, |ui| {
            ui.horizontal(|ui| {
                let badge = if report.is_completely_healthy() {
                    self.tr(
                        "✔ بررسی یکپارچگی مدل و تکسچرها: کامل و بدون نقص",
                        "✔ 3D Model & Texture Integrity Verified (0 Missing Dependencies)",
                    )
                } else {
                    self.tr(
                        "⚠ بررسی یکپارچگی انجام شد (برخی فایل‌ها در پکیج اصلی سرور موجود نبودند)",
                        "⚠ Integrity Check Finished (Some referenced files were absent from server archive)",
                    )
                };
                ui.label(RichText::new(badge).strong().color(Color32::WHITE));
            });
            ui.monospace(report.summary_line());
            for miss in &report.missing_items {
                ui.label(RichText::new(miss).color(Color32::from_rgb(255, 195, 130)));
            }
        });
    }
}

fn setup_dark_visuals(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_rounding = egui::Rounding::same(8.0);
    visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);
    visuals.widgets.active.rounding = egui::Rounding::same(6.0);
    ctx.set_visuals(visuals);
}
