use super::{client::WallabagClient, models::{AccessToken, WallabagEntry}};
use crate::{db, processor, util};
use crate::models::{AppState, EpubPublication, WallabagConfig, WallabagPostImportAction, WallabagSyncError, WallabagSyncReport};
use anyhow::{anyhow, Result};
use chrono::Utc;
use std::sync::Arc;
use std::sync::Mutex;
use rusqlite::Connection;
use tokio::sync::Mutex as TokioMutex;
use tracing::{info, warn};

pub fn effective_config(mut config: WallabagConfig) -> WallabagConfig {
    if let Ok(v) = std::env::var("WALLABAG_ENABLED") { config.enabled = v.eq_ignore_ascii_case("true"); }
    if let Ok(v) = std::env::var("WALLABAG_URL") { config.base_url = v; }
    if let Ok(v) = std::env::var("WALLABAG_USERNAME") { config.username = v; }
    if let Ok(v) = std::env::var("WALLABAG_PASSWORD") { config.password = v; }
    if let Ok(v) = std::env::var("WALLABAG_CLIENT_ID") { config.client_id = v; }
    if let Ok(v) = std::env::var("WALLABAG_CLIENT_SECRET") { config.client_secret = v; }
    if let Ok(v) = std::env::var("WALLABAG_TAG") { config.tag = Some(v); }
    if let Ok(v) = std::env::var("WALLABAG_UNREAD_ONLY") { config.unread_only = v.eq_ignore_ascii_case("true"); }
    if let Ok(v) = std::env::var("WALLABAG_POST_IMPORT_ACTION") { config.post_import_action = WallabagPostImportAction::from_db(&v); }
    if let Ok(v) = std::env::var("WALLABAG_REGENERATE_UPDATED") { config.regenerate_updated_entries = v.eq_ignore_ascii_case("true"); }
    config
}

pub fn matches_tag(entry: &WallabagEntry, configured: Option<&str>) -> bool {
    let Some(tag) = configured.map(str::trim).filter(|v| !v.is_empty()) else { return true; };
    entry.tags.iter().any(|candidate| candidate.label.trim().eq_ignore_ascii_case(tag))
}

pub async fn sync(state: Arc<AppState>) -> Result<WallabagSyncReport> {
    sync_with_parts(state.db.clone(), state.wallabag_sync_lock.clone()).await
}

pub async fn sync_with_parts(db_conn: Arc<Mutex<Connection>>, sync_lock: Arc<TokioMutex<()>>) -> Result<WallabagSyncReport> {
    let _guard = sync_lock.try_lock().map_err(|_| anyhow!("A Wallabag synchronisation is already running"))?;
    let config = { let conn = db_conn.lock().map_err(|_| anyhow!("DB lock failed"))?; effective_config(db::get_wallabag_config(&conn)?) };
    if !config.enabled { return Err(anyhow!("Wallabag integration is disabled")); }
    validate(&config)?;
    let client = WallabagClient::new(&config)?;
    info!("Starting Wallabag synchronisation");
    let mut token = client.authenticate().await?;
    info!("Authenticated with Wallabag");
    let mut report = WallabagSyncReport::default();
    let mut page = 1;
    loop {
        let response = match client.list_entries(&token, page, 100, config.unread_only).await {
            Ok(response) => response,
            Err(_) => {
                token = client.authenticate().await?;
                client.list_entries(&token, page, 100, config.unread_only).await?
            }
        };
        report.discovered += response._embedded.items.len();
        let total_pages = response.pages.max(1);
        info!("Retrieved Wallabag page {} of {}", page, total_pages);
        for entry in response._embedded.items {
            if !matches_tag(&entry, config.tag.as_deref()) { continue; }
            report.matched += 1;
            let result = process_entry(&client, &token, &config, &db_conn, &entry).await;
            match result {
                Ok(ProcessResult::Generated) => report.generated += 1,
                Ok(ProcessResult::Regenerated) => report.regenerated += 1,
                Ok(ProcessResult::Skipped) => report.skipped += 1,
                Err(error) => { report.failed += 1; report.errors.push(WallabagSyncError { entry_id: entry.id, title: entry.title.clone(), message: error.to_string() }); warn!(entry_id = entry.id, "Wallabag entry failed: {}", error); }
            }
        }
        if page >= total_pages { break; }
        page += 1;
    }
    info!(generated = report.generated, skipped = report.skipped, failed = report.failed, "Wallabag synchronisation complete");
    Ok(report)
}

