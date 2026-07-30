use chrono::{DateTime, Utc};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct AccessToken { pub value: String }

#[derive(Debug, Clone, Deserialize)]
pub struct WallabagTag { pub id: Option<i64>, pub label: String, pub slug: Option<String> }

#[derive(Debug, Clone, Deserialize)]
pub struct WallabagEntry {
    pub id: i64,
    #[serde(default)] pub title: String,
    #[serde(default)] pub url: String,
    #[serde(default)] pub content: String,
    #[serde(default = "epoch")] pub created_at: DateTime<Utc>,
    #[serde(default = "epoch")] pub updated_at: DateTime<Utc>,
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)] pub published_by: Vec<String>,
    pub language: Option<String>,
    pub reading_time: Option<i32>,
    pub preview_picture: Option<String>,
    #[serde(default)] pub tags: Vec<WallabagTag>,
    #[serde(default)] pub is_archived: bool,
}

fn epoch() -> DateTime<Utc> { DateTime::<Utc>::from(std::time::SystemTime::UNIX_EPOCH) }

#[derive(Debug, Clone, Deserialize)]
pub struct WallabagEntriesPage { #[serde(default)] pub page: u32, #[serde(default)] pub pages: u32, #[serde(default)] pub total: u32, #[serde(default)] pub _embedded: EmbeddedEntries }

#[derive(Debug, Clone, Deserialize, Default)]
pub struct EmbeddedEntries { #[serde(default)] pub items: Vec<WallabagEntry> }

#[derive(Debug, Clone, Deserialize)]
pub struct TokenResponse { pub access_token: String, #[allow(dead_code)] pub expires_in: Option<i64>, #[allow(dead_code)] pub refresh_token: Option<String> }
