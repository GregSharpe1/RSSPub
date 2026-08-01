use anyhow::Result;
use chrono::{DateTime, Utc};
use tokio::fs;
use askama::Template;

#[derive(Template)]
#[template(path = "opds.html", escape = "xml")]
pub struct OpdsTemplate<'a> {
    pub updated: &'a str,
    pub base_url: &'a str,
    pub entries: Vec<OpdsEntry>,
}

pub struct OpdsEntry {
    pub filename: String,
    pub title: String,
    pub description: String,
    pub author: Option<String>,
    pub source_url: Option<String>,
    pub modified: String,
    pub published: Option<String>,
    pub download_url: String,
}

pub async fn generate_opds_feed(base_url: &str, dir_path: &str) -> Result<String> {
    let mut entries = Vec::new();
    let mut dir = fs::read_dir(dir_path).await?;

    while let Some(entry) = dir.next_entry().await? {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("epub") {
            if let Ok(metadata) = fs::metadata(&path).await {
                if let Ok(modified) = metadata.modified() {
                    let modified: DateTime<Utc> = modified.into();
                    let filename = path.file_name().unwrap().to_string_lossy().to_string();
                    entries.push((filename, modified));
                }
            }
        }
    }

    entries.sort_by(|a, b| b.1.cmp(&a.1));

    let updated = if let Some(first) = entries.first() {
        first.1.to_rfc3339()
    } else {
        Utc::now().to_rfc3339()
    };

    let publications = rusqlite::Connection::open("./db/rpub.db").ok().and_then(|conn| crate::db::list_epub_publications(&conn).ok()).unwrap_or_default();
    let template_entries: Vec<OpdsEntry> = entries.iter().map(|(filename, modified)| {
        let download_url = format!("{}/epubs/{}", base_url, filename);
        let publication = publications
            .iter()
            .find(|publication| publication.filename == *filename);
        let schedule_name = schedule_name_from_filename(filename);
        let fallback_title = match &schedule_name {
            Some(name) => format!("{} - {}", name, modified.format("%Y-%m-%d")),
            None => format!("RSS Digest - {}", modified.format("%Y-%m-%d")),
        };
        let fallback_description = match &schedule_name {
            Some(name) => format!("RSS Digest for {} ({})", name, modified.format("%Y-%m-%d")),
            None => format!("RSS Digest for {}", modified.format("%Y-%m-%d")),
        };
        let title = if schedule_name.is_some() {
            fallback_title
        } else {
            publication
                .map(|p| p.title.clone())
                .unwrap_or(fallback_title)
        };
        let description = if schedule_name.is_some() {
            fallback_description
        } else {
            publication
                .and_then(|p| p.description.clone())
                .unwrap_or(fallback_description)
        };
        OpdsEntry {
            filename: filename.clone(),
            title,
            description,
            author: publication.and_then(|p| p.author.clone()),
            source_url: publication.and_then(|p| p.source_url.clone()),
            modified: modified.to_rfc3339(),
            published: publication.and_then(|p| p.source_created_at.clone()),
            download_url,
        }
    }).collect();

    let template = OpdsTemplate {
        updated: &updated,
        base_url,
        entries: template_entries,
    };

    Ok(template.render()?)
}

fn schedule_name_from_filename(filename: &str) -> Option<String> {
    let name = filename.strip_prefix("rss_digest_")?.strip_suffix(".epub")?;
    if name.len() <= 15 {
        return None;
    }
    let (schedule_name, timestamp) = name.split_at(name.len() - 15);
    let schedule_name = schedule_name.strip_suffix('_')?;
    if timestamp.len() != 15
        || timestamp.as_bytes().get(8) != Some(&b'_')
        || !timestamp.chars().all(|c| c.is_ascii_digit() || c == '_')
    {
        return None;
    }

    let schedule_name = schedule_name
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!schedule_name.is_empty()).then_some(schedule_name)
}

#[cfg(test)]
mod tests {
    use super::schedule_name_from_filename;

    #[test]
    fn extracts_schedule_name_from_generated_filename() {
        assert_eq!(
            schedule_name_from_filename("rss_digest_AI-News_20260801_120000.epub"),
            Some("AI News".to_string())
        );
    }

    #[test]
    fn ignores_legacy_filenames() {
        assert_eq!(
            schedule_name_from_filename("rss_digest_20260801_120000.epub"),
            None
        );
    }
}
