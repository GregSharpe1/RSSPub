use crate::epub_gen::{CoverTextConfig, PublicationContext};
use crate::models::{Feed, GeneralConfig, ReadItLaterArticle};
use crate::{epub_gen, feed};
use anyhow::Result;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use reqwest::Client;
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tracing::{info, warn};
use crate::feed::{Article, ArticleSource};
use crate::util::content_extractors;

pub const READ_IT_LATER_COVER_TEXT_CONTEXT: &str = "Read it later";

pub async fn generate_epub(
    feeds: Vec<Feed>,
    _db: &Arc<Mutex<Connection>>,
    output_path: &str,
    fetch_since_hours_override: Option<i32>,
    cover_text_context: Option<String>,
    timezone_override: Option<String>,
    generated_at: DateTime<Utc>,
) -> Result<()> {
    info!("Fetching {} feeds...", feeds.len());

    let (fetched_feeds, errors) = feed::fetch_feeds(&feeds).await;

    let (since, image_timeout, cover_text, timezone, publication_name, edition) = {
        let conn = _db.lock().map_err(|_| anyhow::anyhow!("DB lock failed"))?;
        let config = crate::db::get_general_config(&conn)?;
        let fetch_since_hours = fetch_since_hours_override.unwrap_or(config.fetch_since_hours);
        let cover_text = cover_text_config_from_general_config(&config, cover_text_context);
        (Utc::now() - ChronoDuration::hours(fetch_since_hours as i64), config.image_timeout_seconds, cover_text, timezone_override.unwrap_or(config.default_timezone.clone()), config.publication_name, config.edition)
    };
    info!("Filtering items since: {}", since);
    let articles = feed::filter_items(fetched_feeds, errors, since).await;

    if articles.is_empty() {
        return Err(anyhow::anyhow!("No articles found in the last 24 hours."));
    }

    let publication_context = PublicationContext::new(generated_at, &timezone, publication_name, edition, articles.len(), cover_text.context.clone());
    generate_epub_from_articles(output_path, &articles, image_timeout, cover_text, publication_context).await?;

    Ok(())
}

async fn generate_epub_from_articles(output_path: &str, articles: &Vec<Article>, image_timeout: i32, cover_text: CoverTextConfig, publication_context: PublicationContext) -> Result<()> {
    let temp_path = get_temp_file_path(output_path);
    info!("Generating EPUB to temporary file: {:?}", temp_path);
    let file = std::fs::File::create(&temp_path)?;

    match epub_gen::generate_epub_data_with_context(&articles, file, image_timeout, cover_text, publication_context).await {
        Ok(_) => {
            info!("EPUB generation successful. moving to {}", output_path);
            std::fs::rename(&temp_path, output_path)?;
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temp_path);
            Err(anyhow::anyhow!("Failed to generate EPUB: {}", e))
        }
    }?;
    Ok(())
}

fn get_temp_file_path(output_path: &str) -> PathBuf {
    let output_path_obj = std::path::Path::new(output_path);
    let parent_dir = output_path_obj
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let temp_filename = format!(
        "{}.part",
        output_path_obj
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    );
    let temp_path = parent_dir.join(&temp_filename);
    temp_path
}

pub async fn generate_and_save(
    feeds: Vec<Feed>,
    db: &Arc<Mutex<Connection>>,
    output_dir: &str,
    fetch_since_hours_override: Option<i32>,
    cover_text_context: Option<String>,
    timezone_override: Option<String>,
) -> Result<String> {
    let generated_at = Utc::now();
    let config = {
        let conn = db.lock().map_err(|_| anyhow::anyhow!("DB lock failed"))?;
        crate::db::get_general_config(&conn)?
    };
    let timezone_name = timezone_override.clone().unwrap_or(config.default_timezone.clone());
    let filename = format!("{}-{}.epub", sanitize_filename(&config.publication_name), generated_at.with_timezone(&crate::epub_gen::resolve_timezone(&timezone_name)).format("%Y-%m-%d"));
    let filepath = format!("{}/{}", output_dir, filename);

    generate_epub(feeds, db, &filepath, fetch_since_hours_override, cover_text_context, timezone_override, generated_at).await?;
    Ok(filename)
}

