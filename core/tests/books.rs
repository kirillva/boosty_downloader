use boosty_downloader_core::book::read_stored_zip;
use serde_json::json;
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
        "boosty_books_{tag}_{}_{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_post(
    library: &Path,
    blog: &str,
    folder: &str,
    post_id: &str,
    title: &str,
    created_at: i64,
    author: &str,
    tags: &[&str],
    body: serde_json::Value,
) {
    let dir = library.join(blog).join(folder);
    fs::create_dir_all(&dir).unwrap();
    let post = json!({
        "post_id": post_id,
        "title": title,
        "created_at": created_at,
        "author": author,
        "blog": blog,
        "tags": tags,
        "body": body,
        "comments": []
    });
    fs::write(dir.join("post.json"), serde_json::to_vec(&post).unwrap()).unwrap();
}

fn make_fixture_library(library: &Path) {
    write_post(
        library,
        "author1",
        "2024.01.01 First [p1]",
        "p1",
        "First Post",
        100,
        "Ann",
        &["Тег", "Общее"],
        json!([
            {"Text": {"text": "A & <B> \"C\"", "style": "Unstyled"}},
            "ParagraphBreak",
            {"Text": {"text": "bold", "style": "Bold"}},
            {"Text": {"text": "italic", "style": "Italic"}},
            "ParagraphBreak",
            {"Link": {"text": "site", "url": "https://example.com/?a=1&b=2"}},
            "ParagraphBreak",
            {"List": {"ordered": true, "items": [[{"Text": {"text": "one", "style": "Unstyled"}}], [{"Text": {"text": "two", "style": "Unstyled"}}]]}},
            {"List": {"ordered": false, "items": [[{"Text": {"text": "bullet", "style": "Unstyled"}}]]}},
            {"Image": {"rel": "img.jpg", "alt": "pic"}},
            {"Smile": {"rel": "s.png", "alt": "smile"}},
            {"VideoFile": {"rel": "v.mp4"}},
            {"Audio": {"rel": "a.mp3"}},
            {"FileLink": {"rel": "f.pdf", "title": "Doc"}},
            {"Embed": {"iframe_src": null, "watch_url": "https://youtu.be/x", "watch_label": "watch"}},
            {"Embed": {"iframe_src": null, "watch_url": "", "watch_label": ""}}
        ]),
    );
    write_post(
        library,
        "author1",
        "2024.01.02 Second [p2]",
        "p2",
        "Second & <Post>",
        200,
        "Ann",
        &["тег"],
        json!([{"Text": {"text": "Second body", "style": "Unstyled"}}]),
    );
    write_post(
        library,
        "author2",
        "2024.01.03 Third [p3]",
        "p3",
        "Third",
        150,
        "",
        &["ТЕГ"],
        json!([{"Text": {"text": "Third body", "style": "Unstyled"}}]),
    );
    write_post(
        library,
        "author1",
        "2024.01.00 Other [p4]",
        "p4",
        "Other",
        50,
        "Ann",
        &["другой"],
        json!([]),
    );
    // Old post folder without post.json: skipped with a warning.
    let old = library.join("author1").join("2024.01.00 Old [old]");
    fs::create_dir_all(&old).unwrap();
    fs::write(old.join("index.html"), "<html></html>").unwrap();
}

fn parse_stdout_json(out: &Output) -> serde_json::Value {
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "expected one JSON line, got: {stdout:?}");
    serde_json::from_str(lines[0]).expect("stdout is not valid JSON")
}

