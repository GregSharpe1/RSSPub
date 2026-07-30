use crate::db;
use crate::models::{AppState, WallabagConfig, WallabagConfigResponse};
use crate::wallabag::{client::WallabagClient, sync};
use axum::{extract::{Path, State}, http::StatusCode, Json};
use std::sync::Arc;

pub async fn get_config(State(state): State<Arc<AppState>>) -> Result<Json<WallabagConfigResponse>, (StatusCode, String)> {
    let config = effective(&state)?;
    Ok(Json(WallabagConfigResponse { enabled: config.enabled, base_url: config.base_url, username: config.username, password_configured: !config.password.is_empty(), client_id: config.client_id, client_secret_configured: !config.client_secret.is_empty(), tag: config.tag, unread_only: config.unread_only, post_import_action: config.post_import_action, regenerate_updated_entries: config.regenerate_updated_entries }))
}

pub async fn save_config(State(state): State<Arc<AppState>>, Json(mut payload): Json<WallabagConfig>) -> Result<Json<WallabagConfigResponse>, (StatusCode, String)> {
    let existing = { let conn = state.db.lock().map_err(internal)?; db::get_wallabag_config(&conn).map_err(internal)? };
    if payload.password.is_empty() { payload.password = existing.password; }
    if payload.client_secret.is_empty() { payload.client_secret = existing.client_secret; }
    { let conn = state.db.lock().map_err(internal)?; db::save_wallabag_config(&conn, &payload).map_err(internal)?; }
    get_config(State(state)).await
}

pub async fn test_connection(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let result = match effective(&state) {
        Ok(config) => sync::test_connection(config).await,
        Err((_, message)) => Err(anyhow::anyhow!(message)),
    };
    match result {
        Ok(()) => Json(serde_json::json!({"success": true, "message": "Connected to Wallabag successfully"})),
        Err(error) => Json(serde_json::json!({"success": false, "message": error.to_string()})),
    }
}

pub async fn run_sync(State(state): State<Arc<AppState>>) -> Result<Json<crate::models::WallabagSyncReport>, (StatusCode, Json<serde_json::Value>)> {
    sync::sync(state).await.map(Json).map_err(|error| if error.to_string().contains("already running") { (StatusCode::CONFLICT, Json(serde_json::json!({"error": "A Wallabag synchronisation is already running"}))) } else { (StatusCode::BAD_REQUEST, Json(serde_json::json!({"error": error.to_string()}))) })
}

pub async fn list_publications(State(state): State<Arc<AppState>>) -> Result<Json<Vec<crate::models::EpubPublication>>, (StatusCode, String)> {
    let conn = state.db.lock().map_err(internal)?;
    Ok(Json(db::list_epub_publications(&conn).map_err(internal)?))
}

pub async fn delete_publication(State(state): State<Arc<AppState>>, Path(entry_id): Path<i64>) -> Result<StatusCode, (StatusCode, String)> {
    let publication = { let conn = state.db.lock().map_err(internal)?; db::get_epub_publication(&conn, "wallabag", &entry_id.to_string()).map_err(internal)? };
    let Some(publication) = publication else { return Err((StatusCode::NOT_FOUND, "Publication not found".to_string())); };
    tokio::fs::remove_file(format!("{}/{}", crate::util::EPUB_OUTPUT_DIR, publication.filename)).await.ok();
    let conn = state.db.lock().map_err(internal)?;
    db::delete_epub_publication(&conn, &publication.filename).map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn republish(State(state): State<Arc<AppState>>, Path(entry_id): Path<i64>) -> Result<Json<crate::models::EpubPublication>, (StatusCode, String)> {
    let _guard = state.wallabag_sync_lock.try_lock().map_err(|_| (StatusCode::CONFLICT, "A Wallabag synchronisation is already running".to_string()))?;
    let config = effective(&state)?;
    let client = WallabagClient::new(&config).map_err(bad_request)?;
    let token = client.authenticate().await.map_err(bad_request)?;
    let page = client.list_entries(&token, 1, 100, false).await.map_err(bad_request)?;
    let entry = page._embedded.items.into_iter().find(|entry| entry.id == entry_id).ok_or((StatusCode::NOT_FOUND, "Wallabag entry not found".to_string()))?;
    sync::process_entry(&client, &token, &config, &state.db, &entry).await.map_err(bad_request)?;
    let conn = state.db.lock().map_err(internal)?;
    Ok(Json(db::get_epub_publication(&conn, "wallabag", &entry_id.to_string()).map_err(internal)?.ok_or((StatusCode::INTERNAL_SERVER_ERROR, "Publication was not recorded".to_string()))?))
}

fn effective(state: &Arc<AppState>) -> Result<WallabagConfig, (StatusCode, String)> { let conn = state.db.lock().map_err(internal)?; Ok(sync::effective_config(db::get_wallabag_config(&conn).map_err(internal)?)) }
fn internal<E: std::fmt::Display>(error: E) -> (StatusCode, String) { (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()) }
fn bad_request<E: std::fmt::Display>(error: E) -> (StatusCode, String) { (StatusCode::BAD_REQUEST, error.to_string()) }