pub fn sanitize_filename(value: &str) -> String {
    let slug = value.trim().chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect::<String>();
    let mut result = String::new();
    for part in slug.split('-').filter(|part| !part.is_empty()) {
        if !result.is_empty() { result.push('-'); }
        result.push_str(part);
    }
    if result.is_empty() { "rss-digest".to_string() } else { result }
}

pub fn cover_text_config_from_general_config(
    config: &GeneralConfig,
    context: Option<String>,
) -> CoverTextConfig {
    CoverTextConfig {
        enabled: config.cover_text_enabled,
        color: config.cover_text_color,
        position: config.cover_text_position,
        size: config.cover_text_size,
        context,
        template: if config.cover_text_template.trim().is_empty() {
            crate::models::default_cover_text_template()
        } else {
            config.cover_text_template.clone()
        },
        publication_name: config.publication_name.clone(),
        edition: config.edition.clone(),
        default_timezone: config.default_timezone.clone(),
    }
}

pub async fn generate_read_it_later_epub(
    articles: Vec<ReadItLaterArticle>,
    output_dir: &str,
    image_timeout: i32,
    cover_text: CoverTextConfig,
) -> Result<String> {
    let generated_at = Utc::now();
    let filename = format!(
        "read_it_later_{}.epub",
        generated_at.format("%Y%m%d_%H%M%S")
    );
    let filepath = format!("{}/{}", output_dir, filename);

    info!("Fetching content for {} Read It Later articles...", articles.len());

    let client = Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(45))
        .cookie_store(true)
        .build()
        .unwrap_or_else(|_| Client::new());

    let mut fetched_articles = Vec::new();

    fetch_all_article_with_content(articles, &client, &mut fetched_articles).await;

    if fetched_articles.is_empty() {
        return Err(anyhow::anyhow!("No content could be fetched."));
    }
    let publication_context = PublicationContext::new(generated_at, &cover_text.default_timezone, cover_text.publication_name.clone(), cover_text.edition.clone(), fetched_articles.len(), cover_text.context.clone());
    generate_epub_from_articles(&filepath, &fetched_articles, image_timeout, cover_text, publication_context).await?;
    Ok(filename)
}

async fn fetch_all_article_with_content(articles: Vec<ReadItLaterArticle>, client: &Client, fetched_articles: &mut Vec<Article>) {
    for article in articles {
        info!("Fetching: {}", article.url);
        match content_extractors::fetch_full_content(&client, &article.url).await {
            Ok((title, content)) => {
                let article_source=ArticleSource { source: "Read It Later".to_string(), position: 0, category: None };
                fetched_articles.push(crate::feed::Article {
                    title,
                    link: article.url.clone(),
                    content,
                    pub_date: DateTime::parse_from_rfc3339(&article.created_at)
                        .map(|dt| dt.with_timezone(&Utc))
                        .unwrap_or_else(|_| Utc::now()),
                    article_source,
                });
            }
            Err(e) => {
                warn!("Failed to fetch {}: {}", article.url, e);
                let article_source=ArticleSource { source: "Read It Later Errors".to_string(), position: 0, category: None };
                fetched_articles.push(crate::feed::Article {
                    title: format!("Error: {}", article.url),
                    link: article.url.clone(),
                    content: format!("<p>Failed to fetch content: {}</p>", e),
                    pub_date: Utc::now(),
                    article_source,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize_filename;

    #[test]
    fn sanitizes_publication_names_for_filesystems() {
        assert_eq!(sanitize_filename("The Sharpe Daily"), "the-sharpe-daily");
        assert_eq!(sanitize_filename("  /// "), "rss-digest");
        assert_eq!(sanitize_filename("News & Weather!"), "news-weather");
    }
}
