#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

pub mod catalog;
pub mod endpoints;
pub mod entitlement;
pub mod epic_auth;
pub mod epic_manifest;
pub mod fab;
pub mod gui;
pub mod history;
pub mod http_client;
pub mod integrity;
pub mod library;
pub mod persian;
pub mod sketchfab;
pub mod theme;
pub mod thumbs;
pub mod url_parser;

use crate::endpoints::AppConfig;
use crate::entitlement::PreDownloadVerdict;
use crate::epic_auth::{epic_login_url, login_with_authorization_code, EpicSession};
use crate::fab::{download_fab_formats, inspect_listing};
use crate::gui::DownloaderApp;
use crate::http_client::HttpClient;
use crate::integrity::extract_and_verify_model_package;
use crate::sketchfab::{download_option_to_disk, inspect_model, request_download_options};
use crate::url_parser::{parse_model_url, sanitize_windows_folder_name, Provider};
use anyhow::{bail, Result};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

#[cfg(target_os = "windows")]
fn attach_parent_console_for_cli() {
    extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: Standard Win32 kernel32 call; returns 0 harmlessly if not launched from a console.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        #[cfg(target_os = "windows")]
        attach_parent_console_for_cli();

        if let Err(err) = run_cli(&args) {
            eprintln!("Error: {err:#}");
            std::process::exit(1);
        }
        return;
    }

    if let Err(err) = run_gui() {
        eprintln!("Failed to launch GUI: {err}");
        std::process::exit(1);
    }
}

fn run_gui() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("AssetVault 3D Studio — Sketchfab & Fab")
            .with_inner_size([1240.0, 780.0])
            .with_min_inner_size([920.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "AssetVault 3D Studio — Sketchfab & Fab",
        options,
        Box::new(|cc| Ok(Box::new(DownloaderApp::new(cc)))),
    )
}

fn print_cli_help() {
    println!(
        "Sketchfab & Fab 3D Model Downloader (GUI + CLI)

USAGE:
  fab-sketchfab-downloader                        Launch native Windows GUI
  fab-sketchfab-downloader inspect <URL>          List model metadata & all available formats
  fab-sketchfab-downloader download <URL> [OPTS]  Download model + companion textures & fix paths
  fab-sketchfab-downloader verify <FOLDER>        Verify & repair glTF/GLB/OBJ+MTL/FBX textures
  fab-sketchfab-downloader epic-login [CODE]      Print Epic OAuth URL or exchange authorizationCode

DOWNLOAD OPTIONS:
  --format <all|fmt1,fmt2>     Formats to download (default: all)
  --out <DIR>                  Output root directory
  --sketchfab-token <TOKEN>    Override Sketchfab API Token for this command
  --keep-zip                   Keep raw .zip archives after extraction
  --skip-access-check          Bypass standalone free/paid pre-detector and query API directly"
    );
}

