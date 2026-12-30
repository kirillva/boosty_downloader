use std::any::Any;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;
use boosty_api::api_client::ApiClient;
use boosty_api::media_content::VideoQuality;
use boosty_api::traits::HasTitle;
use once_cell::sync::Lazy;
use serde::Serialize;

use tokio_util::sync::CancellationToken;

use crate::book::{self, BookSummary, BooksOutput, absolutize};
use crate::cli_args::{DownloadArgs, ListTagsArgs, MakeBookArgs};
use crate::config::{self, AppConfig};
use crate::download_options::{DownloadOption, DownloadOptions, VideoQualityCeiling};
use crate::file_handler;
use crate::library::{self, TagSummary};
use crate::logger::{LogLevel, Logger, ProgressMessage};
use crate::parser::BoostyUrl;
use crate::url_context;
use crate::{checks, log_error, log_info, log_warn, menu_handler};

pub struct PlainLogger;

static LAST_PROGRESS: Lazy<Mutex<Option<Instant>>> = Lazy::new(|| Mutex::new(None));

impl Logger for PlainLogger {
    fn log(&self, level: LogLevel, message: &str) {
        let label = match level {
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        };
        eprintln!("{label}: {message}");
    }

    fn progress(&self, msg: ProgressMessage) {
        if let Ok(mut last) = LAST_PROGRESS.lock() {
            if let Some(prev) = *last
                && prev.elapsed() < Duration::from_secs(1)
            {
                return;
            }
            *last = Some(Instant::now());
        }
        let file = msg.file_name.unwrap_or_default();
        if file.is_empty() {
            eprintln!(
                "progress: files {}/{}, {} / {}",
                msg.files_done, msg.files_total, msg.current, msg.total
            );
        } else {
            eprintln!(
                "progress: files {}/{}, {}: {} / {}",
                msg.files_done, msg.files_total, file, msg.current, msg.total
            );
        }
    }

