use anyhow::Result;
use chrono::{DateTime, Utc};
use tokio::fs;
use askama::Template;

#[derive(Template)]
#[template(path = "opds.html", escape = "xml")]
pub struct OpdsTemplate<'a> {
    pub updated: &'a str,
    pub base_url: &'a str,
    pub entries: Vec<OpdsEntry<'a>>,
    pub publication_name: &'a str,
}

pub struct OpdsEntry<'a> {
    pub filename: &'a str,
    pub modified: String,
    pub date_str: String,
    pub download_url: String,
}

pub async fn generate_opds_feed(base_url: &str, dir_path: &str, publication_name: &str) -> Result<String> {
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

    let template_entries: Vec<OpdsEntry> = entries.iter().map(|(filename, modified)| {
        let date_str = publication_date_from_filename(filename)
            .unwrap_or_else(|| modified.format("%Y-%m-%d").to_string());
        let download_url = format!("{}/epubs/{}", base_url, filename);
        OpdsEntry {
            filename,
            modified: modified.to_rfc3339(),
            date_str,
            download_url,
        }
    }).collect();

    let template = OpdsTemplate {
        updated: &updated,
        base_url,
        entries: template_entries,
        publication_name,
    };

    Ok(template.render()?)
}

fn publication_date_from_filename(filename: &str) -> Option<String> {
    let stem = filename.strip_suffix(".epub")?;
    let date = stem.get(stem.len().checked_sub(10)?..)?;
    if date.len() == 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-' {
        Some(date.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::publication_date_from_filename;

    #[test]
    fn extracts_date_from_new_publication_filename() {
        assert_eq!(publication_date_from_filename("the-sharpe-daily-2026-07-23.epub"), Some("2026-07-23".to_string()));
    }
}