fn run_cli(args: &[String]) -> Result<()> {
    let sub = args[0].as_str();
    if matches!(sub, "-h" | "--help" | "help") {
        print_cli_help();
        return Ok(());
    }

    let mut cfg = AppConfig::load();
    let mut sess = EpicSession::load();
    let http = HttpClient::new();

    match sub {
        "epic-login" => {
            if args.len() < 2 {
                println!("1. Open this URL in your browser and sign in to Epic Games:");
                println!("   {}", epic_login_url());
                println!("2. Copy `authorizationCode` (or full JSON) and run:");
                println!("   fab-sketchfab-downloader epic-login <CODE>");
                return Ok(());
            }
            let logged = login_with_authorization_code(&http, &cfg, &args[1])?;
            println!(
                "Signed in to Epic Games as {} (account_id: {})",
                logged.display_name, logged.account_id
            );
            Ok(())
        }
        "verify" => {
            let Some(folder) = args.get(1) else {
                bail!("Usage: fab-sketchfab-downloader verify <FOLDER>");
            };
            let path = PathBuf::from(folder);
            let report = extract_and_verify_model_package(&path, true, true, true)?;
            println!("{}", report.summary_line());
            for d in &report.details {
                println!("  + {d}");
            }
            for m in &report.missing_items {
                println!("  ! {m}");
            }
            Ok(())
        }
        "inspect" => {
            let Some(raw_url) = args.get(1) else {
                bail!("Usage: fab-sketchfab-downloader inspect <URL>");
            };
            let target = parse_model_url(raw_url)?;
            match target.provider {
                Provider::Sketchfab => {
                    let info = inspect_model(&http, &cfg, &target.uid)?;
                    println!("Provider     : Sketchfab");
                    println!("UID          : {}", info.uid);
                    println!("Title        : {}", info.name);
                    println!("Author       : {}", info.author);
                    println!("License      : {}", info.access.license_label);
                    println!("Access/Price : {}", info.access.price_or_access_label);
                    println!(
                        "Geometry     : {} faces / {} vertices",
                        info.face_count, info.vertex_count
                    );
                    if !cfg.sketchfab_api_token.is_empty()
                        && info
                            .access
                            .allows_download_attempt(cfg.enable_entitlement_detector)
                    {
                        if let Ok(opts) = request_download_options(&http, &cfg, &info.uid) {
                            println!("Formats ({}):", opts.len());
                            for o in opts {
                                println!("  - {} -> {}", o.format_code, o.display_label());
                            }
                        }
                    } else {
                        println!("Archive Previews:");
                        for p in info.archives_preview {
                            println!(
                                "  - {} ({:.2} MB)",
                                p.format_code,
                                p.size_bytes as f64 / 1_048_576.0
                            );
                        }
                    }
                }
                Provider::Fab => {
                    let listing = inspect_listing(&http, &cfg, Some(&mut sess), &target.uid)?;
                    println!("Provider : Fab (Epic Games)");
                    println!("UID      : {}", listing.uid);
                    println!("Title    : {}", listing.title);
                    println!("Seller   : {}", listing.seller);
                    println!("Access   : {}", listing.access.price_or_access_label);
                    println!("Formats ({}):", listing.formats.len());
                    for f in &listing.formats {
                        println!("  - {}", f.display_summary());
                    }
                }
            }
            Ok(())
        }
        "download" => {
            let Some(raw_url) = args.get(1) else {
                bail!("Usage: fab-sketchfab-downloader download <URL> [--format all|gltf,fbx] [--out DIR]");
            };
            let mut format_filter: Option<Vec<String>> = None;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--format" if i + 1 < args.len() => {
                        let val = args[i + 1].trim();
                        if !val.eq_ignore_ascii_case("all") {
                            format_filter = Some(
                                val.split(',')
                                    .map(|s| s.trim().to_ascii_lowercase())
                                    .filter(|s| !s.is_empty())
                                    .collect(),
                            );
                        }
                        i += 2;
                    }
                    "--out" if i + 1 < args.len() => {
                        cfg.download_dir = PathBuf::from(&args[i + 1]);
                        i += 2;
                    }
                    "--sketchfab-token" if i + 1 < args.len() => {
                        cfg.sketchfab_api_token = args[i + 1].trim().to_string();
                        i += 2;
                    }
                    "--keep-zip" => {
                        cfg.keep_archives = true;
                        i += 1;
                    }
                    "--skip-access-check" => {
                        cfg.enable_entitlement_detector = false;
                        i += 1;
                    }
                    other => bail!("Unknown option '{}'", other),
                }
            }

            let target = parse_model_url(raw_url)?;
            let cancel = AtomicBool::new(false);

            match target.provider {
                Provider::Sketchfab => {
                    let info = inspect_model(&http, &cfg, &target.uid)?;
                    match info
                        .access
                        .evaluate_pre_download(cfg.enable_entitlement_detector, &info.name)
                    {
                        PreDownloadVerdict::BlockEarly(reason) => bail!("{reason}"),
                        PreDownloadVerdict::ProceedWithNote(note) => println!("Note: {note}"),
                        PreDownloadVerdict::Proceed => {}
                    }
                    let opts = request_download_options(&http, &cfg, &target.uid)?;
                    let chosen: Vec<_> = opts
                        .iter()
                        .filter(|o| {
                            format_filter
                                .as_ref()
                                .is_none_or(|f| f.iter().any(|w| w == &o.format_code))
                        })
                        .collect();
                    if chosen.is_empty() {
                        bail!("None of the requested formats are available for this Sketchfab model.");
                    }
                    let slug = sanitize_windows_folder_name(&info.name, &info.uid);
                    let model_root = cfg.download_dir.join("Sketchfab").join(&slug);
                    for opt in chosen {
                        println!("Downloading Sketchfab [{}]...", opt.display_label());
                        download_option_to_disk(&http, opt, &model_root, &slug, &cancel, |_, _| {})?;
                    }
                    let report = extract_and_verify_model_package(
                        &model_root,
                        cfg.auto_extract_archives,
                        cfg.keep_archives,
                        cfg.auto_fix_textures,
                    )?;
                    println!("Saved to: {}", model_root.display());
                    println!("{}", report.summary_line());
                }
                Provider::Fab => {
                    let listing = inspect_listing(&http, &cfg, Some(&mut sess), &target.uid)?;
                    match listing
                        .access
                        .evaluate_pre_download(cfg.enable_entitlement_detector, &listing.title)
                    {
                        PreDownloadVerdict::BlockEarly(reason) => bail!("{reason}"),
                        PreDownloadVerdict::ProceedWithNote(note) => println!("Note: {note}"),
                        PreDownloadVerdict::Proceed => {}
                    }
                    let chosen: Vec<String> = listing
                        .formats
                        .iter()
                        .map(|f| f.code.clone())
                        .filter(|c| {
                            format_filter
                                .as_ref()
                                .is_none_or(|f| f.iter().any(|w| w == c))
                        })
                        .collect();
                    if chosen.is_empty() {
                        bail!("None of the requested formats are available on this Fab listing.");
                    }
                    let slug = sanitize_windows_folder_name(&listing.title, &listing.uid);
                    let model_root = cfg.download_dir.join("Fab").join(&slug);
                    download_fab_formats(
                        &http,
                        &cfg,
                        &mut sess,
                        &listing,
                        &chosen,
                        &model_root,
                        &cancel,
                        |_p, msg| println!("  {msg}"),
                    )?;
                    let report = extract_and_verify_model_package(
                        &model_root,
                        cfg.auto_extract_archives,
                        cfg.keep_archives,
                        cfg.auto_fix_textures,
                    )?;
                    println!("Saved to: {}", model_root.display());
                    println!("{}", report.summary_line());
                }
            }
            Ok(())
        }
        other => {
            // Convenience: if user runs `fab-sketchfab-downloader.exe <URL>` directly (e.g. drag-and-drop URL), download immediately!
            if other.contains("sketchfab.com") || other.contains("fab.com") {
                let mut forwarded = vec!["download".to_string()];
                forwarded.extend_from_slice(args);
                return run_cli(&forwarded);
            }
            print_cli_help();
            bail!("Unknown subcommand '{}'", other)
        }
    }
}