#[test]
fn list_tags_json_fixture_sorting_filter_and_empty_library() {
    let dir = temp_dir("tags");
    let lib = dir.join("lib");
    make_fixture_library(&lib);

    let out = run(&["--list-tags", "--download-path", &lib.to_string_lossy()]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let value = parse_stdout_json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(Path::new(value["download_path"].as_str().unwrap()), lib.as_path());
    let tags = value["tags"].as_array().unwrap();
    assert_eq!(tags.len(), 3);
    let names: Vec<&str> = tags.iter().map(|t| t["tag"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["другой", "Общее", "Тег"]);

    let tegl = tags.iter().find(|t| t["tag"] == "Тег").unwrap();
    assert_eq!(tegl["posts"], 3);
    assert_eq!(tegl["blogs"], json!(["author1", "author2"]));
    let obshee = tags.iter().find(|t| t["tag"] == "Общее").unwrap();
    assert_eq!(obshee["posts"], 1);
    assert_eq!(obshee["blogs"], json!(["author1"]));

    let out = run(&[
        "--list-tags",
        "--download-path",
        &lib.to_string_lossy(),
        "--blog",
        "author2",
    ]);
    assert!(out.status.success());
    let filtered = parse_stdout_json(&out);
    assert_eq!(
        filtered["tags"],
        json!([{"tag": "ТЕГ", "posts": 1, "blogs": ["author2"]}])
    );

    let empty = dir.join("empty");
    fs::create_dir_all(&empty).unwrap();
    let out = run(&["--list-tags", "--download-path", &empty.to_string_lossy()]);
    assert!(out.status.success());
    let value = parse_stdout_json(&out);
    assert_eq!(value["tags"], json!([]));
    assert_eq!(Path::new(value["download_path"].as_str().unwrap()), empty.as_path());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn make_book_fb2_and_epub_json_fixture() {
    let dir = temp_dir("make");
    let lib = dir.join("lib");
    make_fixture_library(&lib);

    let out = run(&[
        "--make-book",
        "тег",
        "--download-path",
        &lib.to_string_lossy(),
        "--book-format",
        "fb2,epub",
        "--json",
    ]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("skipped 1"), "{stderr}");
    assert!(stderr.contains("post.json"), "{stderr}");

    let value = parse_stdout_json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(Path::new(value["download_path"].as_str().unwrap()), lib.as_path());
    let books = value["books"].as_array().unwrap();
    assert_eq!(books.len(), 2);

    let book1 = books.iter().find(|b| b["blog"] == "author1").unwrap();
    assert_eq!(book1["tag"], "Тег");
    assert_eq!(book1["title"], "Тег");
    assert_eq!(book1["author"], "Ann");
    assert_eq!(book1["posts"], 2);
    let files1 = book1["files"].as_array().unwrap();
    assert_eq!(files1.len(), 2);
    let fb2_path = PathBuf::from(files1[0].as_str().unwrap());
    let epub_path = PathBuf::from(files1[1].as_str().unwrap());
    assert!(fb2_path.is_absolute());
    assert!(epub_path.is_absolute());
    assert!(fb2_path.file_name().unwrap().to_string_lossy().ends_with("Ann - Teg.fb2"));
    assert!(epub_path.file_name().unwrap().to_string_lossy().ends_with("Ann - Teg.epub"));
    assert!(fb2_path.is_file());
    assert!(epub_path.is_file());

    let fb2 = fs::read_to_string(&fb2_path).unwrap();
    assert!(fb2.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
    assert!(fb2.contains("<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\""));
    assert!(fb2.contains("<title-info>"));
    assert!(fb2.contains("<genre>prose</genre>"));
    assert!(fb2.contains("<nickname>Ann</nickname>"));
    assert!(fb2.contains("<book-title>Тег</book-title>"));
    assert!(fb2.contains("<lang>ru</lang>"));
    assert!(fb2.contains("<program-used>boosty_downloader</program-used>"));
    assert_eq!(fb2.matches("<section>").count(), 2);
    assert!(fb2.find("First Post").unwrap() < fb2.find("Second &amp; &lt;Post&gt;").unwrap());
    assert!(fb2.contains("A &amp; &lt;B&gt; &quot;C&quot;"));
    assert!(fb2.contains("<strong>bold</strong>"));
    assert!(fb2.contains("<emphasis>italic</emphasis>"));
    assert!(fb2.contains("<a l:href=\"https://example.com/?a=1&amp;b=2\">site</a>"));
    assert!(fb2.contains("1. "));
    assert!(fb2.contains("2. "));
    assert!(fb2.contains("• "));
    assert!(fb2.contains("[изображение: pic]"));
    assert!(fb2.contains("smile"));
    assert!(fb2.contains("[файл: v.mp4]"));
    assert!(fb2.contains("[файл: a.mp3]"));
    assert!(fb2.contains("[файл: Doc (f.pdf)]"));
    assert!(fb2.contains("[видео: https://youtu.be/x]"));
    assert!(fb2.contains("[встраиваемый блок]"));

    let epub = read_stored_zip(&fs::read(&epub_path).unwrap()).unwrap();
    assert_eq!(epub[0].name, "mimetype");
    assert_eq!(epub[0].method, 0);
    assert_eq!(epub[0].data, b"application/epub+zip");
    let names: Vec<&str> = epub.iter().map(|e| e.name.as_str()).collect();
    assert!(names.contains(&"META-INF/container.xml"));
    assert!(names.contains(&"OEBPS/content.opf"));
    assert!(names.contains(&"OEBPS/nav.xhtml"));
    assert!(names.contains(&"OEBPS/text/post-001.xhtml"));
    assert!(names.contains(&"OEBPS/text/post-002.xhtml"));
    let entry = |name: &str| -> String {
        String::from_utf8(
            epub.iter()
                .find(|e| e.name == name)
                .unwrap()
                .data
                .clone(),
        )
        .unwrap()
    };
    let opf = entry("OEBPS/content.opf");
    assert!(opf.contains("<dc:title>Тег</dc:title>"));
    assert!(opf.contains("<dc:creator>Ann</dc:creator>"));
    assert!(opf.contains("<dc:language>ru</dc:language>"));
    assert!(opf.find("idref=\"post-001\"").unwrap() < opf.find("idref=\"post-002\"").unwrap());
    let nav = entry("OEBPS/nav.xhtml");
    assert!(nav.find("First Post").unwrap() < nav.find("Second &amp; &lt;Post&gt;").unwrap());
    let chapter1 = entry("OEBPS/text/post-001.xhtml");
    assert!(chapter1.contains("<h1>First Post</h1>"));
    assert!(chapter1.contains("<strong>bold</strong>"));
    assert!(chapter1.contains("<em>italic</em>"));
    assert!(chapter1.contains("<a href=\"https://example.com/?a=1&amp;b=2\">site</a>"));
    assert!(chapter1.contains("<ol>"));
    assert!(chapter1.contains("<ul>"));
    assert!(chapter1.contains("<li>one</li>"));
    let chapter2 = entry("OEBPS/text/post-002.xhtml");
    assert!(chapter2.contains("<h1>Second &amp; &lt;Post&gt;</h1>"));

    let book2 = books.iter().find(|b| b["blog"] == "author2").unwrap();
    assert_eq!(book2["tag"], "Тег");
    assert_eq!(book2["author"], "author2");
    assert_eq!(book2["title"], "Тег");
    assert_eq!(book2["posts"], 1);
    assert!(Path::new(book2["files"][0].as_str().unwrap()).is_file());
    assert!(
        book2["files"][0]
            .as_str()
            .unwrap()
            .ends_with("author2 - Teg.fb2")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn make_book_custom_title_dir_blog_filter_and_human_output() {
    let dir = temp_dir("custom");
    let lib = dir.join("lib");
    make_fixture_library(&lib);
    let out_dir = dir.join("out-books");

    let out = run(&[
        "--make-book",
        "ТЕГ",
        "--blog",
        "author2",
        "--download-path",
        &lib.to_string_lossy(),
        "--book-format",
        "epub",
        "--book-title",
        "{tag} — {blog} ({author})",
        "--book-dir",
        &out_dir.to_string_lossy(),
        "--json",
    ]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let value = parse_stdout_json(&out);
    let books = value["books"].as_array().unwrap();
    assert_eq!(books.len(), 1);
    let book = &books[0];
    assert_eq!(book["blog"], "author2");
    assert_eq!(book["tag"], "ТЕГ");
    assert_eq!(book["author"], "author2");
    assert_eq!(book["title"], "ТЕГ — author2 (author2)");
    let file = PathBuf::from(book["files"][0].as_str().unwrap());
    assert!(file.is_absolute());
    assert!(file.starts_with(fs::canonicalize(&out_dir).unwrap_or(out_dir.clone())));
    assert!(file.is_file());
    assert_eq!(
        file.file_name().unwrap().to_string_lossy(),
        "author2 - TEG — author2 (author2).epub"
    );

    let out = run(&[
        "--make-book",
        "тег",
        "--blog",
        "author2",
        "--download-path",
        &lib.to_string_lossy(),
        "--book-format",
        "fb2",
        "--book-dir",
        &out_dir.to_string_lossy(),
    ]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "stdout: {stdout:?}");
    assert!(lines[0].starts_with("book: "));
    assert!(lines[0].ends_with(" (1 posts)"));
    assert!(lines[0].contains("author2 - TEG.fb2"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn offline_make_book_ignores_token_files_and_never_needs_network() {
    let dir = temp_dir("offline_tokens");
    let lib = dir.join("lib");
    make_fixture_library(&lib);
    let missing_token = dir.join("no-such-token-file");

    let out = run(&[
        "--make-book",
        "тег",
        "--book-format",
        "fb2,epub",
        "--download-path",
        &lib.to_string_lossy(),
        "--access-token-file",
        &missing_token.to_string_lossy(),
        "--json",
    ]);
    assert!(out.status.success(), "stderr: {}", String::from_utf8_lossy(&out.stderr));
    let value = parse_stdout_json(&out);
    assert_eq!(value["ok"], true);
    let books = value["books"].as_array().unwrap();
    let book1 = books.iter().find(|b| b["blog"] == "author1").unwrap();
    assert_eq!(book1["title"], "Тег");
    assert!(
        book1["files"][0]
            .as_str()
            .unwrap()
            .ends_with("Ann - Teg.fb2")
    );
    assert!(
        book1["files"][1]
            .as_str()
            .unwrap()
            .ends_with("Ann - Teg.epub")
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn make_book_no_posts_exit_1_and_creates_no_files() {
    let dir = temp_dir("none");
    let lib = dir.join("lib");
    make_fixture_library(&lib);
    let out_dir = dir.join("no-books");

    let out = run(&[
        "--make-book",
        "нет-такого-тега",
        "--download-path",
        &lib.to_string_lossy(),
        "--book-format",
        "fb2,epub",
        "--book-dir",
        &out_dir.to_string_lossy(),
        "--json",
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("No posts with tag 'нет-такого-тега'"), "{stderr}");
    assert!(!out_dir.exists());

    let _ = fs::remove_dir_all(&dir);
}