    fn as_any(&self) -> &(dyn Any + 'static) {
        self
    }
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum DownloadUrlResult {
    Success {
        url: String,
        ok: bool,
        pages: usize,
    },
    Failure {
        url: String,
        ok: bool,
        error: String,
    },
}

#[derive(Debug, Serialize)]
struct DownloadSummary {
    ok: bool,
    download_path: String,
    results: Vec<DownloadUrlResult>,
}

#[derive(Debug, Serialize)]
struct TagsOutput {
    ok: bool,
    download_path: String,
    tags: Vec<TagSummary>,
}

fn redact(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for secret in secrets {
        if !secret.is_empty() && out.contains(secret) {
            out = out.replace(secret, "***");
        }
    }
    out
}

async fn load_cli_config(config_override: Option<&Path>) -> Result<(AppConfig, PathBuf)> {
    match config_override {
        Some(path) => {
            let path = absolutize(path);
            let cfg = config::load_config_from(&path).await?;
            Ok((cfg, path))
        }
        None => {
            let path = config::default_config_path()?;
            let cfg = config::load_config().await?;
            Ok((cfg, path))
        }
    }
}

fn emit_download_summary(
    json: bool,
    ok: bool,
    download_path: &str,
    results: Vec<DownloadUrlResult>,
) {
    if json {
        let summary = DownloadSummary {
            ok,
            download_path: download_path.to_string(),
            results,
        };
        match serde_json::to_string(&summary) {
            Ok(line) => println!("{line}"),
            Err(e) => eprintln!("error: failed to serialize summary: {e}"),
        }
    } else {
        for result in &results {
            match result {
                DownloadUrlResult::Success { url, pages, .. } => {
                    eprintln!("downloaded: {url} ({pages} pages)");
                }
                DownloadUrlResult::Failure { url, error, .. } => {
                    eprintln!("error: {url}: {error}");
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct TokenFiles {
    access_token_file: Option<PathBuf>,
    refresh_token_file: Option<PathBuf>,
    client_id_file: Option<PathBuf>,
}

impl TokenFiles {
    fn any(&self) -> bool {
        self.access_token_file.is_some()
            || self.refresh_token_file.is_some()
            || self.client_id_file.is_some()
    }
}

#[derive(Default)]
struct TokenOverrides {
    access: Option<String>,
    refresh: Option<String>,
    client_id: Option<String>,
}

fn read_token_overrides(files: &TokenFiles) -> std::result::Result<TokenOverrides, String> {
    if files.refresh_token_file.is_some() != files.client_id_file.is_some() {
        return Err(
            "--refresh-token-file and --client-id-file must be specified together".to_string(),
        );
    }
    let mut overrides = TokenOverrides::default();
    if let Some(path) = &files.access_token_file {
        overrides.access = Some(
            config::read_secret_file(path).map_err(|e| format!("{e}"))?,
        );
    }
    if let Some(path) = &files.refresh_token_file {
        overrides.refresh = Some(
            config::read_secret_file(path).map_err(|e| format!("{e}"))?,
        );
    }
    if let Some(path) = &files.client_id_file {
        overrides.client_id = Some(
            config::read_secret_file(path).map_err(|e| format!("{e}"))?,
        );
    }
    Ok(overrides)
}

fn apply_token_overrides(cfg: &mut AppConfig, overrides: TokenOverrides) {
    if let Some(value) = overrides.access {
        cfg.access_token = value;
    }
    if let Some(value) = overrides.refresh {
        cfg.refresh_token = value;
    }
    if let Some(value) = overrides.client_id {
        cfg.device_id = value;
    }
}

async fn connect_and_configure_auth(
    original_cfg: &AppConfig,
    cfg: &mut AppConfig,
    config_file: &Path,
    files: &TokenFiles,
) -> std::result::Result<(ApiClient, Vec<String>), String> {
    let client = crate::make_client()
        .await
        .map_err(|e| format!("{e:#}"))?;

    let refreshed = match config::sync_auth_quiet(&client, cfg, None).await {
        Ok(refreshed) => refreshed,
        Err(e) => {
            let secrets = collect_secrets(cfg);
            return Err(redact(&format!("{e:#}"), &secrets));
        }
    };

    if refreshed {
        let token_files_used = files.any();
        let persistence: Result<()> = async {
            if let Some(path) = &files.access_token_file {
                config::write_secret_file_atomic(path, &cfg.access_token)?;
            }
            if let Some(path) = &files.refresh_token_file {
                config::write_secret_file_atomic(path, &cfg.refresh_token)?;
            }
            if !token_files_used {
                // Tokens came from config.json: preserve previous behavior, but
                // only save token fields (never run overrides).
                let mut to_save = original_cfg.clone();
                to_save.access_token = cfg.access_token.clone();
                to_save.refresh_token = cfg.refresh_token.clone();
                config::save_config_to(config_file, &to_save).await?;
            } else if files.access_token_file.is_none() {
                log_warn!(
                    "access token was refreshed but not saved: --access-token-file is not set"
                );
            }
            Ok(())
        }
        .await;
        if let Err(e) = persistence {
            let secrets = collect_secrets(cfg);
            return Err(redact(&format!("{e:#}"), &secrets));
        }
    }

    let secrets = collect_secrets(cfg);
    Ok((client, secrets))
}

fn emit_books_success(
    json: bool,
    download_path: &Path,
    books: Vec<BookSummary>,
) -> std::result::Result<(), String> {
    if json {
        let output = BooksOutput {
            ok: true,
            download_path: download_path.to_string_lossy().into_owned(),
            books,
        };
        let line = serde_json::to_string(&output).map_err(|e| e.to_string())?;
        println!("{line}");
    } else {
        for book in &books {
            for file in &book.files {
                println!("book: {} ({} posts)", file, book.posts);
            }
        }
    }
    Ok(())
}

pub async fn run_download(args: DownloadArgs) -> i32 {
    // Preflight: token files first (errors only mention paths, never values).
    let files = TokenFiles {
        access_token_file: args.access_token_file.clone(),
        refresh_token_file: args.refresh_token_file.clone(),
        client_id_file: args.client_id_file.clone(),
    };
    let token_overrides = match read_token_overrides(&files) {
        Ok(overrides) => overrides,
        Err(message) => {
            eprintln!("error: {message}");
            return 2;
        }
    };

    let (original_cfg, config_file) = match load_cli_config(args.config.as_deref()).await {
        Ok(value) => value,
        Err(e) => {
            eprintln!("error: {e:#}");
            return 2;
        }
    };

    // Collect URLs from --url and --urls-file.
    let mut urls = args.urls.clone();
    for path in &args.urls_files {
        match file_handler::read_links_from_file(path).await {
            Ok(mut links) => urls.append(&mut links),
            Err(e) => {
                eprintln!("error: {e:#}");
                return 2;
            }
        }
    }
    if urls.is_empty() {
        eprintln!("error: no URLs provided (use --url or --urls-file)");
        return 2;
    }
    if args.offset_url.is_some() && urls.len() != 1 {
        eprintln!("error: --offset-url is allowed only with exactly one URL");
        return 2;
    }

    let mut contexts = Vec::new();
    for url in &urls {
        match url_context::build_url_context(url, args.offset_url.as_deref()) {
            Ok(ctx) => contexts.push((url.clone(), ctx)),
            Err(e) => {
                eprintln!("error: {e:#}");
                return 2;
            }
        }
    }

    // Apply in-memory overrides (never written back to config.json).
    let mut cfg = original_cfg.clone();
    apply_token_overrides(&mut cfg, token_overrides);
    if let Some(limit) = args.posts_limit {
        cfg.posts_limit = limit;
    }
    if let Some(comments) = args.comments {
        cfg.comments.enabled = comments;
    }

    let effective_download_path = match &args.download_path {
        Some(path) => absolutize(path),
        None => absolutize(&config::get_download_path(&cfg)),
    };
    if let Err(e) = tokio::fs::create_dir_all(&effective_download_path).await {
        eprintln!(
            "error: cannot create download directory '{}': {e}",
            effective_download_path.display()
        );
        return 1;
    }
    cfg.download_path = Some(effective_download_path.to_string_lossy().into_owned());
    let download_path_string = effective_download_path.to_string_lossy().into_owned();

    let (client, secrets) = match connect_and_configure_auth(
        &original_cfg,
        &mut cfg,
        &config_file,
        &files,
    )
    .await
    {
        Ok(value) => value,
        Err(message) => {
            eprintln!("error: {message}");
            emit_download_summary(args.json, false, &download_path_string, Vec::new());
            return 1;
        }
    };

    let mut results = Vec::new();
    let mut all_ok = true;
    for (url, ctx) in contexts {
        let outcome = menu_handler::process_boosty_url(
            &client,
            &cfg,
            &ctx.url,
            ctx.offset,
            args.download_options.clone(),
            args.video_quality.into(),
            &CancellationToken::new(),
        )
        .await;
        match outcome {
            Ok(pages) => {
                results.push(DownloadUrlResult::Success {
                    url,
                    ok: true,
                    pages,
                });
            }
            Err(e) => {
                all_ok = false;
                let message = redact(&format!("{e:#}"), &secrets);
                eprintln!("error: {url}: {message}");
                results.push(DownloadUrlResult::Failure {
                    url,
                    ok: false,
                    error: message,
                });
            }
        }
    }

    emit_download_summary(args.json, all_ok, &download_path_string, results);
    if all_ok { 0 } else { 1 }
}

fn collect_secrets(cfg: &AppConfig) -> Vec<String> {
    let mut secrets = Vec::new();
    for value in [&cfg.access_token, &cfg.refresh_token, &cfg.device_id] {
        if !value.is_empty() {
            secrets.push(value.clone());
        }
    }
    secrets
}

pub async fn run_list_tags(args: ListTagsArgs) -> i32 {
    let (cfg, _config_file) = match load_cli_config(args.common.config.as_deref()).await {
        Ok(value) => value,
        Err(e) => {
            eprintln!("error: {e:#}");
            return 2;
        }
    };
    let download_path = match &args.common.download_path {
        Some(path) => absolutize(path),
        None => absolutize(&config::get_download_path(&cfg)),
    };
    let loaded = match library::load_library(&download_path).await {
        Ok(loaded) => loaded,
        Err(e) => {
            eprintln!("error: {e:#}");
            return 1;
        }
    };
    let tags = library::collect_tags(&loaded.posts, args.blog.as_deref());
    let output = TagsOutput {
        ok: true,
        download_path: download_path.to_string_lossy().into_owned(),
        tags,
    };
    match serde_json::to_string(&output) {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(e) => {
            eprintln!("error: failed to serialize tags: {e}");
            1
        }
    }
}

pub async fn run_make_book(args: MakeBookArgs) -> i32 {
    if args.fetch {
        return run_make_book_fetch(args).await;
    }

    let (cfg, _config_file) = match load_cli_config(args.common.config.as_deref()).await {
        Ok(value) => value,
        Err(e) => {
            eprintln!("error: {e:#}");
            return 2;
        }
    };
    let download_path = match &args.common.download_path {
        Some(path) => absolutize(path),
        None => absolutize(&config::get_download_path(&cfg)),
    };
    let book_dir_abs = args.book_dir.as_deref().map(absolutize);
    match book::make_books(
        &download_path,
        &args.tag,
        args.blog.as_deref(),
        &args.formats,
        args.book_title.as_deref(),
        book_dir_abs.as_deref(),
    )
    .await
    {
        Ok(books) => match emit_books_success(args.json, &download_path, books) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("error: failed to serialize books: {e}");
                1
            }
        },
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    }
}

async fn run_make_book_fetch(args: MakeBookArgs) -> i32 {
    let Some(blog) = args.blog.clone() else {
        eprintln!("error: --fetch requires --blog");
        return 2;
    };
    if blog.trim().is_empty() {
        eprintln!("error: --fetch requires a non-empty --blog");
        return 2;
    }

    // Preflight token files first (same rules as run_download, no values printed).
    let files = TokenFiles {
        access_token_file: args.access_token_file.clone(),
        refresh_token_file: args.refresh_token_file.clone(),
        client_id_file: args.client_id_file.clone(),
    };
    let token_overrides = match read_token_overrides(&files) {
        Ok(overrides) => overrides,
        Err(message) => {
            eprintln!("error: {message}");
            return 2;
        }
    };

    let (original_cfg, config_file) = match load_cli_config(args.common.config.as_deref()).await {
        Ok(value) => value,
        Err(e) => {
            eprintln!("error: {e:#}");
            return 2;
        }
    };

    let mut cfg = original_cfg.clone();
    apply_token_overrides(&mut cfg, token_overrides);
    let download_path = match &args.common.download_path {
        Some(path) => absolutize(path),
        None => absolutize(&config::get_download_path(&cfg)),
    };
    if let Err(e) = tokio::fs::create_dir_all(&download_path).await {
        eprintln!(
            "error: cannot create download directory '{}': {e}",
            download_path.display()
        );
        return 1;
    }
    cfg.download_path = Some(download_path.to_string_lossy().into_owned());
    cfg.comments.enabled = false;

    let (client, secrets) = match connect_and_configure_auth(
        &original_cfg,
        &mut cfg,
        &config_file,
        &files,
    )
    .await
    {
        Ok(value) => value,
        Err(message) => {
            eprintln!("error: {message}");
            return 1;
        }
    };

    if let Err(e) = checks::check_api(&client).await {
        let message = redact(&format!("{e:#}"), &secrets);
        eprintln!("error: {message}");
        return 1;
    }

    let loaded = match library::load_library(&download_path).await {
        Ok(loaded) => loaded,
        Err(e) => {
            let message = redact(&format!("{e:#}"), &secrets);
            eprintln!("error: {message}");
            return 1;
        }
    };
    let existing: HashSet<(String, String)> = loaded
        .posts
        .iter()
        .map(|post| (post.blog.clone(), post.post_id.clone()))
        .collect();

    // Fetch ALL posts of the blog (not limited by posts_limit / 100).
    let posts = match client.get_posts(&blog, usize::MAX, None, None).await {
        Ok(posts) => posts,
        Err(e) => {
            let message = redact(
                &format!("Failed to fetch posts for blog '{blog}': {e}"),
                &secrets,
            );
            eprintln!("error: {message}");
            return 1;
        }
    };
    let matching = library::filter_posts_by_tag(posts, &args.tag);
    log_info!(
        "Fetching missing posts for tag '{}' in blog '{}': {} matching post(s)",
        args.tag,
        blog,
        matching.len()
    );

    let download_options: DownloadOptions =
        Arc::new(HashSet::from([DownloadOption::Texts]));
    let video_quality: VideoQuality = VideoQualityCeiling::default().into();

    for post in matching {
        if existing.contains(&(blog.clone(), post.id.clone())) {
            continue;
        }
        let title = post.safe_title();
        log_info!(
            "Fetching post '{}' ({}) from blog '{}'...",
            title,
            post.id,
            blog
        );
        let url = BoostyUrl::Post {
            blog: blog.clone(),
            post_id: post.id.clone(),
        };
        match menu_handler::process_boosty_url(
            &client,
            &cfg,
            &url,
            None,
            download_options.clone(),
            video_quality,
            &CancellationToken::new(),
        )
        .await
        {
            Ok(0) => {
                log_warn!(
                    "Post '{}' ({}) is unavailable or has no content; skipped",
                    title,
                    post.id
                );
            }
            Ok(pages) => {
                log_info!("Fetched post '{}' ({}): {} page(s)", title, post.id, pages);
            }
            Err(e) => {
                let message = redact(&format!("{e:#}"), &secrets);
                log_error!(
                    "Failed to fetch post '{}' ({}): {}",
                    title,
                    post.id,
                    message
                );
            }
        }
    }

    let book_dir_abs = args.book_dir.as_deref().map(absolutize);
    match book::make_books(
        &download_path,
        &args.tag,
        Some(&blog),
        &args.formats,
        args.book_title.as_deref(),
        book_dir_abs.as_deref(),
    )
    .await
    {
        Ok(books) => match emit_books_success(args.json, &download_path, books) {
            Ok(()) => 0,
            Err(e) => {
                let message = redact(&format!("failed to serialize books: {e}"), &secrets);
                eprintln!("error: {message}");
                1
            }
        },
        Err(e) => {
            let message = redact(&format!("{e:#}"), &secrets);
            eprintln!("error: {message}");
            1
        }
    }
}
