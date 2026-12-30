use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_boosty_downloader_cli")
}

fn run(args: &[&str]) -> Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("failed to run boosty_downloader_cli")
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "boosty_cli_{tag}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn stdout_string(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr_string(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn help_lists_all_required_flags() {
    let out = run(&["--help"]);
    assert!(out.status.success(), "stderr: {}", stderr_string(&out));
    let stdout = stdout_string(&out);
    for flag in [
        "--url",
        "--urls-file",
        "--offset-url",
        "--download-path",
        "--posts-limit",
        "--comments",
        "--download-options",
        "--video-quality",
        "--access-token-file",
        "--refresh-token-file",
        "--client-id-file",
        "--config",
        "--json",
        "--list-tags",
        "--make-book",
        "--blog",
        "--book-format",
        "--book-title",
        "--book-dir",
    ] {
        assert!(stdout.contains(flag), "help output is missing {flag}");
    }
}

#[test]
fn bogus_and_positional_arguments_exit_2() {
    for args in [
        vec!["--bogus"],
        vec!["positional"],
        vec!["--url"],
        vec!["--url", "https://boosty.to/blog", "--download-options", "bad"],
        vec!["--url", "https://boosty.to/blog", "--video-quality", "8k"],
        vec!["--url", "https://boosty.to/blog", "--posts-limit", "0"],
        vec!["--url", "https://boosty.to/blog", "--comments", "maybe"],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "args: {args:?}");
        assert!(!stderr_string(&out).trim().is_empty(), "args: {args:?}");
        assert!(stdout_string(&out).is_empty(), "args: {args:?}");
    }
}

