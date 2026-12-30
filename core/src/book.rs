use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use tokio::fs;

use crate::library::{self, LibraryPost};
use crate::log_warn;
use crate::post_page::{Block, TextStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BookFormat {
    Fb2,
    Epub,
}

impl BookFormat {
    pub fn extension(self) -> &'static str {
        match self {
            BookFormat::Fb2 => "fb2",
            BookFormat::Epub => "epub",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BookSummary {
    pub tag: String,
    pub blog: String,
    pub title: String,
    pub author: String,
    pub posts: usize,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BooksOutput {
    pub ok: bool,
    pub download_path: String,
    pub books: Vec<BookSummary>,
}

pub fn absolutize(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

const MAX_FILENAME_CHARS: usize = 120;

/// Transliterate Cyrillic (Russian and Ukrainian) letters to Latin for book
/// file names. ASCII and other characters are left unchanged.
pub fn transliterate_to_latin(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped: &str = match ch {
            'а' => "a",
            'б' => "b",
            'в' => "v",
            'г' => "g",
            'д' => "d",
            'е' => "e",
            'ё' => "e",
            'ж' => "zh",
            'з' => "z",
            'и' => "i",
            'й' => "y",
            'к' => "k",
            'л' => "l",
            'м' => "m",
            'н' => "n",
            'о' => "o",
            'п' => "p",
            'р' => "r",
            'с' => "s",
            'т' => "t",
            'у' => "u",
            'ф' => "f",
            'х' => "kh",
            'ц' => "ts",
            'ч' => "ch",
            'ш' => "sh",
            'щ' => "shch",
            'ъ' => "",
            'ы' => "y",
            'ь' => "",
            'э' => "e",
            'ю' => "yu",
            'я' => "ya",
            'А' => "A",
            'Б' => "B",
            'В' => "V",
            'Г' => "G",
            'Д' => "D",
            'Е' => "E",
            'Ё' => "E",
            'Ж' => "Zh",
            'З' => "Z",
            'И' => "I",
            'Й' => "Y",
            'К' => "K",
            'Л' => "L",
            'М' => "M",
            'Н' => "N",
            'О' => "O",
            'П' => "P",
            'Р' => "R",
            'С' => "S",
            'Т' => "T",
            'У' => "U",
            'Ф' => "F",
            'Х' => "Kh",
            'Ц' => "Ts",
            'Ч' => "Ch",
            'Ш' => "Sh",
            'Щ' => "Shch",
            'Ъ' => "",
            'Ы' => "Y",
            'Ь' => "",
            'Э' => "E",
            'Ю' => "Yu",
            'Я' => "Ya",
            'і' => "i",
            'І' => "I",
            'ї' => "yi",
            'Ї' => "Yi",
            'є' => "ye",
            'Є' => "Ye",
            'ґ' => "g",
            'Ґ' => "G",
            _ => {
                out.push(ch);
                continue;
            }
        };
        out.push_str(mapped);
    }
    out
}

/// Sanitize a book filename stem: forbidden characters and controls -> `_`,
/// collapse spaces, trim trailing dots/spaces, limit to 120 chars, empty -> `book`.
pub fn sanitize_book_filename(name: &str) -> String {
    let mut out = String::new();
    let mut last_space = false;
    for ch in name.chars() {
        if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control() {
            out.push('_');
            last_space = false;
        } else if ch.is_whitespace() {
            if !out.is_empty() && !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    while out.ends_with(' ') || out.ends_with('.') {
        out.pop();
    }
    if out.chars().count() > MAX_FILENAME_CHARS {
        out = out.chars().take(MAX_FILENAME_CHARS).collect();
        while out.ends_with(' ') || out.ends_with('.') {
            out.pop();
        }
    }
    if out.is_empty() {
        "book".to_string()
    } else {
        out
    }
}

fn filename_with_extension(stem: &str, ext: &str) -> String {
    let max_stem = MAX_FILENAME_CHARS.saturating_sub(ext.len() + 1);
    let mut limited: String = stem.chars().take(max_stem).collect();
    while limited.ends_with(' ') || limited.ends_with('.') {
        limited.pop();
    }
    if limited.is_empty() {
        limited = "book".to_string();
    }
    format!("{limited}.{ext}")
}

pub fn xml_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn compute_book_author(posts: &[LibraryPost], blog: &str) -> String {
    let mut authors: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for post in posts {
        let author = post.author.trim();
        if !author.is_empty() && seen.insert(author.to_string()) {
            authors.push(author.to_string());
        }
    }
    if authors.is_empty() {
        blog.to_string()
    } else {
        authors.join(", ")
    }
}

pub fn build_book_title(
    template: Option<&str>,
    tag: &str,
    author: &str,
    blog: &str,
) -> String {
    match template {
        Some(template) => template
            .replace("{tag}", tag)
            .replace("{author}", author)
            .replace("{blog}", blog),
        None => tag.to_string(),
    }
}

// ---------------------------------------------------------------------------
// FB2
// ---------------------------------------------------------------------------

fn fb2_inline(block: &Block) -> String {
    match block {
        Block::Text { text, style } => match style {
            TextStyle::Unstyled => xml_escape(text),
            TextStyle::Bold => format!("<strong>{}</strong>", xml_escape(text)),
            TextStyle::Italic => format!("<emphasis>{}</emphasis>", xml_escape(text)),
        },
        Block::Link { text, url } => format!(
            "<a l:href=\"{}\">{}</a>",
            xml_escape(url),
            xml_escape(text)
        ),
        Block::Smile { alt, .. } => xml_escape(alt),
        _ => String::new(),
    }
}

fn is_inline(block: &Block) -> bool {
    matches!(
        block,
        Block::Text { .. } | Block::Link { .. } | Block::Smile { .. }
    )
}

fn flush_paragraph(out: &mut String, buf: &mut String) {
    if !buf.is_empty() {
        out.push_str("<p>");
        out.push_str(buf);
        out.push_str("</p>\n");
        buf.clear();
    }
}

fn fb2_plain_block_text(block: &Block) -> Option<String> {
    match block {
        Block::Image { alt, .. } => Some(format!("[изображение: {alt}]")),
        Block::VideoFile { rel } | Block::Audio { rel } => Some(format!("[файл: {rel}]")),
        Block::Embed { watch_url, .. } => {
            if watch_url.trim().is_empty() {
                Some("[встраиваемый блок]".to_string())
            } else {
                Some(format!("[видео: {watch_url}]"))
            }
        }
        _ => None,
    }
}

fn fb2_list(ordered: bool, items: &[Vec<Block>], depth: usize, out: &mut String) {
    for (index, group) in items.iter().enumerate() {
        let marker = if ordered {
            format!("{}. ", index + 1)
        } else {
            "• ".to_string()
        };
        let indent = "  ".repeat(depth);
        let mut content = String::new();
        let mut nested: Vec<(bool, &[Vec<Block>])> = Vec::new();
        for block in group {
            if is_inline(block) {
                content.push_str(&fb2_inline(block));
            } else if matches!(block, Block::ParagraphBreak) {
                content.push(' ');
            } else if let Block::List {
                ordered: nested_ordered,
                items: nested_items,
            } = block
            {
                nested.push((*nested_ordered, nested_items.as_slice()));
            } else if let Some(text) = fb2_plain_block_text(block) {
                content.push_str(&xml_escape(&text));
            }
        }
        out.push_str(&format!(
            "<p>{}{}{}</p>\n",
            xml_escape(&indent),
            xml_escape(&marker),
            content
        ));
        for (nested_ordered, nested_items) in nested {
            fb2_list(nested_ordered, nested_items, depth + 1, out);
        }
    }
}

pub fn fb2_blocks(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut paragraph = String::new();
    for block in blocks {
        if is_inline(block) {
            paragraph.push_str(&fb2_inline(block));
            continue;
        }
        match block {
            Block::ParagraphBreak => flush_paragraph(&mut out, &mut paragraph),
            Block::Image { alt, .. } => {
                flush_paragraph(&mut out, &mut paragraph);
                out.push_str(&format!(
                    "<p>{}</p>\n",
                    xml_escape(&format!("[изображение: {alt}]"))
                ));
            }
            Block::VideoFile { rel } | Block::Audio { rel } => {
                flush_paragraph(&mut out, &mut paragraph);
                out.push_str(&format!(
                    "<p>{}</p>\n",
                    xml_escape(&format!("[файл: {rel}]"))
                ));
            }
            Block::FileLink { rel, title } => {
                flush_paragraph(&mut out, &mut paragraph);
                let note = format!("[файл: {title} ({rel})]");
                out.push_str(&format!(
                    "<p><a l:href=\"{}\">{}</a></p>\n",
                    xml_escape(rel),
                    xml_escape(&note)
                ));
            }
            Block::Embed { watch_url, .. } => {
                flush_paragraph(&mut out, &mut paragraph);
                let note = if watch_url.trim().is_empty() {
                    "[встраиваемый блок]".to_string()
                } else {
                    format!("[видео: {watch_url}]")
                };
                out.push_str(&format!("<p>{}</p>\n", xml_escape(&note)));
            }
            Block::List { ordered, items } => {
                flush_paragraph(&mut out, &mut paragraph);
                fb2_list(*ordered, items, 0, &mut out);
            }
            _ => {}
        }
    }
    flush_paragraph(&mut out, &mut paragraph);
    out
}

pub fn build_fb2(
    book_title: &str,
    author: &str,
    blog: &str,
    tag: &str,
    posts: &[LibraryPost],
) -> String {
    let date = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let identifier = xml_escape(&format!("boosty-{blog}-{tag}"));
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    out.push_str(
        "<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\" \
         xmlns:l=\"http://www.w3.org/1999/xlink\">\n",
    );
    out.push_str("<description>\n<title-info>\n");
    out.push_str("<genre>prose</genre>\n");
    out.push_str(&format!(
        "<author><nickname>{}</nickname></author>\n",
        xml_escape(author)
    ));
    out.push_str(&format!(
        "<book-title>{}</book-title>\n",
        xml_escape(book_title)
    ));
    out.push_str("<lang>ru</lang>\n");
    out.push_str("</title-info>\n<document-info>\n");
    out.push_str("<program-used>boosty_downloader</program-used>\n");
    out.push_str(&format!(
        "<date value=\"{date}\">{date}</date>\n"
    ));
    out.push_str(&format!("<id>{identifier}</id>\n"));
    out.push_str("</document-info>\n</description>\n");
    out.push_str("<body>\n");
    out.push_str(&format!(
        "<title><p>{}</p></title>\n",
        xml_escape(book_title)
    ));
    for post in posts {
        out.push_str("<section>\n");
        out.push_str(&format!(
            "<title><p>{}</p></title>\n",
            xml_escape(&post.title)
        ));
        out.push_str(&fb2_blocks(&post.body));
        out.push_str("</section>\n");
    }
    out.push_str("</body>\n</FictionBook>\n");
    out
}

// ---------------------------------------------------------------------------
// EPUB
// ---------------------------------------------------------------------------

fn epub_inline(block: &Block) -> String {
    match block {
        Block::Text { text, style } => match style {
            TextStyle::Unstyled => xml_escape(text),
            TextStyle::Bold => format!("<strong>{}</strong>", xml_escape(text)),
            TextStyle::Italic => format!("<em>{}</em>", xml_escape(text)),
        },
        Block::Link { text, url } => format!(
            "<a href=\"{}\">{}</a>",
            xml_escape(url),
            xml_escape(text)
        ),
        Block::Smile { alt, .. } => xml_escape(alt),
        _ => String::new(),
    }
}

fn epub_block_note(block: &Block) -> Option<String> {
    match block {
        Block::Image { alt, .. } => Some(xml_escape(&format!("[изображение: {alt}]"))),
        Block::VideoFile { rel } | Block::Audio { rel } => {
            Some(xml_escape(&format!("[файл: {rel}]")))
        }
        Block::FileLink { rel, title } => {
            let note = format!("[файл: {title} ({rel})]");
            Some(format!(
                "<a href=\"{}\">{}</a>",
                xml_escape(rel),
                xml_escape(&note)
            ))
        }
        Block::Embed { watch_url, .. } => {
            if watch_url.trim().is_empty() {
                Some(xml_escape("[встраиваемый блок]"))
            } else {
                Some(xml_escape(&format!("[видео: {watch_url}]")))
            }
        }
        _ => None,
    }
}

fn epub_list(ordered: bool, items: &[Vec<Block>]) -> String {
    let tag = if ordered { "ol" } else { "ul" };
    let mut out = format!("<{tag}>\n");
    for group in items {
        let mut content = String::new();
        for block in group {
            if is_inline(block) {
                content.push_str(&epub_inline(block));
            } else if matches!(block, Block::ParagraphBreak) {
                content.push_str("<br/>");
            } else if let Block::List {
                ordered: nested_ordered,
                items: nested_items,
            } = block
            {
                content.push_str(&epub_list(*nested_ordered, nested_items));
            } else if let Some(note) = epub_block_note(block) {
                content.push_str(&note);
            }
        }
        out.push_str(&format!("<li>{content}</li>\n"));
    }
    out.push_str(&format!("</{tag}>\n"));
    out
}

pub fn epub_blocks(blocks: &[Block]) -> String {
    let mut out = String::new();
    let mut paragraph = String::new();
    for block in blocks {
        if is_inline(block) {
            paragraph.push_str(&epub_inline(block));
            continue;
        }
        match block {
            Block::ParagraphBreak => flush_paragraph(&mut out, &mut paragraph),
            Block::List { ordered, items } => {
                flush_paragraph(&mut out, &mut paragraph);
                out.push_str(&epub_list(*ordered, items));
            }
            other => {
                if let Some(note) = epub_block_note(other) {
                    flush_paragraph(&mut out, &mut paragraph);
                    out.push_str(&format!("<p>{note}</p>\n"));
                }
            }
        }
    }
    flush_paragraph(&mut out, &mut paragraph);
    out
}

fn post_xhtml(post: &LibraryPost) -> String {
    let title = xml_escape(&post.title);
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" lang=\"ru\" xml:lang=\"ru\">\n\
         <head>\n<meta charset=\"utf-8\"/>\n<title>{title}</title>\n</head>\n\
         <body>\n<h1>{title}</h1>\n{}</body>\n</html>\n",
        epub_blocks(&post.body)
    )
}

pub fn build_epub(
    book_title: &str,
    author: &str,
    blog: &str,
    tag: &str,
    posts: &[LibraryPost],
) -> Vec<u8> {
    let identifier = xml_escape(&format!("boosty-{blog}-{tag}"));
    let title = xml_escape(book_title);
    let author_escaped = xml_escape(author);
    let modified = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();

    let post_names: Vec<String> = (1..=posts.len())
        .map(|idx| format!("post-{idx:03}.xhtml"))
        .collect();

    let mut manifest = String::new();
    manifest.push_str("    <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n");
    for name in &post_names {
        let id = name.trim_end_matches(".xhtml");
        manifest.push_str(&format!(
            "    <item id=\"{id}\" href=\"text/{name}\" media-type=\"application/xhtml+xml\"/>\n"
        ));
    }

    let mut spine = String::new();
    for name in &post_names {
        let id = name.trim_end_matches(".xhtml");
        spine.push_str(&format!("    <itemref idref=\"{id}\"/>\n"));
    }

    let content_opf = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"book-id\">\n\
         <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n\
         <dc:identifier id=\"book-id\">{identifier}</dc:identifier>\n\
         <dc:title>{title}</dc:title>\n\
         <dc:creator>{author_escaped}</dc:creator>\n\
         <dc:language>ru</dc:language>\n\
         <meta property=\"dcterms:modified\">{modified}</meta>\n\
         </metadata>\n\
         <manifest>\n{manifest}</manifest>\n\
         <spine>\n{spine}</spine>\n\
         </package>\n"
    );

    let mut nav_items = String::new();
    for (post, name) in posts.iter().zip(post_names.iter()) {
        nav_items.push_str(&format!(
            "<li><a href=\"text/{name}\">{}</a></li>\n",
            xml_escape(&post.title)
        ));
    }
    let nav_xhtml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"ru\" xml:lang=\"ru\">\n\
         <head>\n<meta charset=\"utf-8\"/>\n<title>{title}</title>\n</head>\n\
         <body>\n\
         <nav epub:type=\"toc\" id=\"toc\">\n<h1>{title}</h1>\n<ol>\n{nav_items}</ol>\n</nav>\n\
         </body>\n</html>\n"
    );

    let container_xml = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n\
  <rootfiles>\n\
    <rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/>\n\
  </rootfiles>\n\
</container>\n";

    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    entries.push((
        "mimetype".to_string(),
        b"application/epub+zip".to_vec(),
    ));
    entries.push((
        "META-INF/container.xml".to_string(),
        container_xml.as_bytes().to_vec(),
    ));
    entries.push(("OEBPS/content.opf".to_string(), content_opf.into_bytes()));
    entries.push(("OEBPS/nav.xhtml".to_string(), nav_xhtml.into_bytes()));
    for (post, name) in posts.iter().zip(post_names.iter()) {
        entries.push((
            format!("OEBPS/text/{name}"),
            post_xhtml(post).into_bytes(),
        ));
    }
    write_stored_zip(&entries)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn write_stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    let dos_time: u16 = 0;
    let dos_date: u16 = ((2024u16 - 1980) << 9) | (1 << 5) | 1;

    for (name, data) in entries {
        let local_offset = out.len() as u32;
        let name_bytes = name.as_bytes();
        let crc = crc32(data);
        let size = data.len() as u32;

        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // stored
        out.extend_from_slice(&dos_time.to_le_bytes());
        out.extend_from_slice(&dos_date.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&dos_time.to_le_bytes());
        central.extend_from_slice(&dos_date.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub data: Vec<u8>,
}

/// Minimal reader for stored (uncompressed) ZIP files produced by this module.
/// Useful for tests and verification without extra dependencies.
pub fn read_stored_zip(bytes: &[u8]) -> Result<Vec<ZipEntry>> {
    let mut entries = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= bytes.len() {
        let sig = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
        if sig != 0x0403_4b50 {
            break;
        }
        if pos + 30 > bytes.len() {
            anyhow::bail!("truncated ZIP local header");
        }
        let method = u16::from_le_bytes(bytes[pos + 8..pos + 10].try_into().unwrap());
        let comp_size =
            u32::from_le_bytes(bytes[pos + 18..pos + 22].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes(bytes[pos + 26..pos + 28].try_into().unwrap()) as usize;
        let extra_len =
            u16::from_le_bytes(bytes[pos + 28..pos + 30].try_into().unwrap()) as usize;
        let name_start = pos + 30;
        let name_end = name_start + name_len;
        let data_start = name_end + extra_len;
        let data_end = data_start + comp_size;
        if data_end > bytes.len() {
            anyhow::bail!("truncated ZIP entry");
        }
        let name = String::from_utf8_lossy(&bytes[name_start..name_end]).into_owned();
        entries.push(ZipEntry {
            name,
            method,
            data: bytes[data_start..data_end].to_vec(),
        });
        pos = data_end;
    }
    Ok(entries)
}

pub async fn make_books(
    download_path: &Path,
    tag_query: &str,
    blog_filter: Option<&str>,
    formats: &[BookFormat],
    title_template: Option<&str>,
    book_dir: Option<&Path>,
) -> Result<Vec<BookSummary>> {
    let download_path = absolutize(download_path);
    let loaded = library::load_library(&download_path).await?;
    if loaded.skipped_posts > 0 {
        log_warn!(
            "skipped {} post(s) without post.json (excluded from books)",
            loaded.skipped_posts
        );
    }
    let (display_opt, matched) =
        library::posts_with_tag(&loaded.posts, tag_query, blog_filter);
    if matched.is_empty() {
        anyhow::bail!(
            "No posts with tag '{}' found in library '{}'",
            tag_query,
            download_path.display()
        );
    }
    let display_tag = display_opt.unwrap_or_else(|| tag_query.trim().to_string());

    let mut groups: BTreeMap<String, Vec<LibraryPost>> = BTreeMap::new();
    for post in matched {
        groups.entry(post.blog.clone()).or_default().push(post);
    }

    let book_dir_abs = book_dir
        .map(absolutize)
        .unwrap_or_else(|| download_path.join("books"));
    fs::create_dir_all(&book_dir_abs)
        .await
        .with_context(|| format!("Failed to create book directory '{}'", book_dir_abs.display()))?;

    let mut summaries = Vec::new();
    for (blog, posts) in groups {
        let author = compute_book_author(&posts, &blog);
        let title = build_book_title(title_template, &display_tag, &author, &blog);
        let mut files = Vec::new();
        for &format in formats {
            let stem = sanitize_book_filename(&transliterate_to_latin(&format!(
                "{} - {}",
                author, title
            )));
            let file_name = filename_with_extension(&stem, format.extension());
            let path = book_dir_abs.join(&file_name);
            let bytes = match format {
                BookFormat::Fb2 => {
                    build_fb2(&title, &author, &blog, &display_tag, &posts).into_bytes()
                }
                BookFormat::Epub => build_epub(&title, &author, &blog, &display_tag, &posts),
            };
            fs::write(&path, bytes)
                .await
                .with_context(|| format!("Failed to write book '{}'", path.display()))?;
            files.push(path.to_string_lossy().into_owned());
        }
        summaries.push(BookSummary {
            tag: display_tag.clone(),
            blog,
            title,
            author,
            posts: posts.len(),
            files,
        });
    }
    Ok(summaries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::post_page::{Block, TextStyle};
    use std::sync::Once;

    fn init_logger() {
        static INIT: Once = Once::new();
        INIT.call_once(|| {
            crate::set_logger(crate::non_interactive::PlainLogger);
        });
    }

    fn sample_post(id: &str, title: &str, created_at: i64) -> LibraryPost {
        LibraryPost {
            post_id: id.to_string(),
            title: title.to_string(),
            created_at,
            author: "Ann".to_string(),
            blog: "author".to_string(),
            tags: vec!["Тег".to_string()],
            body: vec![],
            comments: vec![],
        }
    }

    #[test]
    fn sanitize_book_filename_replaces_forbidden_and_limits_length() {
        assert_eq!(
            sanitize_book_filename("a<b>c:d\"e/f\\g|h?i*j"),
            "a_b_c_d_e_f_g_h_i_j"
        );
        assert_eq!(sanitize_book_filename("A   B C"), "A B C");
        assert_eq!(sanitize_book_filename("A\tB"), "A_B");
        assert_eq!(sanitize_book_filename("   "), "book");
        assert_eq!(sanitize_book_filename("...."), "book");
        let long = format!("{} - {}", "a".repeat(200), "b".repeat(200));
        let clean = sanitize_book_filename(&long);
        assert!(clean.chars().count() <= 120);
        assert!(!clean.contains('/'));
        assert!(!clean.chars().any(|c| c.is_control()));
    }

    #[test]
    fn fb2_is_escaped_and_contains_sections_in_order() {
        let mut first = sample_post("p1", "Post <1> & \"q\" 's'", 100);
        first.body = vec![
            Block::Text {
                text: "Hello <world> & \"quotes\"".into(),
                style: TextStyle::Unstyled,
            },
            Block::Text {
                text: "Bold".into(),
                style: TextStyle::Bold,
            },
            Block::Text {
                text: "Italic".into(),
                style: TextStyle::Italic,
            },
            Block::Link {
                text: "link & <x>".into(),
                url: "https://example.com/?a=1&b=2".into(),
            },
            Block::ParagraphBreak,
            Block::Image {
                rel: "img.jpg".into(),
                alt: "pic <alt>".into(),
            },
            Block::Smile {
                rel: "s.png".into(),
                alt: "smile".into(),
            },
            Block::VideoFile {
                rel: "v.mp4".into(),
            },
            Block::Audio {
                rel: "a.mp3".into(),
            },
            Block::FileLink {
                rel: "f.pdf".into(),
                title: "Doc & <x>".into(),
            },
            Block::Embed {
                iframe_src: None,
                watch_url: "https://youtu.be/x".into(),
                watch_label: "watch".into(),
            },
            Block::Embed {
                iframe_src: None,
                watch_url: "".into(),
                watch_label: "".into(),
            },
            Block::List {
                ordered: true,
                items: vec![
                    vec![Block::Text {
                        text: "one".into(),
                        style: TextStyle::Unstyled,
                    }],
                    vec![Block::Text {
                        text: "two".into(),
                        style: TextStyle::Unstyled,
                    }],
                ],
            },
            Block::List {
                ordered: false,
                items: vec![vec![Block::Text {
                    text: "bullet".into(),
                    style: TextStyle::Unstyled,
                }]],
            },
        ];
        let second = sample_post("p2", "Second", 200);
        let fb2 = build_fb2("Book & <Title>", "Ann & Bob", "author", "Тег", &[first, second]);

        assert!(fb2.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
        assert!(fb2.contains("<FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\""));
        assert!(fb2.contains("xmlns:l=\"http://www.w3.org/1999/xlink\""));
        assert!(fb2.contains("<genre>prose</genre>"));
        assert!(fb2.contains("<author><nickname>Ann &amp; Bob</nickname></author>"));
        assert!(fb2.contains("<book-title>Book &amp; &lt;Title&gt;</book-title>"));
        assert!(fb2.contains("<lang>ru</lang>"));
        assert!(fb2.contains("<program-used>boosty_downloader</program-used>"));
        assert!(fb2.contains("<date value="));
        assert_eq!(fb2.matches("<section>").count(), 2);
        assert_eq!(fb2.matches("</section>").count(), 2);
        assert!(fb2.find("Post &lt;1&gt;").unwrap() < fb2.find("<p>Second</p>").unwrap());
        assert!(fb2.contains("Hello &lt;world&gt; &amp; &quot;quotes&quot;"));
        assert!(fb2.contains("<strong>Bold</strong>"));
        assert!(fb2.contains("<emphasis>Italic</emphasis>"));
        assert!(fb2.contains(
            "<a l:href=\"https://example.com/?a=1&amp;b=2\">link &amp; &lt;x&gt;</a>"
        ));
        assert!(fb2.contains("[изображение: pic &lt;alt&gt;]"));
        assert!(fb2.contains("smile"));
        assert!(fb2.contains("[файл: v.mp4]"));
        assert!(fb2.contains("[файл: a.mp3]"));
        assert!(fb2.contains("[файл: Doc &amp; &lt;x&gt; (f.pdf)]"));
        assert!(fb2.contains("[видео: https://youtu.be/x]"));
        assert!(fb2.contains("[встраиваемый блок]"));
        assert!(fb2.contains("1. "));
        assert!(fb2.contains("2. "));
        assert!(fb2.contains("• "));
        assert!(!fb2.contains("Hello <world>"));
        assert!(!fb2.contains("Post <1>"));
    }

    #[test]
    fn epub_is_valid_stored_zip_with_required_structure_and_order() {
        let mut first = sample_post("p1", "First <Title>", 100);
        first.body = vec![
            Block::Text {
                text: "Strong".into(),
                style: TextStyle::Bold,
            },
            Block::Text {
                text: " and ".into(),
                style: TextStyle::Unstyled,
            },
            Block::Text {
                text: "Em".into(),
                style: TextStyle::Italic,
            },
            Block::ParagraphBreak,
            Block::Link {
                text: "Link & <x>".into(),
                url: "https://example.com/?a=1&b=2".into(),
            },
            Block::List {
                ordered: true,
                items: vec![
                    vec![Block::Text {
                        text: "one".into(),
                        style: TextStyle::Unstyled,
                    }],
                    vec![Block::Text {
                        text: "two".into(),
                        style: TextStyle::Unstyled,
                    }],
                ],
            },
            Block::List {
                ordered: false,
                items: vec![vec![Block::Text {
                    text: "bullet".into(),
                    style: TextStyle::Unstyled,
                }]],
            },
            Block::Image {
                rel: "i.jpg".into(),
                alt: "pic".into(),
            },
            Block::FileLink {
                rel: "f.pdf".into(),
                title: "Doc".into(),
            },
        ];
        let second = sample_post("p2", "Second", 200);
        let epub = build_epub(
            "Book & <Title>",
            "Ann & Bob",
            "author",
            "Тег",
            &[first, second],
        );
        let entries = read_stored_zip(&epub).unwrap();
        assert_eq!(entries.len(), 6);
        assert_eq!(entries[0].name, "mimetype");
        assert_eq!(entries[0].method, 0);
        assert_eq!(entries[0].data, b"application/epub+zip");

        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"META-INF/container.xml"));
        assert!(names.contains(&"OEBPS/content.opf"));
        assert!(names.contains(&"OEBPS/nav.xhtml"));
        assert!(names.contains(&"OEBPS/text/post-001.xhtml"));
        assert!(names.contains(&"OEBPS/text/post-002.xhtml"));

        let get = |name: &str| -> String {
            let entry = entries.iter().find(|e| e.name == name).unwrap();
            String::from_utf8(entry.data.clone()).unwrap()
        };
        let container = get("META-INF/container.xml");
        assert!(container.contains("OEBPS/content.opf"));
        let opf = get("OEBPS/content.opf");
        assert!(opf.contains("version=\"3.0\""));
        assert!(opf.contains("<dc:title>Book &amp; &lt;Title&gt;</dc:title>"));
        assert!(opf.contains("<dc:creator>Ann &amp; Bob</dc:creator>"));
        assert!(opf.contains("<dc:language>ru</dc:language>"));
        assert!(opf.contains("id=\"nav\""));
        assert!(opf.contains("properties=\"nav\""));
        let spine_start = opf.find("<spine>").unwrap();
        let spine = &opf[spine_start..];
        assert!(
            spine.find("itemref idref=\"post-001\"").unwrap()
                < spine.find("itemref idref=\"post-002\"").unwrap()
        );

        let nav = get("OEBPS/nav.xhtml");
        assert!(nav.contains("epub:type=\"toc\""));
        assert!(nav.contains("text/post-001.xhtml"));
        assert!(nav.contains("text/post-002.xhtml"));
        assert!(
            nav.find("First &lt;Title&gt;").unwrap() < nav.find("Second").unwrap()
        );

        let p1 = get("OEBPS/text/post-001.xhtml");
        assert!(p1.contains("<h1>First &lt;Title&gt;</h1>"));
        assert!(p1.contains("<strong>Strong</strong>"));
        assert!(p1.contains("<em>Em</em>"));
        assert!(p1.contains(
            "<a href=\"https://example.com/?a=1&amp;b=2\">Link &amp; &lt;x&gt;</a>"
        ));
        assert!(p1.contains("<ol>"));
        assert!(p1.contains("<ul>"));
        assert!(p1.contains("<li>one</li>"));
        assert!(p1.contains("[изображение: pic]"));
        assert!(p1.contains(
            "<a href=\"f.pdf\">[файл: Doc (f.pdf)]</a>"
        ));

        let p2 = get("OEBPS/text/post-002.xhtml");
        assert!(p2.contains("<h1>Second</h1>"));
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "boosty_book_{tag}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_post(
        download_path: &Path,
        blog: &str,
        folder: &str,
        post_id: &str,
        title: &str,
        created_at: i64,
        author: &str,
        tags: &[&str],
        body: serde_json::Value,
    ) {
        let dir = download_path.join(blog).join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let post = serde_json::json!({
            "post_id": post_id,
            "title": title,
            "created_at": created_at,
            "author": author,
            "blog": blog,
            "tags": tags,
            "body": body,
            "comments": []
        });
        std::fs::write(dir.join("post.json"), serde_json::to_vec(&post).unwrap()).unwrap();
    }

    #[tokio::test]
    async fn make_books_groups_by_blog_formats_titles_and_skips_old_posts() {
        init_logger();
        let dir = temp_dir("make");
        write_post(
            &dir,
            "author1",
            "2024.01.01 One [p1]",
            "p1",
            "Post One",
            100,
            "Ann",
            &["Тег", "Другое"],
            serde_json::json!([{"Text": {"text": "Body one", "style": "Unstyled"}}]),
        );
        write_post(
            &dir,
            "author1",
            "2024.01.02 Two [p2]",
            "p2",
            "Post <Two>",
            200,
            "Ann",
            &["тег"],
            serde_json::json!([{"Text": {"text": "Body <two> & more", "style": "Unstyled"}}]),
        );
        write_post(
            &dir,
            "author2",
            "2024.01.03 Three [p3]",
            "p3",
            "Post Three",
            150,
            "",
            &["ТЕГ"],
            serde_json::json!([{"Text": {"text": "Body three", "style": "Unstyled"}}]),
        );
        std::fs::create_dir_all(dir.join("author1").join("2024.01.00 Old [old]")).unwrap();

        let summaries = make_books(
            &dir,
            "тег",
            None,
            &[BookFormat::Fb2, BookFormat::Epub],
            Some("{tag} — {author}"),
            None,
        )
        .await
        .unwrap();
        assert_eq!(summaries.len(), 2);

        let b1 = &summaries[0];
        assert_eq!(b1.blog, "author1");
        assert_eq!(b1.tag, "Тег");
        assert_eq!(b1.author, "Ann");
        assert_eq!(b1.title, "Тег — Ann");
        assert_eq!(b1.posts, 2);
        assert_eq!(b1.files.len(), 2);
        assert!(b1.files[0].ends_with("Ann - Teg — Ann.fb2"));
        assert!(b1.files[1].ends_with("Ann - Teg — Ann.epub"));
        for file in &b1.files {
            assert!(Path::new(file).is_absolute());
            assert!(Path::new(file).is_file());
        }
        let fb2 = std::fs::read_to_string(&b1.files[0]).unwrap();
        assert!(fb2.contains("<book-title>Тег — Ann</book-title>"));
        assert!(fb2.find("Post One").unwrap() < fb2.find("Post &lt;Two&gt;").unwrap());
        assert!(fb2.contains("Body &lt;two&gt; &amp; more"));
        let epub = read_stored_zip(&std::fs::read(&b1.files[1]).unwrap()).unwrap();
        assert_eq!(epub[0].name, "mimetype");
        assert!(epub.iter().any(|e| e.name == "OEBPS/text/post-001.xhtml"));
        assert!(epub.iter().any(|e| e.name == "OEBPS/text/post-002.xhtml"));
        let opf = String::from_utf8(
            epub.iter()
                .find(|e| e.name == "OEBPS/content.opf")
                .unwrap()
                .data
                .clone(),
        )
        .unwrap();
        assert!(opf.contains("<dc:title>Тег — Ann</dc:title>"));
        assert!(opf.contains("<dc:creator>Ann</dc:creator>"));

        let b2 = &summaries[1];
        assert_eq!(b2.blog, "author2");
        assert_eq!(b2.author, "author2");
        assert_eq!(b2.title, "Тег — author2");
        assert_eq!(b2.posts, 1);

        // --blog filter + custom book dir + custom title template.
        let custom_dir = dir.join("custom-books");
        let filtered = make_books(
            &dir,
            "ТЕГ",
            Some("author2"),
            &[BookFormat::Epub],
            None,
            Some(&custom_dir),
        )
        .await
        .unwrap();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].blog, "author2");
        assert_eq!(filtered[0].tag, "ТЕГ");
        assert_eq!(filtered[0].title, "ТЕГ");
        assert_eq!(filtered[0].files.len(), 1);
        assert!(filtered[0].files[0].starts_with(&custom_dir.to_string_lossy().to_string()));
        assert!(filtered[0].files[0].ends_with("author2 - TEG.epub"));
        assert!(Path::new(&filtered[0].files[0]).is_file());

        // No matching posts -> error, no book directory/files created.
        let missing_dir = dir.join("should-not-exist");
        let err = make_books(
            &dir,
            "нет-такого",
            None,
            &[BookFormat::Fb2],
            None,
            Some(&missing_dir),
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("No posts with tag 'нет-такого'"));
        assert!(!missing_dir.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn transliterate_to_latin_covers_russian_ukrainian_and_ascii() {
        assert_eq!(
            transliterate_to_latin("Хитрый Лис - эа"),
            "Khitryy Lis - ea"
        );
        let pairs = [
            ("а", "a"),
            ("б", "b"),
            ("в", "v"),
            ("г", "g"),
            ("д", "d"),
            ("е", "e"),
            ("ё", "e"),
            ("ж", "zh"),
            ("з", "z"),
            ("и", "i"),
            ("й", "y"),
            ("к", "k"),
            ("л", "l"),
            ("м", "m"),
            ("н", "n"),
            ("о", "o"),
            ("п", "p"),
            ("р", "r"),
            ("с", "s"),
            ("т", "t"),
            ("у", "u"),
            ("ф", "f"),
            ("х", "kh"),
            ("ц", "ts"),
            ("ч", "ch"),
            ("ш", "sh"),
            ("щ", "shch"),
            ("ъ", ""),
            ("ы", "y"),
            ("ь", ""),
            ("э", "e"),
            ("ю", "yu"),
            ("я", "ya"),
            ("А", "A"),
            ("Б", "B"),
            ("В", "V"),
            ("Г", "G"),
            ("Д", "D"),
            ("Е", "E"),
            ("Ё", "E"),
            ("Ж", "Zh"),
            ("З", "Z"),
            ("И", "I"),
            ("Й", "Y"),
            ("К", "K"),
            ("Л", "L"),
            ("М", "M"),
            ("Н", "N"),
            ("О", "O"),
            ("П", "P"),
            ("Р", "R"),
            ("С", "S"),
            ("Т", "T"),
            ("У", "U"),
            ("Ф", "F"),
            ("Х", "Kh"),
            ("Ц", "Ts"),
            ("Ч", "Ch"),
            ("Ш", "Sh"),
            ("Щ", "Shch"),
            ("Ъ", ""),
            ("Ы", "Y"),
            ("Ь", ""),
            ("Э", "E"),
            ("Ю", "Yu"),
            ("Я", "Ya"),
            ("і", "i"),
            ("І", "I"),
            ("ї", "yi"),
            ("Ї", "Yi"),
            ("є", "ye"),
            ("Є", "Ye"),
            ("ґ", "g"),
            ("Ґ", "G"),
        ];
        for (cyr, lat) in pairs {
            assert_eq!(
                transliterate_to_latin(cyr),
                lat,
                "unexpected transliteration for {cyr}"
            );
        }
        assert_eq!(
            transliterate_to_latin("ASCII 123 !@# -_ ()[]"),
            "ASCII 123 !@# -_ ()[]"
        );
        assert_eq!(transliterate_to_latin("съезд подъём"), "sezd podem");
        assert_eq!(transliterate_to_latin("Київ, Європа, Ґанок"), "Kiyiv, Yevropa, Ganok");
    }

    #[test]
    fn title_template_substitutions() {
        assert_eq!(
            build_book_title(Some("{tag} — {author} ({blog})"), "Тег", "Ann", "ann"),
            "Тег — Ann (ann)"
        );
        assert_eq!(build_book_title(None, "Тег", "Ann", "ann"), "Тег");
    }

    #[test]
    fn author_is_unique_non_empty_in_post_order_with_blog_fallback() {
        let mut p1 = sample_post("p1", "A", 1);
        p1.author = "Ann".into();
        let mut p2 = sample_post("p2", "B", 2);
        p2.author = "Bob".into();
        let mut p3 = sample_post("p3", "C", 3);
        p3.author = "Ann".into();
        let mut p4 = sample_post("p4", "D", 4);
        p4.author = "  ".into();
        assert_eq!(
            compute_book_author(&[p1, p2, p3, p4], "blog"),
            "Ann, Bob"
        );
        let empty = sample_post("p5", "E", 5);
        let mut empty = empty;
        empty.author = "".into();
        assert_eq!(compute_book_author(&[empty], "blog"), "blog");
    }
}
