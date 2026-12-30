use std::collections::HashSet;
use std::path::PathBuf;

use crate::book::BookFormat;
use crate::download_options::{
    DownloadOption, DownloadOptions, VideoQualityCeiling, default_download_options,
};

#[derive(Debug, Clone)]
pub struct CommonOptions {
    pub config: Option<PathBuf>,
    pub download_path: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct DownloadArgs {
    pub urls: Vec<String>,
    pub urls_files: Vec<PathBuf>,
    pub offset_url: Option<String>,
    pub download_path: Option<PathBuf>,
    pub posts_limit: Option<usize>,
    pub comments: Option<bool>,
    pub download_options: DownloadOptions,
    pub video_quality: VideoQualityCeiling,
    pub access_token_file: Option<PathBuf>,
    pub refresh_token_file: Option<PathBuf>,
    pub client_id_file: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub json: bool,
}

#[derive(Debug, Clone)]
pub struct ListTagsArgs {
    pub common: CommonOptions,
    pub blog: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MakeBookArgs {
    pub common: CommonOptions,
    pub blog: Option<String>,
    pub tag: String,
    pub formats: Vec<BookFormat>,
    pub book_title: Option<String>,
    pub book_dir: Option<PathBuf>,
    pub json: bool,
    pub fetch: bool,
    pub access_token_file: Option<PathBuf>,
    pub refresh_token_file: Option<PathBuf>,
    pub client_id_file: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub enum ParseOutcome {
    Help,
    Interactive {
        config: Option<PathBuf>,
    },
    Download(DownloadArgs),
    ListTags(ListTagsArgs),
    MakeBook(MakeBookArgs),
}

fn take_value(
    args: &[String],
    index: &mut usize,
    name: &str,
    inline_value: Option<String>,
) -> Result<String, String> {
    if let Some(value) = inline_value {
        return Ok(value);
    }
    let next = *index + 1;
    if next >= args.len() {
        return Err(format!("flag '{name}' requires a value"));
    }
    let value = &args[next];
    if value.starts_with("--") {
        return Err(format!("flag '{name}' requires a value"));
    }
    *index = next;
    Ok(value.clone())
}

fn require_non_empty_path(value: String, name: &str) -> Result<PathBuf, String> {
    if value.trim().is_empty() {
        return Err(format!("flag '{name}' requires a non-empty value"));
    }
    Ok(PathBuf::from(value))
}

fn parse_download_options(value: &str) -> Result<DownloadOptions, String> {
    if value.trim().is_empty() {
        return Err("--download-options must not be empty".to_string());
    }
    let mut set = HashSet::new();
    for token in value.split(',') {
        let token = token.trim();
        let opt = match token {
            "video" => DownloadOption::Video,
            "audio" => DownloadOption::Audio,
            "images" => DownloadOption::Images,
            "texts" => DownloadOption::Texts,
            "files" => DownloadOption::Files,
            "" => return Err("--download-options contains an empty token".to_string()),
            other => {
                return Err(format!(
                    "unknown download option '{other}' (allowed: video, audio, images, texts, files)"
                ));
            }
        };
        set.insert(opt);
    }
    if set.is_empty() {
        return Err("--download-options must not be empty".to_string());
    }
    Ok(std::sync::Arc::new(set))
}

fn parse_video_quality(value: &str) -> Result<VideoQualityCeiling, String> {
    match value {
        "ultra_hd" => Ok(VideoQualityCeiling::UltraHd),
        "full_hd" => Ok(VideoQualityCeiling::FullHd),
        "high" => Ok(VideoQualityCeiling::High),
        "medium" => Ok(VideoQualityCeiling::Medium),
        "low" => Ok(VideoQualityCeiling::Low),
        other => Err(format!(
            "invalid --video-quality '{other}' (allowed: ultra_hd, full_hd, high, medium, low)"
        )),
    }
}

fn parse_book_formats(value: &str) -> Result<Vec<BookFormat>, String> {
    if value.trim().is_empty() {
        return Err("--book-format must not be empty".to_string());
    }
    let mut formats = Vec::new();
    for token in value.split(',') {
        let token = token.trim().to_ascii_lowercase();
        let format = match token.as_str() {
            "fb2" => BookFormat::Fb2,
            "epub" => BookFormat::Epub,
            "" => return Err("--book-format contains an empty token".to_string()),
            other => {
                return Err(format!(
                    "unknown book format '{other}' (allowed: fb2, epub)"
                ));
            }
        };
        if !formats.contains(&format) {
            formats.push(format);
        }
    }
    if formats.is_empty() {
        return Err("--book-format must not be empty".to_string());
    }
    Ok(formats)
}

pub fn parse_args(args: &[String]) -> Result<ParseOutcome, String> {
    if args.iter().any(|arg| arg == "-h" || arg == "--help") {
        return Ok(ParseOutcome::Help);
    }
    if args.is_empty() {
        return Ok(ParseOutcome::Interactive { config: None });
    }

    let mut urls: Vec<String> = Vec::new();
    let mut urls_files: Vec<PathBuf> = Vec::new();
    let mut offset_url: Option<String> = None;
    let mut download_path: Option<PathBuf> = None;
    let mut posts_limit: Option<usize> = None;
    let mut comments: Option<bool> = None;
    let mut download_options: Option<DownloadOptions> = None;
    let mut video_quality: VideoQualityCeiling = VideoQualityCeiling::UltraHd;
    let mut video_quality_explicit = false;
    let mut access_token_file: Option<PathBuf> = None;
    let mut refresh_token_file: Option<PathBuf> = None;
    let mut client_id_file: Option<PathBuf> = None;
    let mut config: Option<PathBuf> = None;
    let mut json = false;
    let mut list_tags = false;
    let mut make_book: Option<String> = None;
    let mut blog: Option<String> = None;
    let mut book_format: Option<Vec<BookFormat>> = None;
    let mut book_title: Option<String> = None;
    let mut book_dir: Option<PathBuf> = None;
    let mut fetch = false;
    let mut other_mode_flags = false;

    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if !arg.starts_with("--") {
            return Err(format!("unexpected positional argument: '{arg}'"));
        }
        let (name, inline_value) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (arg.as_str(), None),
        };

        match name {
            "--json" => {
                if inline_value.is_some() {
                    return Err("flag '--json' does not take a value".to_string());
                }
                json = true;
                other_mode_flags = true;
            }
            "--list-tags" => {
                if inline_value.is_some() {
                    return Err("flag '--list-tags' does not take a value".to_string());
                }
                list_tags = true;
            }
            "--url" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                for part in value.split(',') {
                    let trimmed = part.trim();
                    if trimmed.is_empty() {
                        return Err("--url contains an empty URL".to_string());
                    }
                    urls.push(trimmed.to_string());
                }
            }
            "--urls-file" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                urls_files.push(require_non_empty_path(value, name)?);
            }
            "--offset-url" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                if value.trim().is_empty() {
                    return Err("--offset-url requires a non-empty URL".to_string());
                }
                offset_url = Some(value);
                other_mode_flags = true;
            }
            "--download-path" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                download_path = Some(require_non_empty_path(value, name)?);
            }
            "--posts-limit" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                let parsed: usize = value
                    .parse()
                    .map_err(|_| format!("invalid --posts-limit '{value}': expected integer >= 1"))?;
                if parsed == 0 {
                    return Err("--posts-limit must be >= 1".to_string());
                }
                posts_limit = Some(parsed);
                other_mode_flags = true;
            }
            "--comments" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                comments = Some(match value.as_str() {
                    "on" => true,
                    "off" => false,
                    other => {
                        return Err(format!(
                            "invalid --comments '{other}' (allowed: on, off)"
                        ));
                    }
                });
                other_mode_flags = true;
            }
            "--download-options" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                download_options = Some(parse_download_options(&value)?);
                other_mode_flags = true;
            }
            "--video-quality" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                video_quality = parse_video_quality(&value)?;
                video_quality_explicit = true;
                other_mode_flags = true;
            }
            "--access-token-file" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                access_token_file = Some(require_non_empty_path(value, name)?);
                other_mode_flags = true;
            }
            "--refresh-token-file" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                refresh_token_file = Some(require_non_empty_path(value, name)?);
                other_mode_flags = true;
            }
            "--client-id-file" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                client_id_file = Some(require_non_empty_path(value, name)?);
                other_mode_flags = true;
            }
            "--config" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                config = Some(require_non_empty_path(value, name)?);
            }
            "--make-book" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    return Err("--make-book requires a non-empty tag".to_string());
                }
                make_book = Some(trimmed.to_string());
            }
            "--blog" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    return Err("--blog requires a non-empty value".to_string());
                }
                blog = Some(trimmed.to_string());
            }
            "--book-format" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                book_format = Some(parse_book_formats(&value)?);
            }
            "--book-title" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                book_title = Some(value);
            }
            "--book-dir" => {
                let value = take_value(args, &mut i, name, inline_value)?;
                book_dir = Some(require_non_empty_path(value, name)?);
            }
            "--fetch" => {
                if inline_value.is_some() {
                    return Err("flag '--fetch' does not take a value".to_string());
                }
                fetch = true;
            }
            _ => return Err(format!("unknown flag '{arg}'")),
        }
        i += 1;
    }

    let _ = video_quality_explicit;

    if refresh_token_file.is_some() != client_id_file.is_some() {
        return Err(
            "--refresh-token-file and --client-id-file must be specified together".to_string(),
        );
    }

    let download_mode = !urls.is_empty() || !urls_files.is_empty();
    let list_mode = list_tags;
    let book_mode = make_book.is_some();
    let mode_count = download_mode as u8 + list_mode as u8 + book_mode as u8;
    if mode_count > 1 {
        return Err(
            "--url/--urls-file, --list-tags and --make-book are mutually exclusive".to_string(),
        );
    }

    if !book_mode && (book_format.is_some() || book_title.is_some() || book_dir.is_some()) {
        return Err("--book-format, --book-title and --book-dir require --make-book".to_string());
    }

    if fetch && !book_mode {
        return Err("--fetch is only valid with --make-book".to_string());
    }
    if fetch && blog.is_none() {
        return Err("--fetch requires --blog".to_string());
    }

    if blog.is_some() && !(book_mode || list_mode) {
        return Err("--blog is only valid with --list-tags or --make-book".to_string());
    }

    if mode_count == 0 {
        if other_mode_flags || make_book.is_some() || list_tags {
            return Err(
                "no mode selected: use --url/--urls-file, --list-tags or --make-book".to_string(),
            );
        }
        return Ok(ParseOutcome::Interactive { config });
    }

    if download_mode {
        if offset_url.is_some() && urls.len() > 1 {
            return Err("--offset-url is allowed only with exactly one URL".to_string());
        }
        return Ok(ParseOutcome::Download(DownloadArgs {
            urls,
            urls_files,
            offset_url,
            download_path,
            posts_limit,
            comments,
            download_options: download_options.unwrap_or_else(default_download_options),
            video_quality,
            access_token_file,
            refresh_token_file,
            client_id_file,
            config,
            json,
        }));
    }

    let common = CommonOptions {
        config,
        download_path,
    };

    if list_mode {
        return Ok(ParseOutcome::ListTags(ListTagsArgs { common, blog }));
    }

    let tag = make_book.unwrap_or_default();
    Ok(ParseOutcome::MakeBook(MakeBookArgs {
        common,
        blog,
        tag,
        formats: book_format.unwrap_or_else(|| vec![BookFormat::Fb2]),
        book_title,
        book_dir,
        json,
        fetch,
        access_token_file,
        refresh_token_file,
        client_id_file,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<ParseOutcome, String> {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        parse_args(&owned)
    }

    fn download(args: &[&str]) -> DownloadArgs {
        match parse(args).unwrap() {
            ParseOutcome::Download(d) => d,
            other => panic!("expected download, got {other:?}"),
        }
    }

    #[test]
    fn empty_arguments_are_interactive() {
        assert!(matches!(
            parse(&[]).unwrap(),
            ParseOutcome::Interactive { config: None }
        ));
    }

    #[test]
    fn help_anywhere() {
        assert!(matches!(parse(&["--help"]).unwrap(), ParseOutcome::Help));
        assert!(matches!(parse(&["-h"]).unwrap(), ParseOutcome::Help));
        assert!(matches!(
            parse(&["--url", "x", "--help"]).unwrap(),
            ParseOutcome::Help
        ));
    }

    #[test]
    fn download_defaults_all_options_and_ultra_hd() {
        let args = download(&["--url", "https://boosty.to/blog/posts/1"]);
        assert_eq!(args.urls, vec!["https://boosty.to/blog/posts/1"]);
        assert_eq!(args.download_options.len(), 5);
        for opt in [
            DownloadOption::Video,
            DownloadOption::Audio,
            DownloadOption::Images,
            DownloadOption::Texts,
            DownloadOption::Files,
        ] {
            assert!(args.download_options.contains(&opt));
        }
        assert_eq!(args.video_quality, VideoQualityCeiling::UltraHd);
        assert_eq!(args.posts_limit, None);
        assert_eq!(args.comments, None);
        assert!(!args.json);
        assert!(args.urls_files.is_empty());
        assert!(args.access_token_file.is_none());
    }

    #[test]
    fn repeated_comma_urls_and_equals_values() {
        let args = download(&[
            "--url=https://boosty.to/a,https://boosty.to/b",
            "--url",
            "https://boosty.to/c/posts/1",
            "--urls-file=/tmp/urls.txt",
            "--download-path=/tmp/dl",
            "--posts-limit=7",
            "--comments=off",
            "--download-options=video, texts",
            "--video-quality=low",
            "--access-token-file=/tmp/a",
            "--refresh-token-file",
            "/tmp/r",
            "--client-id-file=/tmp/c",
            "--config=/tmp/config.json",
            "--json",
        ]);
        assert_eq!(
            args.urls,
            vec![
                "https://boosty.to/a",
                "https://boosty.to/b",
                "https://boosty.to/c/posts/1"
            ]
        );
        assert_eq!(args.urls_files, vec![PathBuf::from("/tmp/urls.txt")]);
        assert_eq!(args.download_path, Some(PathBuf::from("/tmp/dl")));
        assert_eq!(args.posts_limit, Some(7));
        assert_eq!(args.comments, Some(false));
        assert!(args.download_options.contains(&DownloadOption::Video));
        assert!(args.download_options.contains(&DownloadOption::Texts));
        assert!(!args.download_options.contains(&DownloadOption::Audio));
        assert_eq!(args.video_quality, VideoQualityCeiling::Low);
        assert_eq!(args.access_token_file, Some(PathBuf::from("/tmp/a")));
        assert_eq!(args.refresh_token_file, Some(PathBuf::from("/tmp/r")));
        assert_eq!(args.client_id_file, Some(PathBuf::from("/tmp/c")));
        assert_eq!(args.config, Some(PathBuf::from("/tmp/config.json")));
        assert!(args.json);
    }

    #[test]
    fn offset_url_allowed_only_with_single_url() {
        let args = download(&[
            "--url",
            "https://boosty.to/blog",
            "--offset-url",
            "https://boosty.to/blog/posts/5",
        ]);
        assert_eq!(
            args.offset_url.as_deref(),
            Some("https://boosty.to/blog/posts/5")
        );
        assert!(parse(&[
            "--url",
            "https://boosty.to/blog",
            "--url",
            "https://boosty.to/other",
            "--offset-url",
            "https://boosty.to/blog/posts/5",
        ])
        .is_err());
        assert!(parse(&[
            "--url",
            "https://boosty.to/blog,https://boosty.to/other",
            "--offset-url",
            "https://boosty.to/blog/posts/5",
        ])
        .is_err());
    }

    #[test]
    fn parser_errors_on_bad_flags_and_values() {
        for bad in [
            vec!["--bogus"],
            vec!["positional"],
            vec!["--url"],
            vec!["--url=,https://boosty.to/a"],
            vec!["--url", "https://boosty.to/a", "--posts-limit", "0"],
            vec!["--url", "https://boosty.to/a", "--posts-limit", "-1"],
            vec!["--url", "https://boosty.to/a", "--posts-limit", "abc"],
            vec!["--url", "https://boosty.to/a", "--comments", "yes"],
            vec!["--url", "https://boosty.to/a", "--download-options", ""],
            vec!["--url", "https://boosty.to/a", "--download-options", "video,bogus"],
            vec!["--url", "https://boosty.to/a", "--download-options", "video,"],
            vec!["--url", "https://boosty.to/a", "--video-quality", "8k"],
            vec!["--url", "https://boosty.to/a", "--json=1"],
            vec!["--url", "https://boosty.to/a", "--refresh-token-file", "/tmp/r"],
            vec!["--url", "https://boosty.to/a", "--client-id-file", "/tmp/c"],
            vec!["--url", "https://boosty.to/a", "--list-tags"],
            vec!["--url", "https://boosty.to/a", "--make-book", "tag"],
            vec!["--urls-file", "/tmp/u", "--make-book", "tag"],
            vec!["--list-tags", "--make-book", "tag"],
            vec!["--list-tags", "--book-format", "fb2"],
            vec!["--list-tags", "--book-title", "T"],
            vec!["--list-tags", "--book-dir", "/tmp/books"],
            vec!["--url", "https://boosty.to/a", "--book-title", "T"],
            vec!["--url", "https://boosty.to/a", "--blog", "author"],
            vec!["--config", "/tmp/c", "--posts-limit", "5"],
            vec!["--make-book"],
            vec!["--make-book", "   "],
            vec!["--book-format", "pdf", "--make-book", "t"],
            vec!["--book-format", "fb2,", "--make-book", "t"],
            vec!["--fetch"],
            vec!["--fetch", "--url", "https://boosty.to/a"],
            vec!["--list-tags", "--fetch", "--blog", "b"],
            vec!["--make-book", "t", "--fetch"],
            vec!["--make-book", "t", "--fetch", "--blog", "   "],
            vec!["--fetch=1", "--make-book", "t", "--blog", "b"],
        ] {
            assert!(parse(&bad).is_err(), "expected error for {bad:?}");
        }
    }

    #[test]
    fn list_tags_and_make_book_parsing() {
        match parse(&[
            "--list-tags",
            "--blog",
            "author",
            "--download-path",
            "/tmp/lib",
            "--config",
            "/tmp/cfg.json",
        ])
        .unwrap()
        {
            ParseOutcome::ListTags(args) => {
                assert_eq!(args.blog.as_deref(), Some("author"));
                assert_eq!(args.common.download_path, Some(PathBuf::from("/tmp/lib")));
                assert_eq!(args.common.config, Some(PathBuf::from("/tmp/cfg.json")));
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse(&[
            "--make-book=Тег",
            "--blog=author",
            "--book-format=fb2,epub",
            "--book-title={tag} — {author}",
            "--book-dir=/tmp/out",
            "--download-path=/tmp/lib",
            "--json",
        ])
        .unwrap()
        {
            ParseOutcome::MakeBook(args) => {
                assert_eq!(args.tag, "Тег");
                assert_eq!(args.blog.as_deref(), Some("author"));
                assert_eq!(args.formats, vec![BookFormat::Fb2, BookFormat::Epub]);
                assert_eq!(args.book_title.as_deref(), Some("{tag} — {author}"));
                assert_eq!(args.book_dir, Some(PathBuf::from("/tmp/out")));
                assert_eq!(args.common.download_path, Some(PathBuf::from("/tmp/lib")));
                assert!(args.json);
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse(&["--make-book", "tag"]).unwrap() {
            ParseOutcome::MakeBook(args) => {
                assert_eq!(args.formats, vec![BookFormat::Fb2]);
                assert_eq!(args.book_title, None);
                assert_eq!(args.book_dir, None);
                assert!(!args.json);
                assert!(!args.fetch);
                assert!(args.access_token_file.is_none());
                assert!(args.refresh_token_file.is_none());
                assert!(args.client_id_file.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse(&[
            "--make-book",
            "эа",
            "--fetch",
            "--blog",
            "craftyfox",
            "--book-format",
            "fb2,epub",
            "--access-token-file",
            "/tmp/access",
            "--refresh-token-file",
            "/tmp/refresh",
            "--client-id-file",
            "/tmp/client",
            "--config",
            "/tmp/cfg.json",
            "--json",
        ])
        .unwrap()
        {
            ParseOutcome::MakeBook(args) => {
                assert_eq!(args.tag, "эа");
                assert!(args.fetch);
                assert_eq!(args.blog.as_deref(), Some("craftyfox"));
                assert_eq!(args.formats, vec![BookFormat::Fb2, BookFormat::Epub]);
                assert_eq!(args.access_token_file, Some(PathBuf::from("/tmp/access")));
                assert_eq!(args.refresh_token_file, Some(PathBuf::from("/tmp/refresh")));
                assert_eq!(args.client_id_file, Some(PathBuf::from("/tmp/client")));
                assert_eq!(args.common.config, Some(PathBuf::from("/tmp/cfg.json")));
                assert!(args.json);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn interactive_only_accepts_config() {
        assert!(matches!(
            parse(&["--config", "/tmp/c"]).unwrap(),
            ParseOutcome::Interactive { config: Some(_) }
        ));
        assert!(parse(&["--download-path", "/tmp/d"]).is_ok());
        assert!(parse(&["--config", "/tmp/c", "--posts-limit", "1"]).is_err());
    }
}
