use anyhow::{Context, Result};
use boosty_api::model::Post;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use tokio::fs;

use crate::post_page::{Block, CommentView, PostPage};

#[derive(Debug, Clone)]
pub struct LibraryPost {
    pub post_id: String,
    pub title: String,
    pub created_at: i64,
    pub author: String,
    pub blog: String,
    pub tags: Vec<String>,
    pub body: Vec<Block>,
    pub comments: Vec<CommentView>,
}

impl LibraryPost {
    fn from_page(page: PostPage, fallback_blog: &str) -> Self {
        let blog = if page.blog.trim().is_empty() {
            fallback_blog.to_string()
        } else {
            page.blog
        };
        Self {
            post_id: page.post_id,
            title: page.title,
            created_at: page.created_at,
            author: page.author,
            blog,
            tags: page.tags,
            body: page.body,
            comments: page.comments,
        }
    }

    pub fn tag_spelling(&self, normalized_key: &str) -> Option<String> {
        self.tags.iter().find_map(|tag| {
            let trimmed = tag.trim();
            if !trimmed.is_empty() && normalize_tag(trimmed) == normalized_key {
                Some(trimmed.to_string())
            } else {
                None
            }
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TagSummary {
    pub tag: String,
    pub posts: usize,
    pub blogs: Vec<String>,
}

pub struct LoadedLibrary {
    pub posts: Vec<LibraryPost>,
    pub skipped_posts: usize,
}

pub fn normalize_tag(tag: &str) -> String {
    tag.trim().to_lowercase()
}

pub async fn load_library(download_path: &Path) -> Result<LoadedLibrary> {
    let mut posts = Vec::new();
    let mut skipped_posts = 0usize;

    if !fs::try_exists(download_path).await.unwrap_or(false) {
        return Ok(LoadedLibrary {
            posts,
            skipped_posts,
        });
    }

    let mut rd = fs::read_dir(download_path)
        .await
        .with_context(|| format!("Failed to read library '{}'", download_path.display()))?;
    let mut blog_dirs = Vec::new();
    while let Some(entry) = rd.next_entry().await? {
        let file_type = entry.file_type().await?;
        if file_type.is_dir() {
            blog_dirs.push(entry.path());
        }
    }
    blog_dirs.sort();

    for blog_dir in blog_dirs {
        let folder_blog = blog_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        let root_post_json = blog_dir.join("post.json");
        if fs::try_exists(&root_post_json).await.unwrap_or(false) {
            match load_post_file(&root_post_json, &folder_blog).await {
                Some(post) => posts.push(post),
                None => skipped_posts += 1,
            }
            continue;
        }

        let mut post_dirs = Vec::new();
        let mut post_rd = match fs::read_dir(&blog_dir).await {
            Ok(rd) => rd,
            Err(_) => continue,
        };
        while let Some(entry) = post_rd.next_entry().await? {
            let file_type = entry.file_type().await?;
            if file_type.is_dir() {
                post_dirs.push(entry.path());
            }
        }
        post_dirs.sort();

        for post_dir in post_dirs {
            let post_json = post_dir.join("post.json");
            if !fs::try_exists(&post_json).await.unwrap_or(false) {
                skipped_posts += 1;
                continue;
            }
            match load_post_file(&post_json, &folder_blog).await {
                Some(post) => posts.push(post),
                None => skipped_posts += 1,
            }
        }
    }

    posts.sort_by(|a, b| {
        (a.created_at, a.post_id.as_str(), a.blog.as_str())
            .cmp(&(b.created_at, b.post_id.as_str(), b.blog.as_str()))
    });

    Ok(LoadedLibrary {
        posts,
        skipped_posts,
    })
}

async fn load_post_file(path: &Path, fallback_blog: &str) -> Option<LibraryPost> {
    let data = fs::read(path).await.ok()?;
    let page: PostPage = serde_json::from_slice(&data).ok()?;
    Some(LibraryPost::from_page(page, fallback_blog))
}

fn filtered_sorted_posts<'a>(
    posts: &'a [LibraryPost],
    blog_filter: Option<&str>,
) -> Vec<&'a LibraryPost> {
    let mut selected: Vec<&LibraryPost> = posts
        .iter()
        .filter(|post| blog_filter.is_none_or(|blog| post.blog == blog))
        .collect();
    selected.sort_by(|a, b| {
        (a.created_at, a.post_id.as_str(), a.blog.as_str())
            .cmp(&(b.created_at, b.post_id.as_str(), b.blog.as_str()))
    });
    selected
}

pub fn collect_tags(posts: &[LibraryPost], blog_filter: Option<&str>) -> Vec<TagSummary> {
    struct Accum {
        display: String,
        posts: usize,
        blogs: BTreeSet<String>,
    }

    let mut map: BTreeMap<String, Accum> = BTreeMap::new();
    for post in filtered_sorted_posts(posts, blog_filter) {
        let mut seen_in_post: HashSet<String> = HashSet::new();
        for raw_tag in &post.tags {
            let display = raw_tag.trim();
            if display.is_empty() {
                continue;
            }
            let key = normalize_tag(display);
            if !seen_in_post.insert(key.clone()) {
                continue;
            }
            let entry = map.entry(key).or_insert_with(|| Accum {
                display: display.to_string(),
                posts: 0,
                blogs: BTreeSet::new(),
            });
            entry.posts += 1;
            entry.blogs.insert(post.blog.clone());
        }
    }

    map.into_values()
        .map(|acc| TagSummary {
            tag: acc.display,
            posts: acc.posts,
            blogs: acc.blogs.into_iter().collect(),
        })
        .collect()
}

pub fn posts_with_tag(
    posts: &[LibraryPost],
    tag: &str,
    blog_filter: Option<&str>,
) -> (Option<String>, Vec<LibraryPost>) {
    let key = normalize_tag(tag);
    let mut display: Option<String> = None;
    let mut matched = Vec::new();
    for post in filtered_sorted_posts(posts, blog_filter) {
        if let Some(spelling) = post.tag_spelling(&key) {
            if display.is_none() {
                display = Some(spelling);
            }
            matched.push(post.clone());
        }
    }
    (display, matched)
}

/// Normalize and compare a list of tag titles against *tag* (trim + Unicode lowercase).
pub fn tags_match_tag(tags: &[String], tag: &str) -> bool {
    let key = normalize_tag(tag);
    tags.iter().any(|title| normalize_tag(title) == key)
}

/// Whether an API post has a tag equal to *tag* (trim + Unicode lowercase).
pub fn post_matches_tag(post: &Post, tag: &str) -> bool {
    let key = normalize_tag(tag);
    post.tags
        .iter()
        .any(|t| normalize_tag(&t.title) == key)
}

/// Filter API posts keeping only those carrying *tag*.
pub fn filter_posts_by_tag(posts: Vec<Post>, tag: &str) -> Vec<Post> {
    posts
        .into_iter()
        .filter(|post| post_matches_tag(post, tag))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::post_page::TextStyle;

    fn post(
        id: &str,
        blog: &str,
        author: &str,
        created_at: i64,
        tags: &[&str],
    ) -> LibraryPost {
        LibraryPost {
            post_id: id.to_string(),
            title: format!("Title {id}"),
            created_at,
            author: author.to_string(),
            blog: blog.to_string(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            body: vec![Block::Text {
                text: "text".into(),
                style: TextStyle::Unstyled,
            }],
            comments: vec![],
        }
    }

    #[test]
    fn collect_tags_counts_sorts_blogs_and_uses_first_chronological_spelling() {
        let posts = vec![
            post("p3", "b", "Bob", 30, &["Новое", "общее"]),
            post("p1", "a", "Ann", 10, &[" Общее ", "тег"]),
            post("p2", "b", "Bob", 20, &["ОБЩЕЕ", "общее", "  "]),
            post("p4", "a", "Ann", 40, &["Тег"]),
        ];
        let tags = collect_tags(&posts, None);
        assert_eq!(
            tags,
            vec![
                TagSummary {
                    tag: "Новое".into(),
                    posts: 1,
                    blogs: vec!["b".into()],
                },
                TagSummary {
                    tag: "Общее".into(),
                    posts: 3,
                    blogs: vec!["a".into(), "b".into()],
                },
                TagSummary {
                    tag: "тег".into(),
                    posts: 2,
                    blogs: vec!["a".into()],
                },
            ]
        );

        let filtered = collect_tags(&posts, Some("b"));
        assert_eq!(
            filtered,
            vec![
                TagSummary {
                    tag: "Новое".into(),
                    posts: 1,
                    blogs: vec!["b".into()],
                },
                TagSummary {
                    tag: "ОБЩЕЕ".into(),
                    posts: 2,
                    blogs: vec!["b".into()],
                },
            ]
        );
    }

    #[test]
    fn posts_with_tag_matches_case_insensitive_and_sorts_chronologically() {
        let posts = vec![
            post("p2", "b", "Bob", 20, &["Тег"]),
            post("p1", "a", "Ann", 10, &["ТЕГ"]),
            post("p3", "a", "Ann", 30, &["другой"]),
        ];
        let (display, matched) = posts_with_tag(&posts, "тег", None);
        assert_eq!(display.as_deref(), Some("ТЕГ"));
        assert_eq!(
            matched.iter().map(|p| p.post_id.as_str()).collect::<Vec<_>>(),
            vec!["p1", "p2"]
        );

        let (display, matched) = posts_with_tag(&posts, "тег", Some("b"));
        assert_eq!(display.as_deref(), Some("Тег"));
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].post_id, "p2");

        let (display, matched) = posts_with_tag(&posts, "missing", None);
        assert!(display.is_none());
        assert!(matched.is_empty());
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "boosty_library_{tag}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_post(
        download_path: &Path,
        blog: &str,
        folder: &str,
        post: &serde_json::Value,
    ) {
        let dir = download_path.join(blog).join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("post.json"),
            serde_json::to_vec(post).unwrap(),
        )
        .unwrap();
    }

