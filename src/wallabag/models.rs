use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};

#[derive(Debug, Clone)]
pub struct AccessToken { pub value: String }

#[derive(Debug, Clone)]
pub struct WallabagTag { pub id: Option<i64>, pub label: String, pub slug: Option<String> }

#[derive(Deserialize)]
#[serde(untagged)]
enum WallabagTagValue {
    Label(String),
    Object { id: Option<i64>, label: String, slug: Option<String> },
}

impl<'de> Deserialize<'de> for WallabagTag {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        match WallabagTagValue::deserialize(deserializer)? {
            WallabagTagValue::Label(label) => Ok(Self { id: None, label, slug: None }),
            WallabagTagValue::Object { id, label, slug } => Ok(Self { id, label, slug }),
        }
    }
}

fn deserialize_boolish<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Boolish {
        Bool(bool),
        Integer(i64),
        Text(String),
    }

    match Boolish::deserialize(deserializer)? {
        Boolish::Bool(value) => Ok(value),
        Boolish::Integer(value) => Ok(value != 0),
        Boolish::Text(value) => match value.as_str() {
            "1" | "true" => Ok(true),
            "0" | "false" => Ok(false),
            _ => Err(serde::de::Error::custom("expected a boolean or 0/1")),
        },
    }
}

fn deserialize_string_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<Vec<String>>::deserialize(deserializer)?.unwrap_or_default())
}

fn parse_datetime(value: &str) -> Result<DateTime<Utc>, String> {
    DateTime::parse_from_rfc3339(value)
        .or_else(|_| DateTime::parse_from_str(value, "%Y-%m-%dT%H:%M:%S%z"))
        .map(|value| value.with_timezone(&Utc))
        .map_err(|error| error.to_string())
}

fn deserialize_datetime<'de, D>(deserializer: D) -> Result<DateTime<Utc>, D::Error>
where
    D: Deserializer<'de>,
{
    parse_datetime(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

fn deserialize_optional_datetime<'de, D>(deserializer: D) -> Result<Option<DateTime<Utc>>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)?
        .map(|value| parse_datetime(&value).map_err(serde::de::Error::custom))
        .transpose()
}

#[derive(Debug, Clone, Deserialize)]
pub struct WallabagEntry {
    pub id: i64,
    #[serde(default)] pub title: String,
    #[serde(default)] pub url: String,
    #[serde(default)] pub content: String,
    #[serde(default = "epoch", deserialize_with = "deserialize_datetime")] pub created_at: DateTime<Utc>,
    #[serde(default = "epoch", deserialize_with = "deserialize_datetime")] pub updated_at: DateTime<Utc>,
    #[serde(default, deserialize_with = "deserialize_optional_datetime")] pub published_at: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "deserialize_string_vec")] pub published_by: Vec<String>,
    pub language: Option<String>,
    pub reading_time: Option<i32>,
    pub preview_picture: Option<String>,
    #[serde(default)] pub tags: Vec<WallabagTag>,
    #[serde(default, deserialize_with = "deserialize_boolish")] pub is_archived: bool,
}

fn epoch() -> DateTime<Utc> { DateTime::<Utc>::from(std::time::SystemTime::UNIX_EPOCH) }

#[derive(Debug, Clone, Deserialize)]
pub struct WallabagEntriesPage { #[serde(default)] pub page: u32, #[serde(default)] pub pages: u32, #[serde(default)] pub total: u32, #[serde(default)] pub _embedded: EmbeddedEntries }

#[derive(Debug, Clone, Deserialize, Default)]
pub struct EmbeddedEntries { #[serde(default)] pub items: Vec<WallabagEntry> }

#[derive(Debug, Clone, Deserialize)]
pub struct TokenResponse { pub access_token: String, #[allow(dead_code)] pub expires_in: Option<i64>, #[allow(dead_code)] pub refresh_token: Option<String> }

#[cfg(test)]
mod tests {
    use super::WallabagEntry;

    #[test]
    fn deserializes_wallabag_string_tags() {
        let entry: WallabagEntry = serde_json::from_str(r#"{
            "id": 42,
            "title": "Example",
            "url": "https://example.com",
            "content": "<p>Content</p>",
            "created_at": "2026-08-01T00:00:00+00:00",
            "updated_at": "2026-08-01T00:00:00+00:00",
            "published_at": "2016-09-08T11:55:58+0200",
            "published_by": null,
            "tags": ["test"],
            "is_archived": 0
        }"#).unwrap();

        assert_eq!(entry.tags[0].label, "test");
    }
}