fn validate(config: &WallabagConfig) -> Result<()> {
    if config.base_url.trim().is_empty() || config.username.trim().is_empty() || config.password.is_empty() || config.client_id.trim().is_empty() || config.client_secret.is_empty() { return Err(anyhow!("Wallabag URL, username, password, client ID and client secret are required")); }
    Ok(())
}

pub enum ProcessResult { Generated, Regenerated, Skipped }

pub async fn process_entry(client: &WallabagClient, token: &AccessToken, config: &WallabagConfig, db_conn: &Arc<Mutex<Connection>>, entry: &WallabagEntry) -> Result<ProcessResult> {
    let filename = format!("wallabag_{}.epub", entry.id);
    let path = format!("{}/{}", util::EPUB_OUTPUT_DIR, filename);
    let existing = { let conn = db_conn.lock().map_err(|_| anyhow!("DB lock failed"))?; db::get_epub_publication(&conn, "wallabag", &entry.id.to_string())? };
    let file_exists = std::path::Path::new(&path).exists();
    let regenerate = existing.as_ref().map(|publication| config.regenerate_updated_entries && publication.source_updated_at.as_deref().map(|value| value < entry.updated_at.to_rfc3339().as_str()).unwrap_or(true)).unwrap_or(false);
    if existing.is_some() && file_exists && !regenerate { info!(entry_id = entry.id, "Skipping unchanged Wallabag entry"); return Ok(ProcessResult::Skipped); }
    info!(entry_id = entry.id, "Generating EPUB for Wallabag entry");
    let (timeout, cover) = { let conn = db_conn.lock().map_err(|_| anyhow!("DB lock failed"))?; let general = db::get_general_config(&conn)?; let context = config.tag.as_ref().map(|tag| format!("Wallabag - {}", tag.trim())).or_else(|| Some("Wallabag".to_string())); (general.image_timeout_seconds, processor::cover_text_config_from_general_config(&general, context)) };
    processor::generate_wallabag_epub(entry, util::EPUB_OUTPUT_DIR, timeout, cover).await?;
    let publication = EpubPublication { filename: filename.clone(), source_type: "wallabag".to_string(), source_id: Some(entry.id.to_string()), title: entry.title.clone(), description: Some("Imported from Wallabag".to_string()), author: entry.published_by.first().cloned(), source_url: Some(entry.url.clone()), source_created_at: Some(entry.created_at.to_rfc3339()), source_updated_at: Some(entry.updated_at.to_rfc3339()), generated_at: Utc::now().to_rfc3339(), persistent: true, last_error: None };
    { let conn = db_conn.lock().map_err(|_| anyhow!("DB lock failed"))?; db::save_epub_publication(&conn, &publication)?; }
    match config.post_import_action { WallabagPostImportAction::Archive | WallabagPostImportAction::ArchiveAndRemoveTag => client.archive_entry(token, entry.id).await?, _ => {} }
    if matches!(config.post_import_action, WallabagPostImportAction::RemoveTag | WallabagPostImportAction::ArchiveAndRemoveTag) { if let Some(tag) = config.tag.as_deref().filter(|v| !v.trim().is_empty()) { client.remove_tag(token, entry.id, tag.trim()).await?; } }
    Ok(if existing.is_some() { ProcessResult::Regenerated } else { ProcessResult::Generated })
}

pub async fn test_connection(config: WallabagConfig) -> Result<()> { let config = effective_config(config); validate(&config)?; let client = WallabagClient::new(&config)?; let token = client.authenticate().await?; client.list_entries(&token, 1, 1, config.unread_only).await?; Ok(()) }

#[cfg(test)]
mod tests {
    use super::matches_tag;
    use crate::wallabag::models::{WallabagEntry, WallabagTag};
    use chrono::Utc;

    fn entry(labels: &[&str]) -> WallabagEntry {
        WallabagEntry { id: 1, title: "title".into(), url: "https://example.com".into(), content: String::new(), created_at: Utc::now(), updated_at: Utc::now(), published_at: None, published_by: Vec::new(), language: None, reading_time: None, preview_picture: None, tags: labels.iter().map(|label| WallabagTag { id: None, label: (*label).into(), slug: None }).collect(), is_archived: false }
    }

    #[test]
    fn empty_tag_matches_every_entry() { assert!(matches_tag(&entry(&[]), Some("  "))); }
    #[test]
    fn tag_matching_is_exact_and_case_insensitive() { assert!(matches_tag(&entry(&[" Kindle "]), Some("kindle"))); assert!(!matches_tag(&entry(&["kindle-extra"]), Some("kindle"))); }
}