    fn dummy_post(id: &str, tags: &[&str]) -> Post {
        let tags_json: Vec<serde_json::Value> = tags
            .iter()
            .enumerate()
            .map(|(index, title)| serde_json::json!({"title": title, "id": index as i64 + 1}))
            .collect();
        serde_json::from_value(serde_json::json!({
            "user": {
                "blogUrl": "author",
                "avatarUrl": "",
                "name": "Ann",
                "hasAvatar": false,
                "id": 1,
                "flags": {"showPostDonations": false},
                "currency": null,
                "isOfficial": null
            },
            "isPinned": false,
            "isBlocked": false,
            "hasAccess": true,
            "data": [],
            "isRecord": false,
            "contentCounters": [],
            "donators": {"extra": {"isLast": false}, "data": []},
            "showViewsCounter": false,
            "createdAt": 1,
            "isPublished": true,
            "isLiked": false,
            "tags": tags_json,
            "isCommentsDenied": false,
            "count": {
                "comments": 0,
                "reactions": {
                    "dislike": 0, "heart": 0, "fire": 0, "angry": 0,
                    "wonder": 0, "laught": 0, "sad": 0, "like": 0
                },
                "likes": 0
            },
            "publishTime": 1,
            "title": null,
            "sortOrder": 0,
            "price": 0.0,
            "id": id,
            "comments": {"extra": {"isLast": false}, "data": []},
            "donations": "0",
            "teaser": [],
            "isWaitingVideo": false,
            "int_id": 1,
            "isDeleted": false,
            "updatedAt": 1,
            "signedQuery": "",
            "advertiserInfo": null,
            "currencyPrices": {"eur": 0.0, "rub": 0.0, "usd": 0.0},
            "isShowcaseVisible": false,
            "reactionsDisabled": false
        }))
        .expect("valid Post fixture")
    }