#[test]
fn invalid_url_and_config_path_exit_2_before_network() {
    let dir = temp_dir("preflight");
    let cfg = dir.join("nested").join("config.json");
    let cfg_str = cfg.to_string_lossy().into_owned();

    let out = run(&[
        "--config",
        &cfg_str,
        "--url",
        "https://example.com/x",
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout_string(&out).is_empty());
    assert!(!stderr_string(&out).trim().is_empty());
    assert!(cfg.is_file(), "default config should be created at --config path");
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    assert_eq!(value["posts_limit"], 100);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn missing_and_empty_token_files_exit_2_with_path_only() {
    let dir = temp_dir("tokens");
    let cfg = dir.join("config.json");
    let missing = dir.join("missing-access-token");
    let empty = dir.join("empty-access-token");
    fs::write(&empty, " \n\t ").unwrap();
    let refresh = dir.join("refresh-token");
    fs::write(&refresh, "FAKE_REFRESH_SECRET").unwrap();
    let client = dir.join("client-id");
    fs::write(&client, "FAKE_CLIENT_SECRET").unwrap();

    for token_path in [&missing, &empty] {
        let out = run(&[
            "--config",
            &cfg.to_string_lossy(),
            "--url",
            "https://boosty.to/blog",
            "--access-token-file",
            &token_path.to_string_lossy(),
            "--refresh-token-file",
            &refresh.to_string_lossy(),
            "--client-id-file",
            &client.to_string_lossy(),
            "--json",
        ]);
        assert_eq!(out.status.code(), Some(2));
        assert!(stdout_string(&out).is_empty());
        let stderr = stderr_string(&out);
        assert!(stderr.contains(&token_path.to_string_lossy().to_string()), "{stderr}");
        assert!(!stderr.contains("FAKE_REFRESH_SECRET"), "{stderr}");
        assert!(!stderr.contains("FAKE_CLIENT_SECRET"), "{stderr}");
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn refresh_token_without_client_id_exits_2_without_leaking_secret() {
    let dir = temp_dir("pair");
    let cfg = dir.join("config.json");
    let refresh = dir.join("refresh-token");
    fs::write(&refresh, "FAKE_REFRESH_SECRET").unwrap();

    let out = run(&[
        "--config",
        &cfg.to_string_lossy(),
        "--url",
        "https://boosty.to/blog",
        "--refresh-token-file",
        &refresh.to_string_lossy(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout_string(&out).is_empty());
    let stderr = stderr_string(&out);
    assert!(!stderr.trim().is_empty());
    assert!(!stderr.contains("FAKE_REFRESH_SECRET"), "{stderr}");

    let out = run(&[
        "--config",
        &cfg.to_string_lossy(),
        "--url",
        "https://boosty.to/blog",
        "--client-id-file",
        &refresh.to_string_lossy(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout_string(&out).is_empty());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mode_conflicts_and_book_flags_require_make_book() {
    let dir = temp_dir("modes");
    let cfg = dir.join("config.json");
    let cfg_str = cfg.to_string_lossy().into_owned();
    for args in [
        vec![
            "--config",
            cfg_str.as_str(),
            "--url",
            "https://boosty.to/blog",
            "--list-tags",
        ],
        vec![
            "--config",
            cfg_str.as_str(),
            "--make-book",
            "tag",
            "--list-tags",
        ],
        vec![
            "--config",
            cfg_str.as_str(),
            "--url",
            "https://boosty.to/blog",
            "--offset-url",
            "https://boosty.to/blog/posts/1",
            "--url",
            "https://boosty.to/other",
        ],
        vec![
            "--config",
            cfg_str.as_str(),
            "--list-tags",
            "--book-format",
            "fb2",
        ],
        vec![
            "--config",
            cfg_str.as_str(),
            "--list-tags",
            "--book-title",
            "Title",
        ],
        vec![
            "--config",
            cfg_str.as_str(),
            "--list-tags",
            "--book-dir",
            "/tmp/books",
        ],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "args: {args:?}");
        assert!(stdout_string(&out).is_empty(), "args: {args:?}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fetch_flag_validation_and_missing_token_exit_2() {
    let dir = temp_dir("fetch_args");
    let cfg = dir.join("config.json");
    let cfg_str = cfg.to_string_lossy().into_owned();
    let missing = dir.join("missing-access-token");
    let missing_str = missing.to_string_lossy().into_owned();
    let refresh = dir.join("refresh-token");
    fs::write(&refresh, "FAKE_FETCH_REFRESH_SECRET").unwrap();
    let client = dir.join("client-id");
    fs::write(&client, "FAKE_FETCH_CLIENT_SECRET").unwrap();

    for args in [
        vec!["--fetch"],
        vec!["--fetch", "--url", "https://boosty.to/blog"],
        vec!["--list-tags", "--fetch", "--blog", "craftyfox"],
        vec!["--make-book", "tag", "--fetch"],
    ] {
        let out = run(&args);
        assert_eq!(out.status.code(), Some(2), "args: {args:?}");
        assert!(stdout_string(&out).is_empty(), "args: {args:?}");
        assert!(!stderr_string(&out).trim().is_empty(), "args: {args:?}");
    }

    let out = run(&[
        "--config",
        &cfg_str,
        "--make-book",
        "tag",
        "--fetch",
        "--blog",
        "craftyfox",
        "--access-token-file",
        &missing_str,
        "--refresh-token-file",
        &refresh.to_string_lossy(),
        "--client-id-file",
        &client.to_string_lossy(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stdout_string(&out).is_empty());
    let stderr = stderr_string(&out);
    assert!(stderr.contains(&missing_str), "{stderr}");
    assert!(!stderr.contains("FAKE_FETCH_REFRESH_SECRET"), "{stderr}");
    assert!(!stderr.contains("FAKE_FETCH_CLIENT_SECRET"), "{stderr}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn list_tags_on_missing_library_returns_empty_json() {
    let dir = temp_dir("empty");
    let missing = dir.join("does-not-exist");
    let out = run(&["--list-tags", "--download-path", &missing.to_string_lossy()]);
    assert!(out.status.success(), "stderr: {}", stderr_string(&out));
    let stdout = stdout_string(&out);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "stdout: {stdout:?}");
    let value: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(
        Path::new(value["download_path"].as_str().unwrap()),
        missing.as_path()
    );
    assert_eq!(value["tags"], serde_json::json!([]));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn list_tags_creates_config_at_explicit_path() {
    let dir = temp_dir("tags_cfg");
    let cfg = dir.join("custom").join("config.json");
    let out = run(&[
        "--list-tags",
        "--config",
        &cfg.to_string_lossy(),
        "--download-path",
        &dir.join("lib").to_string_lossy(),
    ]);
    assert!(out.status.success(), "stderr: {}", stderr_string(&out));
    assert!(cfg.is_file());
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    assert_eq!(value["posts_limit"], 100);
    let _ = fs::remove_dir_all(&dir);
}