    #[test]
    fn tag_filter_matches_case_insensitive_and_multiple_tags() {
        assert!(tags_match_tag(
            &[" Другой ".to_string(), "  ЭА ".to_string()],
            "эа"
        ));
        assert!(!tags_match_tag(
            &["Другой".to_string(), "Книги".to_string()],
            "эа"
        ));

        let posts = vec![
            dummy_post("p1", &["Другое", "  ЭА "]),
            dummy_post("p2", &["эа"]),
            dummy_post("p3", &["другое"]),
            dummy_post("p4", &["Эа", "Книги"]),
        ];
        let filtered = filter_posts_by_tag(posts, "эа");
        assert_eq!(
            filtered.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            vec!["p1", "p2", "p4"]
        );
        assert!(post_matches_tag(&dummy_post("p5", &[" ЭА "]), "эа"));
        assert!(!post_matches_tag(&dummy_post("p6", &["другое"]), "эа"));
    }

    #[tokio::test]
    async fn load_library_reads_post_json_and_counts_skipped_posts() {
        let dir = temp_dir("load");
        write_post(
            &dir,
            "author1",
            "2024.01.01 First [p1]",
            &serde_json::json!({
                "post_id": "p1",
                "title": "First",
                "created_at": 10,
                "author": "Ann",
                "blog": "author1",
                "tags": ["Tag"],
                "body": [{"Text": {"text": "Hello", "style": "Unstyled"}}, "ParagraphBreak"],
                "comments": []
            }),
        );
        write_post(
            &dir,
            "author2",
            "2024.01.02 Second [p2]",
            &serde_json::json!({
                "post_id": "p2",
                "title": "Second",
                "created_at": 5,
                "author": "",
                "blog": "",
                "tags": ["tag"],
                "body": [],
                "comments": []
            }),
        );
        std::fs::create_dir_all(dir.join("author1").join("2024.01.03 Old [p3]")).unwrap();
        std::fs::write(
            dir.join("author1").join("2024.01.03 Old [p3]").join("index.html"),
            "<html></html>",
        )
        .unwrap();

        let loaded = load_library(&dir).await.unwrap();
        assert_eq!(loaded.skipped_posts, 1);
        assert_eq!(
            loaded.posts.iter().map(|p| p.post_id.as_str()).collect::<Vec<_>>(),
            vec!["p2", "p1"]
        );
        assert_eq!(loaded.posts[0].blog, "author2");
        assert_eq!(loaded.posts[1].body.len(), 2);

        let missing = load_library(&dir.join("nope")).await.unwrap();
        assert!(missing.posts.is_empty());
        assert_eq!(missing.skipped_posts, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
